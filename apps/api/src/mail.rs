//! Queueing email from the API: one-off messages as `email.send`, team events as `email.notify`.
//!
//! Both are best effort from a request's point of view: a queue failure is logged and the request
//! still succeeds, because the row it created is the thing the customer asked for.

use looptake_core::{JobId, TeamId, WorkspaceId};
use looptake_db::jobs::NewJob;
use looptake_db::notifications::Event;
use looptake_providers::EmailMessage;
use looptake_providers::email::templates::Sender;

use crate::state::AppState;

/// The kind the worker sends one message under.
pub const EMAIL_SEND: &str = "email.send";
/// The kind the worker fans a team event out under.
pub const EMAIL_NOTIFY: &str = "email.notify";

/// A random token for a link, and the digest that is stored.
#[must_use]
pub fn mint_token(state: &AppState) -> (String, Vec<u8>) {
    let token = state.entropy.token(32);
    let digest = crate::crypto::digest(&token);
    (token, digest)
}

/// An absolute link into the site.
#[must_use]
pub fn link(state: &AppState, path: &str) -> String {
    format!("{}{path}", state.config.public_url.trim_end_matches('/'))
}

/// Queue one message.
pub async fn send(state: &AppState, message: &EmailMessage) {
    let job = NewJob {
        id: JobId::generate(state.entropy.as_ref()),
        workspace_id: None,
        kind: EMAIL_SEND.to_owned(),
        payload: serde_json::to_value(message).unwrap_or_else(|_| serde_json::json!({})),
        run_at: None,
        priority: Some(50),
        max_attempts: Some(8),
        dedupe_key: None,
    };
    if let Err(error) = state.store.enqueue_untenanted(job).await {
        tracing::warn!(%error, "could not queue an email");
    }
}

/// Queue a team notification. `data` carries the template fields.
pub async fn notify(
    state: &AppState,
    team: TeamId,
    event: Event,
    workspace: Option<WorkspaceId>,
    data: serde_json::Value,
) {
    notify_at(state, team, event, workspace, data, None).await;
}

/// [`notify`], sent at `run_at`.
pub async fn notify_at(
    state: &AppState,
    team: TeamId,
    event: Event,
    workspace: Option<WorkspaceId>,
    data: serde_json::Value,
    run_at: Option<chrono::DateTime<chrono::Utc>>,
) {
    let mut payload = serde_json::json!({
        "event": event.as_str(),
        "workspaceId": workspace,
    });
    if let (Some(target), Some(extra)) = (payload.as_object_mut(), data.as_object()) {
        for (key, value) in extra {
            target.insert(key.clone(), value.clone());
        }
    }
    let job = NewJob {
        id: JobId::generate(state.entropy.as_ref()),
        workspace_id: workspace,
        kind: EMAIL_NOTIFY.to_owned(),
        payload,
        run_at,
        priority: Some(50),
        max_attempts: None,
        dedupe_key: None,
    };
    if let Err(error) = state.store.enqueue(team, job).await {
        tracing::warn!(%error, "could not queue a notification");
    }
}

/// How a team signs its mail and public pages: white label when on.
pub async fn sender(state: &AppState, team: TeamId) -> Sender {
    let branding = state.store.branding(team).await.ok().flatten();
    branding
        .filter(looptake_db::branding::TeamBranding::is_active)
        .and_then(|branding| {
            let name = branding.display_name.as_deref()?.trim();
            (!name.is_empty()).then(|| Sender {
                name: name.to_owned(),
                accent: branding
                    .accent_color
                    .clone()
                    .unwrap_or_else(|| Sender::looptake().accent),
                reply_to: branding.support_email.clone(),
            })
        })
        .unwrap_or_else(Sender::looptake)
}

/// Public-page branding for a team: `{name, logoUrl, accentColor, supportEmail, poweredBy}`.
pub async fn public_branding(state: &AppState, team: TeamId) -> serde_json::Value {
    let branding = state.store.branding(team).await.ok().flatten();
    match branding {
        Some(row) if row.is_active() => serde_json::json!({
            "name": row.display_name,
            "logoUrl": row.logo_url,
            "accentColor": row.accent_color,
            "supportEmail": row.support_email,
            "poweredBy": false,
        }),
        _ => serde_json::json!({
            "name": null,
            "logoUrl": null,
            "accentColor": null,
            "supportEmail": null,
            "poweredBy": true,
        }),
    }
}
