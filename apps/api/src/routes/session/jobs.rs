//! The team's own background work, read.
//!
//! Lets a customer see why paid work failed (a `dead` job carries the worker's last error).
//! First-party only: a job's `kind` is free text so a new kind is a deploy, not a public contract,
//! and the retry policy belongs to the worker. Any team member may read it: a job row names no
//! person.

use axum::extract::State;
use axum::response::Response;
use looptake_core::JobId;
use looptake_db::enums::JobStatus;

use crate::envelope::ok;
use crate::error::ApiError;
use crate::extract::{Id, Query, SessionAuth};
use crate::routes::view;
use crate::state::AppState;

/// How many rows the screen asks for when it says nothing.
///
/// A screen, not an export. A caller may ask for up to `looptake_db::jobs::MAX_LIST_LIMIT`; the
/// statement clamps it.
const DEFAULT_LIMIT: i64 = 50;

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Filter {
    /// One status, matched exactly. Absent means every status.
    pub status: Option<String>,
    /// How many rows. Clamped by `looptake_db::jobs::list`, not here.
    pub limit: Option<i64>,
}

/// `GET /jobs` — the team's queue, newest first.
///
/// The status filter is validated against the four CHECK values: an unknown one is a caller's
/// mistake, and an empty answer would falsely say the queue is empty.
pub async fn list(
    State(state): State<AppState>,
    auth: SessionAuth,
    Query(filter): Query<Filter>,
) -> Result<Response, ApiError> {
    let status = filter
        .status
        .as_deref()
        .map(|raw| {
            raw.parse::<JobStatus>().map_err(|_| {
                ApiError::Invalid("`status` must be pending, running, succeeded or dead.")
            })
        })
        .transpose()?;

    let rows = state
        .store
        .jobs(auth.team, status, filter.limit.unwrap_or(DEFAULT_LIMIT))
        .await?;

    Ok(ok(serde_json::json!({
        "jobs": rows.iter().map(view::job).collect::<Vec<_>>(),
    })))
}

/// `GET /jobs/{id}` — one job.
///
/// 404 for an unknown id, another team's job, and a job with no team: the tenant policy gives the
/// same answer so a caller cannot learn whether an id exists elsewhere.
pub async fn show(
    State(state): State<AppState>,
    auth: SessionAuth,
    Id(id): Id<JobId>,
) -> Result<Response, ApiError> {
    let row = state.store.job(auth.team, id).await?;
    Ok(ok(view::job(&row)))
}

#[cfg(test)]
mod tests {
    use looptake_core::JobId;
    use looptake_db::enums::JobStatus;

    use crate::store::InsightStore as _;
    use crate::testing::Harness;

    /// Queue one job for a team, returning its id.
    ///
    /// Through the store, because the rows this screen needs (another team's work, a dead job) are
    /// ones no route produces.
    async fn queue(
        harness: &Harness,
        team: looptake_core::TeamId,
        kind: &str,
        payload: serde_json::Value,
    ) -> JobId {
        let id = JobId::generate(harness.state.entropy.as_ref());
        harness
            .store
            .enqueue(
                team,
                looptake_db::jobs::NewJob {
                    id,
                    workspace_id: None,
                    kind: kind.to_owned(),
                    payload,
                    run_at: None,
                    priority: None,
                    max_attempts: None,
                    dedupe_key: None,
                },
            )
            .await
            .expect("the double queues")
    }

    #[tokio::test]
    async fn the_queue_reads_newest_first_and_says_why_a_job_died() {
        let harness = Harness::new().await;
        let first = queue(
            &harness,
            harness.team,
            crate::jobs::CONTENT_RENDER,
            serde_json::json!({ "contentId": harness.content }),
        )
        .await;
        harness.clock.advance(chrono::Duration::seconds(60));
        let second = queue(
            &harness,
            harness.team,
            crate::jobs::POST_PUBLISH,
            serde_json::json!({ "postId": harness.post }),
        )
        .await;
        assert!(harness.store.finish_job(
            first,
            JobStatus::Dead,
            Some("lease expired; worker presumed dead"),
        ));

        let reply = harness
            .get_as_session(&harness.session, "/api/session/jobs")
            .await;
        assert_eq!(reply.status, 200, "{}", reply.body());
        let rows = reply.data()["jobs"].clone();
        let rows = rows.as_array().expect("an array").clone();
        assert_eq!(rows.len(), 2, "{rows:?}");

        // Newest first: the publish was queued a minute after the render.
        assert_eq!(rows[0]["id"], serde_json::json!(second));
        assert_eq!(rows[1]["id"], serde_json::json!(first));

        // A `dead` job says what killed it.
        assert_eq!(rows[1]["status"], serde_json::json!("dead"));
        assert_eq!(
            rows[1]["lastError"],
            serde_json::json!("lease expired; worker presumed dead")
        );
        assert_eq!(
            rows[1]["kind"],
            serde_json::json!(crate::jobs::CONTENT_RENDER)
        );
        assert!(
            rows[1]["finishedAt"].is_string(),
            "a terminal job with no finish time is a row Postgres cannot hold: {:?}",
            rows[1]
        );
        // A live one has neither.
        assert_eq!(rows[0]["status"], serde_json::json!("pending"));
        assert_eq!(rows[0]["lastError"], serde_json::json!(null));
        assert_eq!(rows[0]["finishedAt"], serde_json::json!(null));
    }

