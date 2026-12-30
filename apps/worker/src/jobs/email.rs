//! `email.send` sends one message. `email.notify` fans a team event out to the members who want
//! it, as one `email.send` each.
//!
//! Retries come from the queue: a timeout, `429` or `5xx` from the mail service is retriable, a
//! refused message is not. With no mailer configured the message is logged and dropped.

use looptake_core::{TeamId, UserId, WorkspaceId};
use looptake_db::branding::TeamBranding;
use looptake_db::jobs::{Job, NewJob};
use looptake_db::notifications::{Event, Recipient};
use looptake_db::teams::members::Role;
use looptake_providers::EmailMessage;
use looptake_providers::email::templates::{self, Sender};
use serde::Deserialize;

use crate::context::WorkerContext;
use crate::error::{WorkerError, WorkerResult};
use crate::jobs::{JobKind, payload, team};

/// Attempts before a message is buried. Backoff spreads them over roughly an hour.
pub const SEND_MAX_ATTEMPTS: i32 = 8;

/// Ahead of renders: somebody is usually waiting for this mail.
const SEND_PRIORITY: i32 = 50;

/// The queued job for one message. Belongs to no team, so it never shows in a team's job list.
#[must_use]
pub fn send_job(
    id: looptake_core::JobId,
    message: &EmailMessage,
    dedupe: Option<String>,
) -> NewJob {
    NewJob {
        id,
        workspace_id: None,
        kind: JobKind::EmailSend.as_str().to_owned(),
        payload: serde_json::to_value(message).unwrap_or_else(|_| serde_json::json!({})),
        run_at: None,
        priority: Some(SEND_PRIORITY),
        max_attempts: Some(SEND_MAX_ATTEMPTS),
        dedupe_key: dedupe,
    }
}

/// `email.send`.
pub async fn run_send(context: &WorkerContext, job: &Job) -> WorkerResult<serde_json::Value> {
    let message: EmailMessage = payload(job)?;
    context.mailer.send(&message).await?;
    let domain = message.to.split_once('@').map_or("", |(_, domain)| domain);
    Ok(serde_json::json!({
        "toDomain": domain,
        "delivered": context.mailer.delivers(),
    }))
}

/// What `email.notify` carries.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotifyPayload {
    pub event: String,
    #[serde(default)]
    pub workspace_id: Option<WorkspaceId>,
    #[serde(default)]
    pub exclude_user_id: Option<UserId>,
    /// App path the mail links to, such as `/app/approvals`.
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub workspace_name: Option<String>,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub excerpt: Option<String>,
    #[serde(default)]
    pub count: Option<usize>,
    #[serde(default)]
    pub reason: Option<String>,
    /// The month's credits, for a mail about usage.
    #[serde(default)]
    pub used: Option<i64>,
    #[serde(default)]
    pub total: Option<i64>,
}

/// Which roles hear about an event.
#[must_use]
pub const fn role_hears(event: Event, role: Role) -> bool {
    match event {
        Event::ApprovalRequested => matches!(
            role,
            Role::Owner | Role::Admin | Role::Reviewer | Role::Client
        ),
        Event::CommentAdded => true,
        Event::PostFailed => matches!(
            role,
            Role::Owner | Role::Admin | Role::Editor | Role::Contributor
        ),
        Event::UsageHigh | Event::FirstVideo => matches!(role, Role::Owner),
    }
}

/// The white-label sender for a team, when it has one.
#[must_use]
pub fn sender_for(branding: Option<&TeamBranding>) -> Option<Sender> {
    let branding = branding.filter(|row| row.is_active())?;
    let name = branding
        .display_name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())?;
    Some(Sender {
        name: name.to_owned(),
        accent: branding
            .accent_color
            .clone()
            .unwrap_or_else(|| Sender::looptake().accent),
        reply_to: branding.support_email.clone(),
    })
}

/// `email.notify`.
pub async fn run_notify(context: &WorkerContext, job: &Job) -> WorkerResult<serde_json::Value> {
    let team = team(job)?;
    let input: NotifyPayload = payload(job)?;
    let event = Event::parse(&input.event)
        .ok_or_else(|| WorkerError::payload(format!("unknown event `{}`", input.event)))?;

    let audience = context.notify.audience(team).await?;
    if event == Event::FirstVideo && audience.active {
        return Ok(serde_json::json!({ "event": event.as_str(), "queued": 0 }));
    }
    // A mail about usage says what the team has now, not when the job was queued.
    let allowance = context.usage.allowance(team, context.now()).await?;
    let sender = audience.sender.clone().unwrap_or_default();
    let path = input
        .path
        .as_deref()
        .filter(|path| path.starts_with('/'))
        .unwrap_or("/app");
    let url = format!("{}{path}", context.config.public_url());

    let mut queued = 0_usize;
    for recipient in audience
        .recipients
        .iter()
        .filter(|r| wanted(r, event, &input))
    {
        let mut message = compose(event, &recipient.email, &sender, &input, &allowance, &url);
        if event.is_nudge() {
            let entropy = context.entropy.as_ref();
            let token = context
                .notify
                .nudge(team, recipient.user_id, event, context.now(), entropy)
                .await?;
            let Some(token) = token else { continue };
            let base = context.config.public_url();
            message.unsubscribe = Some(format!("{base}/api/mail/unsubscribe?t={token}"));
        }
        let dedupe = format!("email.send:{}:{}", job.id, recipient.user_id);
        context
            .queue
            .enqueue(
                None,
                &send_job(
                    looptake_core::JobId::from_uuid(context.uuid()),
                    &message,
                    Some(dedupe),
                ),
            )
            .await?;
        queued += 1;
    }
    Ok(serde_json::json!({ "event": event.as_str(), "queued": queued }))
}

