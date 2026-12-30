//! `plan.ending`: tell a team's owners that the plan they paid for in advance ends soon.
//!
//! The payment that sets the end queues one job for each reminder. A later payment moves the end
//! and queues its own, so a job whose end is not the plan's end any more sends nothing.

use chrono::{DateTime, Utc};
use looptake_core::Allowance;
use looptake_db::jobs::Job;
use looptake_db::teams::members::Role;
use looptake_providers::email::templates;
use serde::Deserialize;

use crate::context::WorkerContext;
use crate::error::WorkerResult;
use crate::jobs::{email, payload, team};

/// What a reminder is told.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EndingPayload {
    /// The end of the plan when the job was queued.
    pub until: DateTime<Utc>,
}

/// Queue the reminder for each owner, if the plan still ends when the job says.
///
/// # Errors
///
/// [`WorkerError`](crate::error::WorkerError) from the store, normally retriable.
pub async fn run(context: &WorkerContext, job: &Job) -> WorkerResult<serde_json::Value> {
    let team = team(job)?;
    let input: EndingPayload = payload(job)?;
    let plan = match context.usage.allowance(team, context.now()).await? {
        Allowance::Plan(plan) if plan.prepaid_until == Some(input.until) => plan.plan.plan(),
        _ => return Ok(serde_json::json!({ "queued": 0 })),
    };

    let audience = context.notify.audience(team).await?;
    let url = format!("{}/app/settings/billing", context.config.public_url());
    let mut queued = 0_usize;
    for owner in audience
        .recipients
        .iter()
        .filter(|recipient| recipient.role == Role::Owner)
    {
        let message = templates::plan_ending(&owner.email, plan.name, input.until, &url);
        let id = looptake_core::JobId::from_uuid(context.uuid());
        let dedupe = format!("email.send:{}:{}", job.id, owner.user_id);
        context
            .queue
            .enqueue(None, &email::send_job(id, &message, Some(dedupe)))
            .await?;
        queued += 1;
    }
    Ok(serde_json::json!({ "queued": queued }))
}

#[cfg(test)]
mod tests {
    use chrono::TimeDelta;
    use looptake_core::{Interval, PlanId, Purchase};
    use looptake_db::notifications::{Preferences, Recipient};

    use super::*;
    use crate::harness::{Harness, job, team};
    use crate::jobs::JobKind;

    fn recipient(role: Role, email: &str, id: u128) -> Recipient {
        Recipient {
            user_id: looptake_core::UserId::from_uuid(uuid::Uuid::from_u128(id)),
            email: email.to_owned(),
            name: None,
            role,
            workspace_ids: None,
            preferences: Preferences::default(),
        }
    }

    /// A team on a prepaid month of Plus, with an owner and an editor. Returns the plan's end.
    fn prepaid(h: &Harness) -> DateTime<Utc> {
        h.store.seed_team(team(), h.now());
        let plan = Purchase {
            plan: PlanId::Plus,
            interval: Interval::Monthly,
            seats: 1,
        }
        .applied_to(None, (0, 0), h.now());
        let until = plan.period_end;
        h.store.set_subscription(team(), plan);
        h.store.set_audience(
            team(),
            crate::ports::Audience {
                sender: None,
                active: true,
                recipients: vec![
                    recipient(Role::Owner, "owner@plans.example", 1),
                    recipient(Role::Editor, "editor@plans.example", 2),
                ],
            },
        );
        until
    }

    fn reminder(until: DateTime<Utc>) -> Job {
        job(
            JobKind::PlanEnding,
            Some(team()),
            serde_json::json!({ "until": until, "days": 7 }),
        )
    }

    #[tokio::test]
    async fn the_owner_hears_that_the_plan_ends() {
        let h = Harness::new();
        let until = prepaid(&h);
        h.advance(until - h.now() - TimeDelta::days(7));
        let output = run(&h.context, &reminder(until)).await.expect("runs");
        assert_eq!(output["queued"], 1);
        let mails = h.store.enqueued_of(JobKind::EmailSend.as_str());
        assert_eq!(mails.len(), 1);
        assert_eq!(mails[0].payload["to"], "owner@plans.example");
        let subject = mails[0].payload["subject"].as_str().unwrap_or_default();
        assert!(
            subject.starts_with("Your Looptake Plus plan ends on "),
            "{subject}"
        );
    }

    #[tokio::test]
    async fn a_plan_that_got_more_time_or_ended_sends_nothing() {
        let h = Harness::new();
        let until = prepaid(&h);
        let moved = run(&h.context, &reminder(until - TimeDelta::days(30)))
            .await
            .expect("runs");
        assert_eq!(moved["queued"], 0, "another end");
        h.advance(until - h.now() + TimeDelta::days(1));
        let ended = run(&h.context, &reminder(until)).await.expect("runs");
        assert_eq!(ended["queued"], 0);
        assert!(h.store.enqueued_of(JobKind::EmailSend.as_str()).is_empty());
    }
}