    #[tokio::test]
    async fn one_job_is_readable_by_id_and_another_teams_is_not() {
        let harness = Harness::new().await;
        let mine = queue(
            &harness,
            harness.team,
            crate::jobs::CONTENT_RENDER,
            serde_json::json!({ "contentId": harness.content }),
        )
        .await;
        let theirs = queue(
            &harness,
            harness.other_team,
            crate::jobs::CONTENT_RENDER,
            serde_json::json!({ "contentId": harness.other_content }),
        )
        .await;

        let ours = harness
            .get_as_session(&harness.session, &format!("/api/session/jobs/{mine}"))
            .await;
        assert_eq!(ours.status, 200, "{}", ours.body());
        assert_eq!(ours.data()["id"], serde_json::json!(mine));

        // The same answer as "no such job", so an id's existence elsewhere does not leak.
        let not_ours = harness
            .get_as_session(&harness.session, &format!("/api/session/jobs/{theirs}"))
            .await;
        assert_eq!(not_ours.status, 404, "{}", not_ours.body());

        let listed = harness
            .get_as_session(&harness.session, "/api/session/jobs")
            .await;
        let rows = listed.data()["jobs"].clone();
        let ids: Vec<_> = rows
            .as_array()
            .expect("an array")
            .iter()
            .map(|row| row["id"].clone())
            .collect();
        assert_eq!(ids, vec![serde_json::json!(mine)], "{rows:?}");
    }

    #[tokio::test]
    async fn the_status_filter_selects_and_an_unknown_status_is_refused() {
        let harness = Harness::new().await;
        let dead = queue(
            &harness,
            harness.team,
            crate::jobs::CONTENT_RENDER,
            serde_json::json!({}),
        )
        .await;
        let live = queue(
            &harness,
            harness.team,
            crate::jobs::POST_PUBLISH,
            serde_json::json!({}),
        )
        .await;
        assert!(harness.store.finish_job(dead, JobStatus::Dead, Some("no")));

        let only_dead = harness
            .get_as_session(&harness.session, "/api/session/jobs?status=dead")
            .await;
        let rows = only_dead.data()["jobs"].clone();
        let rows = rows.as_array().expect("an array").clone();
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0]["id"], serde_json::json!(dead));

        let only_pending = harness
            .get_as_session(&harness.session, "/api/session/jobs?status=pending")
            .await;
        let rows = only_pending.data()["jobs"].clone();
        let rows = rows.as_array().expect("an array").clone();
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0]["id"], serde_json::json!(live));

        // An unknown status is refused, not answered with an empty list.
        let nonsense = harness
            .get_as_session(&harness.session, "/api/session/jobs?status=stuck")
            .await;
        assert_eq!(nonsense.status, 400, "{}", nonsense.body());
    }

    #[tokio::test]
    async fn a_payload_gives_up_its_ids_and_nothing_else() {
        // `view::payload_refs`: a payload holds captions, prompts, storage keys, signed URLs and webhook
        // bodies, so only id references are shown.
        let harness = Harness::new().await;
        let id = queue(
            &harness,
            harness.team,
            crate::jobs::WEBHOOK_DELIVER,
            serde_json::json!({
                "contentId": harness.content,
                "webhookId": "not-a-uuid",
                "caption": "the customer's unpublished copy",
                "url": "https://hooks.example.com/secret-path",
                "secret": "whsec_live_do_not_print_me",
                "release": { "refId": harness.content, "kind": "content" },
            }),
        )
        .await;

        let reply = harness
            .get_as_session(&harness.session, &format!("/api/session/jobs/{id}"))
            .await;
        assert_eq!(reply.status, 200, "{}", reply.body());
        let refs = reply.data()["refs"].clone();

        // What survives: a member named `…Id` whose value parses as a UUID.
        assert_eq!(refs["contentId"], serde_json::json!(harness.content));
        // What does not: a non-id name, an `…Id` that is not a UUID, a nested member, and the secrets.
        assert_eq!(refs.as_object().expect("an object").len(), 1, "{refs:?}");

        // None of it is anywhere in the response, under any name.
        let body = reply.text();
        for leak in [
            "the customer's unpublished copy",
            "whsec_live_do_not_print_me",
            "hooks.example.com",
        ] {
            assert!(!body.contains(leak), "the payload leaked `{leak}`: {body}");
        }
    }

    #[tokio::test]
    async fn the_queue_holds_no_second_row_for_a_key_that_is_still_live() {
        // `0019`'s partial unique index: the in-memory store must also refuse a second live job with the
        // same key.
        let harness = Harness::new().await;
        let first = harness
            .store
            .enqueue(
                harness.team,
                crate::jobs::brand_analyze(
                    JobId::generate(harness.state.entropy.as_ref()),
                    harness.workspace,
                    "https://northwind.example",
                ),
            )
            .await
            .expect("queued");
        let second = harness
            .store
            .enqueue(
                harness.team,
                crate::jobs::brand_analyze(
                    JobId::generate(harness.state.entropy.as_ref()),
                    harness.workspace,
                    "https://northwind.example",
                ),
            )
            .await
            .expect("queued");
        assert_eq!(
            first, second,
            "a second live job under one dedupe key: `looptake_enqueue_job` returns the first one's id"
        );

        let rows = harness
            .get_as_session(&harness.session, "/api/session/jobs")
            .await
            .data()["jobs"]
            .clone();
        assert_eq!(rows.as_array().expect("an array").len(), 1, "{rows:?}");

        // The key frees up once the job finishes, so a failed analysis can run again.
        assert!(harness.store.finish_job(first, JobStatus::Succeeded, None));
        let third = harness
            .store
            .enqueue(
                harness.team,
                crate::jobs::brand_analyze(
                    JobId::generate(harness.state.entropy.as_ref()),
                    harness.workspace,
                    "https://northwind.example",
                ),
            )
            .await
            .expect("queued");
        assert_ne!(third, first);
        let rows = harness
            .get_as_session(&harness.session, "/api/session/jobs")
            .await
            .data()["jobs"]
            .clone();
        assert_eq!(rows.as_array().expect("an array").len(), 2, "{rows:?}");
    }
}