fn wanted(recipient: &Recipient, event: Event, input: &NotifyPayload) -> bool {
    recipient.preferences.wants(event)
        && role_hears(event, recipient.role)
        && recipient.reaches(input.workspace_id)
        && Some(recipient.user_id) != input.exclude_user_id
}

fn compose(
    event: Event,
    to: &str,
    sender: &Sender,
    input: &NotifyPayload,
    allowance: &looptake_core::Allowance,
    url: &str,
) -> EmailMessage {
    let workspace = input.workspace_name.as_deref().unwrap_or("your workspace");
    match event {
        Event::ApprovalRequested => {
            templates::approval_requested(to, sender, workspace, input.count.unwrap_or(1), url)
        }
        Event::CommentAdded => templates::comment_added(
            to,
            sender,
            input.author.as_deref().unwrap_or("Someone"),
            input.excerpt.as_deref().unwrap_or(""),
            url,
        ),
        Event::UsageHigh => templates::usage_high(
            to,
            sender,
            (input.used.unwrap_or(0), input.total.unwrap_or(0)),
            allowance.period().end,
            allowance.features().own_keys,
            url,
        ),
        Event::FirstVideo => templates::first_video(to, sender, url),
        Event::PostFailed => templates::post_failed(
            to,
            sender,
            input
                .reason
                .as_deref()
                .unwrap_or("A post could not be published. Open it to see why."),
            url,
        ),
    }
}

