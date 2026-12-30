//! Comments, notification preferences, white-label branding and member workspace access.

use axum::extract::State;
use axum::response::Response;
use looptake_core::{PostId, UserId, WorkspaceId};
use looptake_db::comments::{AuthorKind, Comment, NewComment, SubjectType};
use looptake_db::notifications::{Event, Preferences};
use looptake_db::teams::members::Role;
use uuid::Uuid;

use crate::envelope::{created, ok};
use crate::error::ApiError;
use crate::extract::{Body, Id, Query, SessionAuth};
use crate::routes::view;
use crate::state::AppState;

/// The longest commenter name a review-link visitor may type.
const MAX_AUTHOR: usize = 80;

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadQuery {
    pub subject_type: Option<String>,
    pub subject_id: Option<Uuid>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewCommentBody {
    pub subject_type: Option<String>,
    pub subject_id: Option<Uuid>,
    pub parent_id: Option<Uuid>,
    pub body: Option<String>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewComment {
    pub post_id: Option<PostId>,
    pub parent_id: Option<Uuid>,
    pub name: Option<String>,
    pub body: Option<String>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreferencesBody {
    pub approval_requested: Option<bool>,
    pub comment_added: Option<bool>,
    pub post_failed: Option<bool>,
    pub usage_high: Option<bool>,
    pub first_video: Option<bool>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrandingBody {
    pub enabled: Option<bool>,
    pub display_name: Option<String>,
    pub logo_url: Option<String>,
    pub accent_color: Option<String>,
    pub support_email: Option<String>,
    pub custom_subdomain: Option<String>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccessBody {
    /// `null` for every workspace.
    pub workspace_ids: Option<Vec<WorkspaceId>>,
}

/// One comment as the screens read it.
#[must_use]
pub fn comment_view(row: &Comment) -> serde_json::Value {
    serde_json::json!({
        "id": row.id,
        "parentId": row.parent_id,
        "author": row.author_name,
        "authorKind": row.author_kind.as_str(),
        "authorId": row.author_user_id,
        "body": row.body,
        "deleted": row.deleted_at.is_some(),
        "createdAt": view::stamp(row.created_at),
    })
}

fn subject(value: Option<&str>) -> Result<SubjectType, ApiError> {
    value
        .unwrap_or("post")
        .parse()
        .map_err(|_| ApiError::Invalid("`subjectType` must be post or content."))
}

fn comment_text(value: Option<&str>) -> Result<String, ApiError> {
    let text = value.map_or_default(str::trim);
    if text.is_empty() {
        return Err(ApiError::Invalid("`body` is required."));
    }
    if text.chars().count() > looptake_db::comments::MAX_BODY {
        return Err(ApiError::Invalid("`body` is too long."));
    }
    Ok(text.to_owned())
}

/// The workspace a subject lives in, refusing what the caller cannot reach.
async fn subject_workspace(
    state: &AppState,
    auth: &SessionAuth,
    subject_type: SubjectType,
    id: Uuid,
) -> Result<WorkspaceId, ApiError> {
    let workspace = match subject_type {
        SubjectType::Post => {
            state
                .store
                .post(auth.team, PostId::from_uuid(id))
                .await?
                .post
                .workspace_id
        }
        SubjectType::Content => {
            state
                .store
                .content(auth.team, looptake_core::ContentId::from_uuid(id))
                .await?
                .workspace_id
        }
    };
    auth.may_reach(workspace)?;
    Ok(workspace)
}

/// A parent must be in the same thread.
async fn check_parent(
    state: &AppState,
    team: looptake_core::TeamId,
    parent: Option<Uuid>,
    subject_type: SubjectType,
    subject_id: Uuid,
) -> Result<(), ApiError> {
    if let Some(parent) = parent {
        let row = state
            .store
            .comment(team, parent)
            .await
            .map_err(|_| ApiError::Invalid("`parentId` is not a comment in this thread."))?;
        if row.subject_type != subject_type || row.subject_id != subject_id {
            return Err(ApiError::Invalid(
                "`parentId` is not a comment in this thread.",
            ));
        }
    }
    Ok(())
}

/// `GET /comments?subjectType=post&subjectId=...`.
pub async fn list(
    State(state): State<AppState>,
    auth: SessionAuth,
    Query(query): Query<ThreadQuery>,
) -> Result<Response, ApiError> {
    let subject_type = subject(query.subject_type.as_deref())?;
    let id = query
        .subject_id
        .ok_or(ApiError::Invalid("`subjectId` is required."))?;
    subject_workspace(&state, &auth, subject_type, id).await?;
    let rows = state.store.comments(auth.team, subject_type, id).await?;
    Ok(ok(rows.iter().map(comment_view).collect::<Vec<_>>()))
}

/// `POST /comments`. Any member who can see the subject may comment.
pub async fn create(
    State(state): State<AppState>,
    auth: SessionAuth,
    Body(body): Body<NewCommentBody>,
) -> Result<Response, ApiError> {
    let user_id = auth.user.ok_or(ApiError::Unauthorized)?;
    let subject_type = subject(body.subject_type.as_deref())?;
    let id = body
        .subject_id
        .ok_or(ApiError::Invalid("`subjectId` is required."))?;
    let text = comment_text(body.body.as_deref())?;
    let workspace = subject_workspace(&state, &auth, subject_type, id).await?;
    check_parent(&state, auth.team, body.parent_id, subject_type, id).await?;

    let user = state
        .store
        .find_user(user_id)
        .await?
        .ok_or(ApiError::Unauthorized)?;
    let author = user.display_name.clone().unwrap_or(user.email.clone());
    let row = state
        .store
        .create_comment(
            auth.team,
            NewComment {
                id: looptake_core::uuid_v4(state.entropy.as_ref()),
                workspace_id: workspace,
                subject_type,
                subject_id: id,
                parent_id: body.parent_id,
                author_user_id: Some(user_id),
                author_name: author.clone(),
                author_kind: AuthorKind::Member,
                body: text.clone(),
            },
        )
        .await?;
    notify_comment(
        &state,
        auth.team,
        workspace,
        Some(user_id),
        &author,
        &text,
        subject_type,
        id,
    )
    .await;
    Ok(created(comment_view(&row)))
}

#[allow(
    clippy::too_many_arguments,
    reason = "the template fields of one email"
)]
async fn notify_comment(
    state: &AppState,
    team: looptake_core::TeamId,
    workspace: WorkspaceId,
    author_id: Option<UserId>,
    author: &str,
    text: &str,
    subject_type: SubjectType,
    subject_id: Uuid,
) {
    let path = match subject_type {
        SubjectType::Post => format!("/app/posts?post={subject_id}"),
        SubjectType::Content => "/app/library".to_owned(),
    };
    crate::mail::notify(
        state,
        team,
        Event::CommentAdded,
        Some(workspace),
        serde_json::json!({
            "excludeUserId": author_id,
            "author": author,
            "excerpt": text,
            "path": path,
        }),
    )
    .await;
}

/// `DELETE /comments/{id}`. The author, or an admin.
pub async fn delete(
    State(state): State<AppState>,
    auth: SessionAuth,
    Id(id): Id<Uuid>,
) -> Result<Response, ApiError> {
    let row = state.store.comment(auth.team, id).await?;
    auth.may_reach(row.workspace_id)?;
    if row.author_user_id != auth.user {
        auth.require_role(Role::Admin)?;
    }
    let row = state
        .store
        .delete_comment(auth.team, id, state.clock.now())
        .await?;
    Ok(ok(comment_view(&row)))
}

/// The comments for each post on a review page.
pub(crate) async fn review_threads(
    state: &AppState,
    team: looptake_core::TeamId,
    posts: &[PostId],
) -> Result<serde_json::Map<String, serde_json::Value>, ApiError> {
    let mut out = serde_json::Map::new();
    for post in posts {
        let rows = state
            .store
            .comments(team, SubjectType::Post, post.as_uuid())
            .await?;
        out.insert(
            post.to_string(),
            serde_json::Value::Array(rows.iter().map(comment_view).collect()),
        );
    }
    Ok(out)
}

/// A comment from a review-link visitor on a post in the link's batch.
pub(crate) async fn review_comment(
    state: &AppState,
    team: looptake_core::TeamId,
    posts: &[looptake_db::posts::Post],
    body: ReviewComment,
) -> Result<Response, ApiError> {
    let post_id = body
        .post_id
        .ok_or(ApiError::Invalid("`postId` is required."))?;
    let post = posts
        .iter()
        .find(|row| row.id == post_id)
        .ok_or(ApiError::NotFound)?;
    let name = crate::routes::common::required_text(
        body.name.as_deref(),
        MAX_AUTHOR,
        "`name` is required.",
        "`name` is too long.",
    )?;
    let text = comment_text(body.body.as_deref())?;
    check_parent(
        state,
        team,
        body.parent_id,
        SubjectType::Post,
        post_id.as_uuid(),
    )
    .await?;
    let row = state
        .store
        .create_comment(
            team,
            NewComment {
                id: looptake_core::uuid_v4(state.entropy.as_ref()),
                workspace_id: post.workspace_id,
                subject_type: SubjectType::Post,
                subject_id: post_id.as_uuid(),
                parent_id: body.parent_id,
                author_user_id: None,
                author_name: name.clone(),
                author_kind: AuthorKind::Reviewer,
                body: text.clone(),
            },
        )
        .await?;
    notify_comment(
        state,
        team,
        post.workspace_id,
        None,
        &name,
        &text,
        SubjectType::Post,
        post_id.as_uuid(),
    )
    .await;
    Ok(created(comment_view(&row)))
}

/// The switches of the mails this server sends: the two about usage exist with plans only.
fn preferences_view(state: &AppState, row: Preferences) -> serde_json::Value {
    let mut view = serde_json::json!({
        "approvalRequested": row.approval_requested,
        "commentAdded": row.comment_added,
        "postFailed": row.post_failed,
    });
    if state.billing.mode() == looptake_core::BillingMode::Plans {
        view["usageHigh"] = serde_json::json!(row.usage_high);
        view["firstVideo"] = serde_json::json!(row.first_video);
    }
    view
}

/// `GET /notifications`.
pub async fn preferences(
    State(state): State<AppState>,
    auth: SessionAuth,
) -> Result<Response, ApiError> {
    let user = auth.user.ok_or(ApiError::Unauthorized)?;
    let row = state
        .store
        .notification_preferences(auth.team, user)
        .await?;
    Ok(ok(preferences_view(&state, row)))
}

/// `PATCH /notifications`.
pub async fn set_preferences(
    State(state): State<AppState>,
    auth: SessionAuth,
    Body(body): Body<PreferencesBody>,
) -> Result<Response, ApiError> {
    let user = auth.user.ok_or(ApiError::Unauthorized)?;
    let current = state
        .store
        .notification_preferences(auth.team, user)
        .await?;
    let next = Preferences {
        approval_requested: body
            .approval_requested
            .unwrap_or(current.approval_requested),
        comment_added: body.comment_added.unwrap_or(current.comment_added),
        post_failed: body.post_failed.unwrap_or(current.post_failed),
        usage_high: body.usage_high.unwrap_or(current.usage_high),
        first_video: body.first_video.unwrap_or(current.first_video),
    };
    let row = state
        .store
        .save_notification_preferences(auth.team, user, next)
        .await?;
    Ok(ok(preferences_view(&state, row)))
}

fn branding_view(row: Option<&looptake_db::branding::TeamBranding>) -> serde_json::Value {
    serde_json::json!({
        "enabled": row.is_some_and(|row| row.enabled),
        // Every team may white-label; kept for the screens that read it.
        "allowed": true,
        "displayName": row.and_then(|row| row.display_name.clone()),
        "logoUrl": row.and_then(|row| row.logo_url.clone()),
        "accentColor": row.and_then(|row| row.accent_color.clone()),
        "supportEmail": row.and_then(|row| row.support_email.clone()),
        "customSubdomain": row.and_then(|row| row.custom_subdomain.clone()),
    })
}

/// `GET /team/branding`.
pub async fn branding(
    State(state): State<AppState>,
    auth: SessionAuth,
) -> Result<Response, ApiError> {
    let row = state.store.branding(auth.team).await?;
    Ok(ok(branding_view(row.as_ref())))
}

fn optional_text(
    value: Option<String>,
    max: usize,
    field: &'static str,
) -> Result<Option<String>, ApiError> {
    let value = value
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
    if value
        .as_ref()
        .is_some_and(|value| value.chars().count() > max)
    {
        return Err(ApiError::Invalid(field));
    }
    Ok(value)
}

/// `PATCH /team/branding`. Owner or admin. Every field is replaced.
pub async fn set_branding(
    State(state): State<AppState>,
    auth: SessionAuth,
    Body(body): Body<BrandingBody>,
) -> Result<Response, ApiError> {
    auth.require_role(Role::Admin)?;
    let enabled = body.enabled.unwrap_or(false);
    let display_name = optional_text(body.display_name, 80, "`displayName` is too long.")?;
    let logo_url = optional_text(body.logo_url, 2_048, "`logoUrl` is too long.")?
        .map(|url| crate::routes::common::web_url(&url, "logoUrl"))
        .transpose()?;
    let accent_color = optional_text(body.accent_color, 7, "`accentColor` must be like #ff0066.")?;
    if accent_color
        .as_deref()
        .is_some_and(|value| value.len() != 7 || !looptake_core::is_hex_color(value))
    {
        return Err(ApiError::Invalid("`accentColor` must be like #ff0066."));
    }
    let support_email = optional_text(body.support_email, 254, "`supportEmail` is too long.")?
        .map(|value| value.to_lowercase());
    if support_email
        .as_deref()
        .is_some_and(|value| !looptake_providers::looks_like_address(value))
    {
        return Err(ApiError::Invalid("`supportEmail` is not an email address."));
    }
    let custom_subdomain =
        optional_text(body.custom_subdomain, 63, "`customSubdomain` is too long.")?
            .map(|value| value.to_lowercase());
    if custom_subdomain.as_deref().is_some_and(|value| {
        !value
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
            || value.starts_with('-')
            || value.ends_with('-')
    }) {
        return Err(ApiError::Invalid(
            "`customSubdomain` may use letters, digits and hyphens.",
        ));
    }
    if enabled && display_name.is_none() {
        return Err(ApiError::Invalid(
            "`displayName` is required to turn white label on.",
        ));
    }
    let row = state
        .store
        .save_branding(
            auth.team,
            looptake_db::branding::BrandingFields {
                enabled,
                display_name,
                logo_url,
                accent_color,
                support_email,
                custom_subdomain,
            },
        )
        .await?;
    Ok(ok(branding_view(Some(&row))))
}

/// `PATCH /team/members/{id}/access` — limit a member to some workspaces.
pub async fn set_access(
    State(state): State<AppState>,
    auth: SessionAuth,
    Id(id): Id<UserId>,
    Body(body): Body<AccessBody>,
) -> Result<Response, ApiError> {
    auth.require_role(Role::Admin)?;
    let current = state
        .store
        .membership(auth.team, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if current.role == Role::Owner && body.workspace_ids.is_some() {
        return Err(ApiError::Conflict(
            "An owner always reaches every workspace.",
        ));
    }
    let workspaces =
        super::invites::checked_workspaces(&state, auth.team, body.workspace_ids).await?;
    let row = state
        .store
        .set_member_access(auth.team, id, workspaces)
        .await?;
    Ok(ok(serde_json::json!({
        "id": row.user_id,
        "workspaceIds": row.workspace_ids,
    })))
}
