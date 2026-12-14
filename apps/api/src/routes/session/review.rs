//! `/api/session/review/*` — approval controls that must never be reachable with an API key, and
//! the token-authenticated endpoints for reviewers with no account.
//!
//! Minting a link and toggling `approvalRequired` are session-only: a key that could do either
//! could approve its own posts (`posts:write` escalating to `posts:approve`). The reviewer
//! endpoints are not in `/api/v1` because their token is sent to one person and expires. They use
//! the `Auth` limiter group, so MAC guessing is throttled per IP.

use axum::extract::State;
use axum::response::Response;
use looptake_core::{ApprovalStatus, PostId, TeamId, WorkspaceId};
use looptake_db::teams::members::Role;

use crate::envelope::{created, ok};
use crate::error::ApiError;
use crate::extract::{Body, Id, Query, SessionAuth};
use crate::review;
use crate::routes::{common, view};
use crate::state::AppState;

/// The most posts one review link may cover: `looptake_agent::MAX_PLANNED_POSTS`, a batch a
/// person can actually read.
const MAX_BATCH_POSTS: usize = 60;

/// The longest label a link may be minted with.
const MAX_LABEL: usize = 120;

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MintLink {
    pub recipient_label: Option<String>,
    pub post_ids: Option<Vec<PostId>>,
    pub expires_in_days: Option<i64>,
    pub workspace_id: Option<WorkspaceId>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SwitchApproval {
    pub required: Option<bool>,
    pub workspace_id: Option<WorkspaceId>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalDecision {
    pub post_id: Option<PostId>,
    pub decision: Option<String>,
    pub reason: Option<String>,
}

/// `PATCH /api/session/workspaces/approval` — turn the workspace switch on or off.
///
/// Admin and above: a reviewer who could switch it off could clear the whole queue at once.
pub async fn set_required(
    State(state): State<AppState>,
    auth: SessionAuth,
    Body(body): Body<SwitchApproval>,
) -> Result<Response, ApiError> {
    auth.require_role(Role::Admin)?;
    let required = body
        .required
        .ok_or(ApiError::Invalid("`required` must be true or false."))?;
    let workspace = common::workspace(&state, &auth, body.workspace_id).await?;

    let updated = state
        .store
        .set_workspace_approval(auth.team, workspace.id, required)
        .await?;

    Ok(ok(serde_json::json!({
        "workspaceId": updated.id,
        "approvalRequired": updated.approval_required,
        // Turning it on does not freeze existing posts; turning it off does not release them.
        "appliesTo": "posts created after this change; posts already in the calendar keep the \
                      approval state they were created with",
    })))
}

/// `POST /api/session/review/links` — mint a link for somebody with no account.
///
/// Requires `posts:approve`: only a seat that could approve the posts may delegate that power.
pub async fn mint(
    State(state): State<AppState>,
    auth: SessionAuth,
    Body(body): Body<MintLink>,
) -> Result<Response, ApiError> {
    auth.require(looptake_core::Scope::PostsApprove)?;

    let label = common::required_text(
        body.recipient_label.as_deref(),
        MAX_LABEL,
        "`recipientLabel` is required: a link nobody can attribute is an approval nobody can \
         explain.",
        "`recipientLabel` is too long.",
    )?;
    let posts = body.post_ids.unwrap_or_default();
    if posts.is_empty() {
        return Err(ApiError::Invalid(
            "`postIds` must name at least one post to review.",
        ));
    }
    if posts.len() > MAX_BATCH_POSTS {
        return Err(ApiError::Invalid("`postIds` names too many posts."));
    }
    let days = body
        .expires_in_days
        .unwrap_or(review::DEFAULT_LIFETIME_DAYS);
    if !(1..=review::MAX_LIFETIME_DAYS).contains(&days) {
        return Err(ApiError::Invalid(
            "`expiresInDays` must be between 1 and 30.",
        ));
    }

    let workspace = common::workspace(&state, &auth, body.workspace_id).await?;
    let now = state.clock.now();
    let expires_at = now + chrono::Duration::days(days);

    // Sealed at rest with its own purpose, like webhook signing secrets.
    let secret = review::mint_secret(state.entropy.as_ref());
    let sealed = state
        .sealer
        .seal(
            &secret,
            looptake_providers::SealPurpose::ReviewToken,
            state.entropy.as_ref(),
        )
        .map_err(|error| {
            tracing::error!(%error, "could not seal a review link secret");
            ApiError::Internal
        })?;

    let batch_id = looptake_core::uuid_v4(state.entropy.as_ref());
    let (batch, attached) = state
        .store
        .create_approval_batch(
            auth.team,
            looptake_db::approvals::NewApprovalBatch {
                id: batch_id,
                workspace_id: workspace.id,
                created_by: auth.user,
                recipient_label: label,
                secret: sealed,
                expires_at,
            },
            posts.clone(),
        )
        .await?;

    let token = review::mint(batch.id, expires_at.timestamp(), &secret);

    Ok(created(serde_json::json!({
        "id": batch.id,
        "recipientLabel": batch.recipient_label,
        "expiresAt": view::stamp(batch.expires_at),
        // Shown once: the token derives from a secret that cannot be read back in the clear.
        "url": format!("{}/review/{token}", state.config.public_url.trim_end_matches('/')),
        "postIds": attached,
        // Posts already decided or out with another reviewer are skipped and reported.
        "requested": posts.len(),
        "skipped": posts.len().saturating_sub(attached.len()),
    })))
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinksQuery {
    pub workspace_id: Option<WorkspaceId>,
}

/// `GET /api/session/review/links` — the links this workspace has.
///
/// Never returns the token: only the sealed secret is stored, so it cannot. Requires
/// `posts:approve`, the same as minting and revoking, because only that seat sees the panel.
pub async fn links(
    State(state): State<AppState>,
    auth: SessionAuth,
    Query(query): Query<LinksQuery>,
) -> Result<Response, ApiError> {
    auth.require(looptake_core::Scope::PostsApprove)?;
    let workspace = common::workspace(&state, &auth, query.workspace_id).await?;

    let batches = state
        .store
        .approval_batches(auth.team, workspace.id)
        .await?;
    // One grouped count for all batches. A batch with nothing attached has no entry and shows `0`.
    let counts = state
        .store
        .approval_batch_post_counts(auth.team, workspace.id)
        .await?;
    let now = state.clock.now();

    Ok(ok(serde_json::json!({
        "workspaceId": workspace.id,
        "links": batches.iter().map(|batch| serde_json::json!({
            "id": batch.id,
            "recipientLabel": batch.recipient_label,
            "createdAt": view::stamp(batch.created_at),
            "expiresAt": view::stamp(batch.expires_at),
            "revokedAt": batch.revoked_at.map(view::stamp),
            // `ApprovalBatch::is_live` is the same predicate `resolve` applies in SQL.
            "live": batch.is_live(now),
            "postCount": counts
                .iter()
                .find(|(id, _)| *id == batch.id)
                .map_or(0, |(_, count)| *count),
        })).collect::<Vec<_>>(),
    })))
}

/// `DELETE /api/session/review/links/{id}` — kill a link.
pub async fn revoke(
    State(state): State<AppState>,
    auth: SessionAuth,
    Id(id): Id<uuid::Uuid>,
) -> Result<Response, ApiError> {
    auth.require(looptake_core::Scope::PostsApprove)?;
    let batch = state
        .store
        .revoke_approval_batch(auth.team, id, state.clock.now())
        .await?;
    Ok(ok(serde_json::json!({
        "id": batch.id,
        "revokedAt": batch.revoked_at.map(view::stamp),
    })))
}

/// What a token resolved to, once every refusal has passed.
struct Reviewer {
    team: TeamId,
    batch_id: uuid::Uuid,
    label: String,
    expires_at: chrono::DateTime<chrono::Utc>,
}

/// Turn a presented token into a tenant, or refuse.
///
/// Every failure answers the same [`ApiError::NotFound`], so probing cannot reveal that a batch
/// exists.
async fn authenticate(state: &AppState, raw: &str) -> Result<Reviewer, ApiError> {
    let parsed = review::parse(raw).map_err(|_| ApiError::NotFound)?;
    let now = state.clock.now();

    // The only call here outside a team scope: it decides which tenant the request is about.
    let resolved = state
        .store
        .resolve_approval_batch(parsed.batch_id, now)
        .await?
        .ok_or(ApiError::NotFound)?;

    let secret = state
        .sealer
        .open(
            &resolved.secret,
            looptake_providers::SealPurpose::ReviewToken,
        )
        .map_err(|_| {
            // A deployment-key problem, not the caller's; the caller still gets the same 404.
            tracing::error!(batch = %resolved.id, "a review link's secret could not be opened");
            ApiError::NotFound
        })?;

    review::verify(&parsed, &secret, state.clock.as_ref()).map_err(|error| {
        tracing::info!(batch = %resolved.id, %error, "refused a review token");
        ApiError::NotFound
    })?;

    Ok(Reviewer {
        team: resolved.team_id,
        batch_id: resolved.id,
        label: resolved.recipient_label,
        expires_at: resolved.expires_at,
    })
}

/// `GET /api/session/review/{token}` — what the reviewer sees.
///
/// Only the posts in this batch; nothing else about the workspace.
pub async fn show(
    State(state): State<AppState>,
    Id(token): Id<String>,
) -> Result<Response, ApiError> {
    let reviewer = authenticate(&state, &token).await?;
    let posts = state
        .store
        .posts_in_batch(reviewer.team, reviewer.batch_id)
        .await?;

    let ids: Vec<PostId> = posts.iter().map(|row| row.id).collect();
    let comments = super::collab::review_threads(&state, reviewer.team, &ids).await?;
    Ok(ok(serde_json::json!({
        "reviewer": reviewer.label,
        "expiresAt": view::stamp(reviewer.expires_at),
        "branding": crate::mail::public_branding(&state, reviewer.team).await,
        "comments": comments,
            // The batch id lets the projection tell this reviewer's notes from internal ones.
            // See `view::review_item`.
        "posts": posts
            .iter()
            .map(|row| view::review_item(row, reviewer.batch_id))
            .collect::<Vec<_>>(),
    })))
}

/// `POST /api/session/review/{token}/comments` — a visitor's comment, under the name they give.
pub async fn comment(
    State(state): State<AppState>,
    Id(token): Id<String>,
    Body(body): Body<super::collab::ReviewComment>,
) -> Result<Response, ApiError> {
    let reviewer = authenticate(&state, &token).await?;
    let posts = state
        .store
        .posts_in_batch(reviewer.team, reviewer.batch_id)
        .await?;
    super::collab::review_comment(&state, reviewer.team, &posts, body).await
}

/// `POST /api/session/review/{token}` — one decision on one post.
///
/// One post per call, so each failure is reported for its own post.
pub async fn decide(
    State(state): State<AppState>,
    Id(token): Id<String>,
    Body(body): Body<ExternalDecision>,
) -> Result<Response, ApiError> {
    let reviewer = authenticate(&state, &token).await?;

    let wanted = match body.decision.as_deref() {
        Some("approve") => ApprovalStatus::Approved,
        Some("reject") => ApprovalStatus::Rejected,
        _ => {
            return Err(ApiError::Invalid("`decision` must be approve or reject."));
        }
    };
    let post_id = body
        .post_id
        .ok_or(ApiError::Invalid("`postId` is required."))?;

    // The link's scope: a post outside this batch is a not-found.
    let posts = state
        .store
        .posts_in_batch(reviewer.team, reviewer.batch_id)
        .await?;
    let post = posts
        .iter()
        .find(|row| row.id == post_id)
        .ok_or(ApiError::NotFound)?;

    // Only from `pending`. Re-opening a decision needs an account.
    if post.approval_status != Some(ApprovalStatus::Pending) {
        return Err(ApiError::Conflict(
            "This post has already been decided. Ask the team to re-open it if it needs another look.",
        ));
    }

    let decided = state
        .store
        .set_post_approval(
            reviewer.team,
            post_id,
            ApprovalStatus::Pending,
            wanted,
            looptake_db::posts::Decider::External {
                batch_id: reviewer.batch_id,
                label: reviewer.label.clone(),
            },
            state.clock.now(),
            // The label is always written, so `Clear` means "no reason given", not an erasure.
            // `Keep` would inherit somebody else's note.
            body.reason
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map_or(looptake_db::posts::NoteUpdate::Clear, |value| {
                    looptake_db::posts::NoteUpdate::Set(value.to_owned())
                }),
        )
        .await
        .map_err(|error| match error {
            looptake_db::DbError::NotFound => ApiError::Conflict(
                "Somebody else decided this post first. Reload the page and look at what they said.",
            ),
            other => other.into(),
        })?;

    // A late approval still publishes. See `crate::routes::v1::posts::requeue_publish`.
    crate::routes::v1::posts::requeue_publish(&state, reviewer.team, &decided).await;

    Ok(ok(view::approval(&decided)))
}

#[cfg(test)]
mod tests {
    use crate::testing::Harness;

    /// A workspace that requires approval, one pending post in it, and its id.
    async fn pending_post(harness: &Harness) -> String {
        let switched = harness
            .patch_as_session(
                &harness.session,
                "/api/session/workspaces/approval",
                serde_json::json!({ "required": true, "workspaceId": harness.workspace }),
            )
            .await;
        assert_eq!(switched.status, 200, "{}", switched.body());

        let created = harness
            .post(
                "/api/v1/posts",
                serde_json::json!({
                    "suggestionId": harness.generation,
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                    "schedule": "scheduled",
                    "scheduledTime": "2026-09-01T15:00:00Z",
                }),
            )
            .await;
        assert_eq!(created.status, 202, "{}", created.body());
        created.data()["id"].as_str().expect("an id").to_owned()
    }

    /// Mint a link over one post and return the token out of its URL.
    async fn mint_link(harness: &Harness, post: &str) -> String {
        let minted = harness
            .post_as_session(
                &harness.session,
                "/api/session/review/links",
                serde_json::json!({
                    "recipientLabel": "Dana at Acme",
                    "postIds": [post],
                }),
            )
            .await;
        assert_eq!(minted.status, 201, "{}", minted.body());
        assert_eq!(minted.data()["skipped"], serde_json::json!(0));
        let url = minted.data()["url"].as_str().expect("a url").to_owned();
        url.rsplit('/').next().expect("a token").to_owned()
    }

    #[tokio::test]
    async fn the_links_a_workspace_has_can_be_read_back() {
        // A minted link must be listable, so anyone can find and revoke it.
        let harness = Harness::new().await;
        let post = pending_post(&harness).await;
        mint_link(&harness, &post).await;

        let listing = harness
            .get_as_session(&harness.session, "/api/session/review/links")
            .await;
        assert_eq!(listing.status, 200, "{}", listing.body());
        let links = listing.data()["links"]
            .as_array()
            .expect("an array")
            .clone();
        assert_eq!(links.len(), 1, "{links:?}");
        assert_eq!(
            links[0]["recipientLabel"],
            serde_json::json!("Dana at Acme")
        );
        assert_eq!(links[0]["live"], serde_json::json!(true));
        assert_eq!(links[0]["revokedAt"], serde_json::Value::Null);
        // The post count is what makes the row useful.
        assert_eq!(links[0]["postCount"], serde_json::json!(1));
        assert!(links[0]["createdAt"].is_string());
        assert!(links[0]["expiresAt"].is_string());
    }

    #[tokio::test]
    async fn the_listing_carries_no_credential_of_any_kind() {
        // No token is stored, so none can be returned. Checked over the whole body so a field
        // added later is caught.
        let harness = Harness::new().await;
        let post = pending_post(&harness).await;
        let token = mint_link(&harness, &post).await;

        let listing = harness
            .get_as_session(&harness.session, "/api/session/review/links")
            .await;
        let body = listing.text();
        assert!(
            !body.contains(&token),
            "the listing leaked a live token: {body}"
        );
        for forbidden in ["secret", "token", "url"] {
            assert!(
                !body.contains(forbidden),
                "`{forbidden}` reached the review-link listing: {body}"
            );
        }
    }

    #[tokio::test]
    async fn a_revoked_link_is_still_listed_and_says_it_is_dead() {
        // A revoked link stays listed as the record of what was sent to whom.
        let harness = Harness::new().await;
        let post = pending_post(&harness).await;
        mint_link(&harness, &post).await;

        let before = harness
            .get_as_session(&harness.session, "/api/session/review/links")
            .await;
        let id = before.data()["links"][0]["id"]
            .as_str()
            .expect("an id")
            .to_owned();
        let killed = harness
            .delete_as_session(&harness.session, &format!("/api/session/review/links/{id}"))
            .await;
        assert_eq!(killed.status, 200, "{}", killed.body());

        let after = harness
            .get_as_session(&harness.session, "/api/session/review/links")
            .await;
        let links = after.data()["links"].as_array().expect("an array").clone();
        assert_eq!(
            links.len(),
            1,
            "a revoked link stays on the record: {links:?}"
        );
        assert_eq!(links[0]["live"], serde_json::json!(false));
        assert!(links[0]["revokedAt"].is_string());
    }

    #[tokio::test]
    async fn a_seat_that_cannot_mint_cannot_read_the_links_either() {
        // A member lacks `posts:approve`, so cannot read the links.
        let harness = Harness::new().await;
        let member = harness.member_session();
        let response = harness
            .get_as_session(&member, "/api/session/review/links")
            .await;
        assert_eq!(response.status, 403, "{}", response.body());
    }

    #[tokio::test]
    async fn a_stakeholder_with_no_account_can_approve_exactly_one_batch() {
        // The whole feature, end to end: no cookie, no key, one signed token in the path.
        let harness = Harness::new().await;
        let post = pending_post(&harness).await;
        let token = mint_link(&harness, &post).await;

        let page = harness
            .get_raw_json(&format!("/api/session/review/{token}"))
            .await;
        assert_eq!(page.status, 200, "{}", page.body());
        assert_eq!(page.data()["reviewer"], serde_json::json!("Dana at Acme"));
        let data = page.data();
        let posts = data["posts"].as_array().expect("an array");
        assert_eq!(posts.len(), 1);
        assert_eq!(posts[0]["id"], serde_json::json!(post));
        // A review link does not expose targets or automations.
        assert!(posts[0].get("targets").is_none(), "{}", page.body());
        assert!(posts[0].get("automationId").is_none(), "{}", page.body());

        let decided = harness
            .post_raw_json(
                &format!("/api/session/review/{token}"),
                serde_json::json!({ "postId": post, "decision": "approve" }),
            )
            .await;
        assert_eq!(decided.status, 200, "{}", decided.body());
        assert_eq!(
            decided.data()["approval"]["status"],
            serde_json::json!("approved")
        );
        // An external decision has no user behind it, so the label is what carries "who".
        assert_eq!(
            decided.data()["approval"]["decidedBy"],
            serde_json::Value::Null
        );
        assert_eq!(
            decided.data()["approval"]["note"],
            serde_json::json!("Dana at Acme")
        );
    }

    #[tokio::test]
    async fn a_link_grants_nothing_over_a_post_outside_its_batch() {
        // A post in the same workspace but outside the batch is out of reach.
        let harness = Harness::new().await;
        let first = pending_post(&harness).await;
        let second = harness
            .post(
                "/api/v1/posts",
                serde_json::json!({
                    "deck": crate::testing::sample_deck(),
                    "format": "walloftext",
                    "selectedAccounts": { "vicevox": [harness.tiktok_account] },
                    "schedule": "scheduled",
                    "scheduledTime": "2026-09-03T15:00:00Z",
                }),
            )
            .await;
        let second_id = second.data()["id"].as_str().expect("an id").to_owned();
        let token = mint_link(&harness, &first).await;

        let refused = harness
            .post_raw_json(
                &format!("/api/session/review/{token}"),
                serde_json::json!({ "postId": second_id, "decision": "approve" }),
            )
            .await;
        assert_eq!(refused.status, 404, "{}", refused.body());
    }

    #[tokio::test]
    async fn a_tampered_or_revoked_token_is_the_same_404_as_an_unknown_one() {
        // Every refusal is the same 404, so probing reveals nothing.
        let harness = Harness::new().await;
        let post = pending_post(&harness).await;
        let token = mint_link(&harness, &post).await;

        let mut parts = token.split('.');
        let batch = parts.next().expect("a batch id").to_owned();
        let expiry = parts.next().expect("an expiry").to_owned();
        let mac = parts.next().expect("a mac").to_owned();

        for spoiled in [
            // A made-up MAC.
            format!("{batch}.{expiry}.{}", "0".repeat(mac.len())),
            // The expiry pushed out, which the signature covers.
            format!("{batch}.9999999999.{mac}"),
            // A different batch under this batch's signature.
            format!("{}.{expiry}.{mac}", uuid::Uuid::nil()),
            "not-a-token".to_owned(),
        ] {
            let response = harness
                .get_raw_json(&format!("/api/session/review/{spoiled}"))
                .await;
            assert_eq!(response.status, 404, "{spoiled} was accepted");
        }

        // Revoking kills the honest token: it clears the secret it was signed with.
        let batches = harness
            .delete_as_session(
                &harness.session,
                &format!("/api/session/review/links/{batch}"),
            )
            .await;
        assert_eq!(batches.status, 200, "{}", batches.body());
        let after = harness
            .get_raw_json(&format!("/api/session/review/{token}"))
            .await;
        assert_eq!(after.status, 404, "a revoked link still resolved");
    }

    #[tokio::test]
    async fn an_external_reviewer_cannot_re_open_their_own_rejection() {
        // Only a pending post can be decided. Re-opening needs an account.
        let harness = Harness::new().await;
        let post = pending_post(&harness).await;
        let token = mint_link(&harness, &post).await;

        let rejected = harness
            .post_raw_json(
                &format!("/api/session/review/{token}"),
                serde_json::json!({
                    "postId": post,
                    "decision": "reject",
                    "reason": "Wrong week for this one.",
                }),
            )
            .await;
        assert_eq!(rejected.status, 200, "{}", rejected.body());
        assert_eq!(
            rejected.data()["approval"]["note"],
            serde_json::json!("Dana at Acme: Wrong week for this one."),
            "an external decision has to stay attributable"
        );

        for decision in ["approve", "reject"] {
            let again = harness
                .post_raw_json(
                    &format!("/api/session/review/{token}"),
                    serde_json::json!({ "postId": post, "decision": decision }),
                )
                .await;
            assert_eq!(again.status, 409, "{decision}: {}", again.body());
        }
    }

    #[tokio::test]
    async fn a_member_cannot_mint_a_link_and_delegate_itself_approval() {
        // A member lacks `posts:approve`, so cannot delegate it.
        let harness = Harness::new().await;
        let post = pending_post(&harness).await;
        let response = harness
            .post_as_session(
                &harness.member_session(),
                "/api/session/review/links",
                serde_json::json!({ "recipientLabel": "Dana", "postIds": [post] }),
            )
            .await;
        assert_eq!(response.status, 403, "{}", response.body());

        // A reviewer can, because a reviewer could have approved the posts itself.
        let allowed = harness
            .post_as_session(
                &harness.reviewer_session(),
                "/api/session/review/links",
                serde_json::json!({ "recipientLabel": "Dana", "postIds": [post] }),
            )
            .await;
        assert_eq!(allowed.status, 201, "{}", allowed.body());
    }

    #[tokio::test]
    async fn a_link_must_name_who_it_is_for_and_may_not_outlive_the_ceiling() {
        let harness = Harness::new().await;
        let post = pending_post(&harness).await;

        for body in [
            serde_json::json!({ "postIds": [post] }),
            serde_json::json!({ "recipientLabel": "  ", "postIds": [post] }),
            serde_json::json!({ "recipientLabel": "Dana", "postIds": [] }),
            serde_json::json!({ "recipientLabel": "Dana", "postIds": [post], "expiresInDays": 0 }),
            serde_json::json!({ "recipientLabel": "Dana", "postIds": [post], "expiresInDays": 400 }),
        ] {
            let response = harness
                .post_as_session(&harness.session, "/api/session/review/links", body.clone())
                .await;
            assert_eq!(response.status, 400, "{body} was accepted");
        }
    }

    #[tokio::test]
    async fn a_post_that_is_already_out_with_one_reviewer_is_reported_rather_than_moved() {
        // Skipped posts are reported in the response.
        let harness = Harness::new().await;
        let post = pending_post(&harness).await;
        let _ = mint_link(&harness, &post).await;

        let second = harness
            .post_as_session(
                &harness.session,
                "/api/session/review/links",
                serde_json::json!({ "recipientLabel": "Sam", "postIds": [post] }),
            )
            .await;
        assert_eq!(second.status, 201, "{}", second.body());
        assert_eq!(second.data()["requested"], serde_json::json!(1));
        assert_eq!(second.data()["skipped"], serde_json::json!(1));
        assert_eq!(
            second.data()["postIds"].as_array().map(Vec::len),
            Some(0),
            "the post was moved to the second link"
        );
    }

    #[tokio::test]
    async fn an_internal_note_is_not_readable_by_the_client_it_is_about() {
        // `SET_APPROVAL` keeps `approval_batch_id`, so an internally decided post stays on its
        // batch. Its internal note must not render on the client's page.
        let harness = Harness::new().await;
        let post = pending_post(&harness).await;
        let token = mint_link(&harness, &post).await;

        let internal = "Client keeps asking for this. It is off-brand and we are not doing it.";
        let rejected = harness
            .post_as_session(
                &harness.session,
                &format!("/api/v1/posts/{post}/reject"),
                serde_json::json!({ "reason": internal }),
            )
            .await;
        assert_eq!(rejected.status, 200, "{}", rejected.body());
        // The team can still read its own note.
        assert_eq!(
            rejected.data()["approval"]["note"],
            serde_json::json!(internal)
        );

        let page = harness
            .get_raw_json(&format!("/api/session/review/{token}"))
            .await;
        assert_eq!(page.status, 200, "{}", page.body());
        let body = page.body().to_string();
        assert!(
            !body.contains("off-brand"),
            "an internal note reached the client's review page: {body}"
        );
        let data = page.data();
        let posts = data["posts"].as_array().expect("an array");
        assert_eq!(posts[0]["note"], serde_json::Value::Null);
        // The status is shown, or the reviewer would decide again and get a 409.
        assert_eq!(posts[0]["approvalStatus"], serde_json::json!("rejected"));
    }

    #[tokio::test]
    async fn the_reviewers_own_words_still_come_back_to_them() {
        // A reviewer still sees their own reason.
        let harness = Harness::new().await;
        let post = pending_post(&harness).await;
        let token = mint_link(&harness, &post).await;

        let rejected = harness
            .post_raw_json(
                &format!("/api/session/review/{token}"),
                serde_json::json!({
                    "postId": post,
                    "decision": "reject",
                    "reason": "Wrong week for this one.",
                }),
            )
            .await;
        assert_eq!(rejected.status, 200, "{}", rejected.body());

        let page = harness
            .get_raw_json(&format!("/api/session/review/{token}"))
            .await;
        let data = page.data();
        let posts = data["posts"].as_array().expect("an array");
        assert_eq!(
            posts[0]["note"],
            serde_json::json!("Dana at Acme: Wrong week for this one."),
            "the reviewer cannot see their own reason: {}",
            page.body()
        );
    }

    #[tokio::test]
    async fn a_link_covers_only_the_workspace_it_was_minted_for() {
        // RLS keys on `team_id` only, so the attach statement must also check the workspace.
        // `the_attach_is_bounded_by_the_workspace` in `crates/db` guards the statement text.
        let harness = Harness::new().await;
        let post = pending_post(&harness).await;

        let minted = harness
            .post_as_session(
                &harness.session,
                "/api/session/review/links",
                serde_json::json!({
                    "recipientLabel": "Dana at Acme",
                    "postIds": [post],
                    // A real workspace in the same team, and not the one the post lives in.
                    "workspaceId": harness.bare_workspace,
                }),
            )
            .await;
        assert_eq!(minted.status, 201, "{}", minted.body());
        assert_eq!(
            minted.data()["postIds"].as_array().map(Vec::len),
            Some(0),
            "a post from another workspace was attached to this link: {}",
            minted.body()
        );
        assert_eq!(
            minted.data()["skipped"],
            serde_json::json!(1),
            "the caller was not told the post did not join the link"
        );

        // The reviewer's page is empty: that is what the client actually reads.
        let token = minted.data()["url"]
            .as_str()
            .expect("a url")
            .rsplit('/')
            .next()
            .expect("a token")
            .to_owned();
        let page = harness
            .get_raw_json(&format!("/api/session/review/{token}"))
            .await;
        assert_eq!(page.status, 200, "{}", page.body());
        assert_eq!(
            page.data()["posts"].as_array().map(Vec::len),
            Some(0),
            "the reviewer can read a post from a workspace the link was not minted for: {}",
            page.body()
        );
    }

    #[tokio::test]
    async fn a_member_re_opening_an_external_rejection_hides_the_label_from_its_author() {
        // `reviewers_own_words` is `approval_decided_by.is_none() && batch matches`. A member
        // re-opening stamps their user id, so the reviewer stops seeing their own label. That is
        // the safe direction; relaxing the check would leak internal notes.
        let harness = Harness::new().await;
        let post = pending_post(&harness).await;
        let token = mint_link(&harness, &post).await;

        let rejected = harness
            .post_raw_json(
                &format!("/api/session/review/{token}"),
                serde_json::json!({
                    "postId": post,
                    "decision": "reject",
                    "reason": "Wrong week for this one.",
                }),
            )
            .await;
        assert_eq!(rejected.status, 200, "{}", rejected.body());

        // A member puts it back in the queue, saying nothing.
        let reopened = harness
            .post_as_session(
                &harness.session,
                &format!("/api/v1/posts/{post}/reject"),
                serde_json::json!({}),
            )
            .await;
        assert_eq!(reopened.status, 200, "{}", reopened.body());
        // The note survives the re-open and the team can still read it.
        assert_eq!(
            reopened.data()["approval"]["note"],
            serde_json::json!("Dana at Acme: Wrong week for this one.")
        );

        let page = harness
            .get_raw_json(&format!("/api/session/review/{token}"))
            .await;
        let data = page.data();
        let posts = data["posts"].as_array().expect("an array");
        assert_eq!(posts.len(), 1, "the post left the link: {}", page.body());
        assert_eq!(
            posts[0]["approvalStatus"],
            serde_json::json!("pending"),
            "the reviewer must be told it is theirs to decide again"
        );
        assert_eq!(
            posts[0]["note"],
            serde_json::Value::Null,
            "the check must err shut once a member has stamped the row: {}",
            page.body()
        );
    }

    #[tokio::test]
    async fn one_reviewers_label_cannot_reach_another_reviewers_link() {
        // External decisions write no user id, so a re-attached post would show Dana's label on
        // Sam's page. `ATTACH_TO_BATCH` only takes pending posts on no batch; both cases below.
        let harness = Harness::new().await;
        let post = pending_post(&harness).await;
        let first = mint_link(&harness, &post).await;

        assert_eq!(
            harness
                .post_raw_json(
                    &format!("/api/session/review/{first}"),
                    serde_json::json!({
                        "postId": post,
                        "decision": "reject",
                        "reason": "Not this one.",
                    }),
                )
                .await
                .status,
            200
        );

        // Decided, so it may not join a second link.
        let second = harness
            .post_as_session(
                &harness.session,
                "/api/session/review/links",
                serde_json::json!({
                    "recipientLabel": "Sam at Northwind",
                    "postIds": [post],
                }),
            )
            .await;
        assert_eq!(second.status, 201, "{}", second.body());
        assert_eq!(
            second.data()["skipped"],
            serde_json::json!(1),
            "a decided post joined a second reviewer's link: {}",
            second.body()
        );

        // Re-opened: pending again, but still held by its first batch.
        assert_eq!(
            harness
                .post_as_session(
                    &harness.session,
                    &format!("/api/v1/posts/{post}/reject"),
                    serde_json::json!({}),
                )
                .await
                .status,
            200
        );
        let third = harness
            .post_as_session(
                &harness.session,
                "/api/session/review/links",
                serde_json::json!({
                    "recipientLabel": "Sam at Northwind",
                    "postIds": [post],
                }),
            )
            .await;
        assert_eq!(third.status, 201, "{}", third.body());
        assert_eq!(
            third.data()["skipped"],
            serde_json::json!(1),
            "a re-opened post was moved onto another reviewer's link, carrying the first \
             reviewer's label: {}",
            third.body()
        );
        let token = third.data()["url"]
            .as_str()
            .expect("a url")
            .rsplit('/')
            .next()
            .expect("a token")
            .to_owned();
        let page = harness
            .get_raw_json(&format!("/api/session/review/{token}"))
            .await;
        let body = page.body().to_string();
        assert!(
            !body.contains("Dana at Acme"),
            "one reviewer's label reached another's page: {body}"
        );
    }

    #[tokio::test]
    async fn the_review_page_carries_the_team_branding_only_when_white_label_is_on() {
        let harness = Harness::new().await;
        let post = pending_post(&harness).await;
        let token = mint_link(&harness, &post).await;

        let plain = harness
            .get_raw_json(&format!("/api/session/review/{token}"))
            .await;
        assert_eq!(plain.status, 200, "{}", plain.body());
        assert_eq!(
            plain.data()["branding"]["poweredBy"],
            serde_json::json!(true)
        );
        assert_eq!(plain.data()["branding"]["name"], serde_json::Value::Null);

        let saved = harness
            .patch_as_session(
                &harness.session,
                "/api/session/team/branding",
                serde_json::json!({
                    "enabled": true,
                    "displayName": "Acme Studio",
                    "logoUrl": "https://acme.example/logo.png",
                    "accentColor": "#ff0066",
                }),
            )
            .await;
        assert_eq!(saved.status, 200, "{}", saved.body());

        let branded = harness
            .get_raw_json(&format!("/api/session/review/{token}"))
            .await;
        let branding = &branded.data()["branding"];
        assert_eq!(branding["name"], serde_json::json!("Acme Studio"));
        assert_eq!(branding["accentColor"], serde_json::json!("#ff0066"));
        assert_eq!(branding["poweredBy"], serde_json::json!(false));
    }

    #[tokio::test]
    async fn a_visitor_comments_under_a_name_and_the_team_is_told() {
        let harness = Harness::new().await;
        let post = pending_post(&harness).await;
        let token = mint_link(&harness, &post).await;
        let path = format!("/api/session/review/{token}/comments");

        let nameless = harness
            .post_raw_json(
                &path,
                serde_json::json!({ "postId": post, "body": "Love it" }),
            )
            .await;
        assert_eq!(nameless.status, 400);

        let commented = harness
            .post_raw_json(
                &path,
                serde_json::json!({ "postId": post, "name": "Dana", "body": "Love it" }),
            )
            .await;
        assert_eq!(commented.status, 201, "{}", commented.body());
        assert_eq!(
            commented.data()["authorKind"],
            serde_json::json!("reviewer")
        );

        let page = harness
            .get_raw_json(&format!("/api/session/review/{token}"))
            .await;
        assert_eq!(
            page.data()["comments"][&post][0]["author"],
            serde_json::json!("Dana")
        );
        assert!(
            harness
                .store
                .queued_jobs()
                .iter()
                .any(|(_, job)| job.kind == "email.notify"
                    && job.payload["event"] == serde_json::json!("comment_added"))
        );
    }
}