/// Queue a `post_failed` notification. Best effort: a failure is logged, never raised.
pub async fn notify_post_failed(
    context: &WorkerContext,
    team: TeamId,
    workspace: WorkspaceId,
    post: looptake_core::PostId,
) {
    let job = NewJob {
        id: looptake_core::JobId::from_uuid(context.uuid()),
        workspace_id: Some(workspace),
        kind: JobKind::EmailNotify.as_str().to_owned(),
        payload: serde_json::json!({
            "event": Event::PostFailed.as_str(),
            "workspaceId": workspace,
            "path": format!("/app/posts?post={post}"),
        }),
        run_at: None,
        priority: Some(SEND_PRIORITY),
        max_attempts: None,
        dedupe_key: Some(format!("email.notify:post_failed:{post}")),
    };
    if let Err(error) = context.queue.enqueue(Some(team), &job).await {
        tracing::warn!(%error, post = %post, "could not queue the post-failed email");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::Harness;
    use crate::ports::Audience;
    use looptake_db::notifications::Preferences;
    use looptake_providers::ProviderError;

    fn recipient(n: u128, role: Role, workspaces: Option<Vec<WorkspaceId>>) -> Recipient {
        Recipient {
            user_id: UserId::from_uuid(uuid::Uuid::from_u128(n)),
            email: format!("user{n}@example.com"),
            name: None,
            role,
            workspace_ids: workspaces,
            preferences: Preferences::default(),
        }
    }

    fn job(kind: JobKind, team: Option<TeamId>, payload: serde_json::Value) -> Job {
        crate::harness::job(kind, team, payload)
    }

    #[tokio::test]
    async fn a_message_is_sent_once_and_a_server_error_is_retried() {
        let h = Harness::new();
        let message = templates::password_reset("a@example.com", "https://x.test/r");
        let payload = serde_json::to_value(&message).expect("json");

        h.mailer.push_error(ProviderError::Unavailable {
            provider: "email",
            status: 503,
            message: "busy".to_owned(),
        });
        let first = run_send(&h.context, &job(JobKind::EmailSend, None, payload.clone())).await;
        assert!(first.expect_err("503").is_retriable());

        run_send(&h.context, &job(JobKind::EmailSend, None, payload))
            .await
            .expect("sent");
        assert_eq!(h.mailer.sent(), vec![message]);
    }

    #[tokio::test]
    async fn a_bad_address_is_not_retried() {
        let h = Harness::new();
        let mut message = templates::verify_email("a@example.com", "https://x.test/v");
        message.to = "nobody".to_owned();
        let payload = serde_json::to_value(&message).expect("json");
        let error = run_send(&h.context, &job(JobKind::EmailSend, None, payload))
            .await
            .expect_err("refused");
        assert!(!error.is_retriable());
        assert!(h.mailer.sent().is_empty());
    }

    #[tokio::test]
    async fn a_notification_reaches_the_right_people_once_each() {
        let h = Harness::new();
        let team = TeamId::from_uuid(uuid::Uuid::from_u128(1));
        let here = WorkspaceId::from_uuid(uuid::Uuid::from_u128(10));
        let elsewhere = WorkspaceId::from_uuid(uuid::Uuid::from_u128(11));
        let mut muted = recipient(5, Role::Admin, None);
        muted.preferences.post_failed = false;
        h.store.set_audience(
            team,
            Audience {
                recipients: vec![
                    recipient(2, Role::Owner, None),
                    recipient(3, Role::Client, Some(vec![here])),
                    recipient(4, Role::Editor, Some(vec![elsewhere])),
                    muted,
                    recipient(6, Role::Editor, None),
                ],
                sender: None,
                active: true,
            },
        );

        let result = run_notify(
            &h.context,
            &job(
                JobKind::EmailNotify,
                Some(team),
                serde_json::json!({
                    "event": "post_failed",
                    "workspaceId": here,
                    "path": "/app/posts",
                }),
            ),
        )
        .await
        .expect("fanned out");
        // Owner and the unrestricted editor. Not the client (role), not the editor elsewhere
        // (workspace), not the admin who switched it off.
        assert_eq!(result["queued"], serde_json::json!(2));
        let sent: Vec<String> = h
            .store
            .enqueued()
            .iter()
            .filter(|job| job.kind == "email.send")
            .map(|job| job.payload["to"].as_str().unwrap_or_default().to_owned())
            .collect();
        assert_eq!(sent, vec!["user2@example.com", "user6@example.com"]);
        assert!(h.store.enqueued().iter().all(|job| job.team_id.is_none()));
    }

    fn nudge(event: &str) -> Job {
        job(
            JobKind::EmailNotify,
            Some(TeamId::from_uuid(uuid::Uuid::from_u128(1))),
            serde_json::json!({ "event": event, "used": 1_440, "total": 1_800, "path": "/app" }),
        )
    }

    /// A team with an owner and an admin, which has run a job or not.
    fn audience(h: &Harness, active: bool) {
        h.store.set_audience(
            TeamId::from_uuid(uuid::Uuid::from_u128(1)),
            Audience {
                recipients: vec![
                    recipient(2, Role::Owner, None),
                    recipient(3, Role::Admin, None),
                ],
                sender: None,
                active,
            },
        );
    }

    #[tokio::test]
    async fn a_usage_mail_reaches_the_owner_with_a_way_out_and_once_in_three_days() {
        let h = Harness::new();
        audience(&h, true);
        let sent = run_notify(&h.context, &nudge("usage_high")).await;
        assert_eq!(sent.expect("runs")["queued"], 1);
        let mail = &h.store.enqueued_of("email.send")[0].payload;
        assert_eq!(mail["subject"], "80% of this month's credits are used");
        assert!(
            mail["unsubscribe"]
                .as_str()
                .is_some_and(|url| url.ends_with("/api/mail/unsubscribe?t=token-usage_high")),
            "{mail}"
        );

        h.advance(chrono::TimeDelta::days(2));
        let soon = run_notify(&h.context, &nudge("usage_high")).await;
        assert_eq!(soon.expect("runs")["queued"], 0, "two days later");
        h.advance(chrono::TimeDelta::days(1));
        let later = run_notify(&h.context, &nudge("usage_high")).await;
        assert_eq!(later.expect("runs")["queued"], 1);
    }

    #[tokio::test]
    async fn the_first_video_mail_stops_when_the_team_made_something() {
        let h = Harness::new();
        audience(&h, true);
        let made = run_notify(&h.context, &nudge("first_video")).await;
        assert_eq!(made.expect("runs")["queued"], 0);
        audience(&h, false);
        let nothing = run_notify(&h.context, &nudge("first_video")).await;
        assert_eq!(nothing.expect("runs")["queued"], 1);
    }

    #[test]
    fn a_white_label_sender_needs_it_switched_on_and_named() {
        let branding = TeamBranding {
            team_id: TeamId::from_uuid(uuid::Uuid::from_u128(1)),
            enabled: true,
            display_name: Some("Acme Studio".to_owned()),
            logo_url: None,
            accent_color: Some("#ff0066".to_owned()),
            support_email: Some("help@acme.test".to_owned()),
            custom_subdomain: None,
            updated_at: chrono::DateTime::UNIX_EPOCH,
        };
        let sender = sender_for(Some(&branding)).expect("branded");
        assert_eq!(sender.name, "Acme Studio");
        assert_eq!(sender.reply_to.as_deref(), Some("help@acme.test"));
        let off = TeamBranding {
            enabled: false,
            ..branding
        };
        assert!(sender_for(Some(&off)).is_none());
    }
}
