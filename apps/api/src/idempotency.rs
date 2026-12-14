//! `Idempotency-Key`: claim, do the work, store the answer, replay it on a retry.
//!
//! The same key with the same body replays the stored response; with a different body it is a
//! `409`. A guard the handler takes, not a middleware, so the flow is visible in the handler.
//! A failed request releases its key so a retry can run, unless the failure came after a write;
//! that is why release is explicit rather than on drop.

use axum::http::HeaderMap;
use axum::response::Response;

use crate::error::ApiError;
use crate::extract::Auth;
use crate::state::AppState;

/// The header carrying the key.
pub const HEADER: &str = "idempotency-key";

/// The longest key accepted. A UUID is 36 characters; this is generous and bounded.
pub const MAX_KEY_LEN: usize = 255;

/// A claimed key, waiting to be told what happened.
#[derive(Debug, Clone)]
pub struct Receipt {
    key: String,
    endpoint: &'static str,
}

/// What claiming produced.
#[derive(Debug)]
pub enum Claim {
    /// No key was sent. The request runs and nothing is stored: a client that did not ask for a
    /// replay must not get a stale one.
    Absent,
    /// The key is ours to use. Settle the receipt when the work finishes.
    Claimed(Receipt),
    /// The work was already done under this key. Return this response verbatim.
    Replay(Response),
}

/// Read the key a request sent, if any.
///
/// # Errors
///
/// [`ApiError::Invalid`] for a key that is empty or too long.
pub fn key_of(headers: &HeaderMap) -> Result<Option<String>, ApiError> {
    let Some(raw) = headers.get(HEADER) else {
        return Ok(None);
    };
    let value = raw
        .to_str()
        .map_err(|_| ApiError::Invalid("The Idempotency-Key header is not valid text."))?
        .trim();
    if value.is_empty() {
        return Err(ApiError::Invalid("The Idempotency-Key header is empty."));
    }
    if value.len() > MAX_KEY_LEN {
        return Err(ApiError::Invalid("The Idempotency-Key header is too long."));
    }
    Ok(Some(value.to_owned()))
}

/// Claim the key this request sent, for this endpoint and this body.
///
/// `endpoint` is `&'static str` so it is never built from a path; otherwise requests to
/// `/posts/a` and `/posts/b` would record different operations under one key.
///
/// # Errors
///
/// [`ApiError::Conflict`] (`409`) when the same key arrives with a different body, or while a
/// first attempt is still running. The messages differ because the remedies differ.
pub async fn claim(
    state: &AppState,
    auth: &Auth,
    headers: &HeaderMap,
    endpoint: &'static str,
    body: &serde_json::Value,
) -> Result<Claim, ApiError> {
    let Some(key) = key_of(headers)? else {
        return Ok(Claim::Absent);
    };
    let now = state.clock.now();
    let id = looptake_core::uuid_v4(state.entropy.as_ref());

    let state_of_key = state
        .store
        .begin_key(
            auth.team,
            id,
            &key,
            endpoint,
            body,
            now,
            now + state.idempotency_ttl(),
        )
        .await?;

    match state_of_key {
        crate::store::KeyState::Fresh => Ok(Claim::Claimed(Receipt { key, endpoint })),
        crate::store::KeyState::Replay { status_code, body } => {
            Ok(Claim::Replay(render_stored(status_code, &body)))
        }
        crate::store::KeyState::InFlight => Err(ApiError::Conflict(
            "A request with this Idempotency-Key is still running. Retry in a moment.",
        )),
        crate::store::KeyState::Mismatch => Err(ApiError::Conflict(
            "This Idempotency-Key was already used with a different request body.",
        )),
    }
}

/// Whether the handler has written anything yet.
///
/// A handler that fails after a write (e.g. an enqueue after a commit) must settle the failure,
/// not release the key, or the retry writes twice. The handler sets this at the line that commits.
/// `AtomicBool` rather than `Cell` so the handler's future stays `Send`; one task sets it.
#[derive(Debug, Default)]
pub struct Wrote(std::sync::atomic::AtomicBool);

impl Wrote {
    /// Called at the line that commits. Everything after it is post-write.
    pub fn now(&self) {
        self.0.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// Whether the commit happened before the failure.
    #[must_use]
    pub fn happened(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::Relaxed)
    }
}

/// The JSON body a failure renders as, built from [`ApiError::render`] so a stored failure and a
/// live one cannot disagree. Used by [`Receipt::settle_failure`].
#[must_use]
pub fn error_body(error: &ApiError) -> serde_json::Value {
    let rendered = error.render();
    serde_json::json!({
        "success": false,
        "error": { "type": rendered.kind, "message": rendered.message },
    })
}

impl Receipt {
    /// Store the failure this key produced, because the work behind it already happened.
    ///
    /// A retry with the same key replays this error verbatim and cannot write again. See [`Wrote`]
    /// for how a handler chooses between this and [`Self::release`].
    pub async fn settle_failure(&self, state: &AppState, auth: &Auth, error: &ApiError) {
        self.settle(state, auth, error.status(), &error_body(error))
            .await;
    }

    /// Store the response this key produced, so a retry replays it.
    ///
    /// A failure to store is logged and swallowed: the work has happened and the customer is owed
    /// its answer.
    pub async fn settle(
        &self,
        state: &AppState,
        auth: &Auth,
        status: u16,
        body: &serde_json::Value,
    ) {
        if let Err(error) = state
            .store
            .complete_key(
                auth.team,
                &self.key,
                i32::from(status),
                body,
                state.clock.now(),
            )
            .await
        {
            tracing::error!(
                error = %error,
                endpoint = self.endpoint,
                "could not store an idempotent response"
            );
        }
    }

    /// Hand the key back after a failure that stored nothing.
    ///
    /// Only correct when the request had no effect. A handler that reserved usage and then failed
    /// must [`Self::settle`] instead, or the client's retry does the spend twice.
    pub async fn release(&self, state: &AppState, auth: &Auth) {
        if let Err(error) = state.store.release_key(auth.team, &self.key).await {
            tracing::warn!(error = %error, "could not release an idempotency key");
        }
    }
}

/// The success envelope a stored response has to carry.
///
/// A receipt stores the whole body, not the `data` member, because a replay is served verbatim.
#[must_use]
pub fn enveloped(data: &serde_json::Value) -> serde_json::Value {
    serde_json::json!({ "success": true, "data": data })
}

/// Rebuild a stored response from the JSON that was sent.
fn render_stored(status_code: i32, body: &serde_json::Value) -> Response {
    use axum::response::IntoResponse as _;

    let status = u16::try_from(status_code)
        .ok()
        .and_then(|code| axum::http::StatusCode::from_u16(code).ok())
        .unwrap_or(axum::http::StatusCode::OK);
    let mut response = (status, axum::Json(body.clone())).into_response();
    // A replay says so, so the client can tell a replay from a fresh run.
    response.headers_mut().insert(
        "idempotent-replay",
        axum::http::HeaderValue::from_static("true"),
    );
    response
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use axum::http::HeaderValue;
    use looptake_core::{Clock as _, FixedClock, TeamId};

    use super::*;
    use crate::store::{KeyState, MemoryStore, UsageStore as _};

    /// A store, a tenant and the instant it is at.
    ///
    /// Tests the `MemoryStore` double directly: it must answer like the `crates/db` statements
    /// whether or not a handler asks today.
    fn store() -> (Arc<MemoryStore>, TeamId, chrono::DateTime<chrono::Utc>) {
        let clock = Arc::new(
            FixedClock::parse("2026-08-14T09:00:00Z")
                .unwrap_or_else(|_| panic!("the fixed instant must parse")),
        );
        let now = clock.now();
        let store = Arc::new(MemoryStore::new(Arc::clone(&clock) as _));
        (store, TeamId::nil(), now)
    }

    /// Claim `key` for a body, and assert it was free.
    async fn claim_fresh(
        store: &MemoryStore,
        team: TeamId,
        key: &str,
        now: chrono::DateTime<chrono::Utc>,
    ) {
        let state = store
            .begin_key(
                team,
                uuid::Uuid::nil(),
                key,
                "POST /posts",
                &serde_json::json!({"caption": "one"}),
                now,
                now + chrono::TimeDelta::days(1),
            )
            .await
            .expect("the claim must answer");
        assert!(matches!(state, KeyState::Fresh), "{state:?}");
    }

    /// Claim `key` as of `at`, with a one-day window, and assert it was free.
    async fn claim_fresh_at(
        store: &MemoryStore,
        team: TeamId,
        key: &str,
        at: chrono::DateTime<chrono::Utc>,
    ) {
        let state = store
            .begin_key(
                team,
                uuid::Uuid::nil(),
                key,
                "POST /posts",
                &serde_json::json!({"caption": "one"}),
                at,
                at + chrono::TimeDelta::days(1),
            )
            .await
            .expect("the claim must answer");
        assert!(matches!(state, KeyState::Fresh), "{key}: {state:?}");
    }

    fn held(store: &MemoryStore) -> Vec<String> {
        store
            .idempotency_keys()
            .into_iter()
            .map(|(_, key)| key)
            .collect()
    }

    #[tokio::test]
    async fn a_claim_collects_the_windows_that_have_closed_and_reaches_into_none() {
        // Without a sweep the table only grows, and each row holds a full response body. But a key
        // collected inside its window turns a retry into a second charge.
        // Every window is a day; the times make exactly one claim sweep, with one row in window.
        let (store, team, now) = store();
        claim_fresh_at(&store, team, "yesterday-a", now).await;
        claim_fresh_at(&store, team, "yesterday-b", now).await;
        // This claim sweeps nothing; its window is still open when the sweeping claim runs.
        claim_fresh_at(
            &store,
            team,
            "still-open",
            now + chrono::TimeDelta::hours(23),
        )
        .await;
        assert_eq!(held(&store).len(), 3, "nothing has closed yet");

        claim_fresh_at(&store, team, "today", now + chrono::TimeDelta::hours(25)).await;

        let left = held(&store);
        assert!(
            !left.contains(&"yesterday-a".to_owned()) && !left.contains(&"yesterday-b".to_owned()),
            "a closed window survived the sweep: {left:?}"
        );
        assert!(
            left.contains(&"still-open".to_owned()),
            "the sweep reached inside an open window, so that customer's retry is now a second \
             charge rather than a replay: {left:?}"
        );
        assert!(left.contains(&"today".to_owned()), "{left:?}");
    }

    #[tokio::test]
    async fn one_teams_sweep_leaves_another_teams_keys_alone() {
        // `idempotency_keys` has forced row-level security, so a sweep sees only one tenant's
        // rows. The double has no policy engine, so the filter is asserted here.
        let (store, team, now) = store();
        let other = TeamId::from_uuid(uuid::Uuid::from_u128(0x7777));
        claim_fresh_at(&store, other, "theirs-expired", now).await;
        claim_fresh_at(&store, team, "ours-expired", now).await;

        claim_fresh_at(&store, team, "ours-new", now + chrono::TimeDelta::days(2)).await;

        let left = held(&store);
        assert!(
            left.contains(&"theirs-expired".to_owned()),
            "one tenant's sweep deleted another tenant's row: {left:?}"
        );
        assert!(!left.contains(&"ours-expired".to_owned()), "{left:?}");
    }

    #[tokio::test]
    async fn the_sweep_is_bounded_and_the_rest_go_on_the_next_claim() {
        // The bound lets the sweep run inside a request: one claim pays for at most
        // `MAX_SWEEP_BATCH` deletes.
        let (store, team, now) = store();
        let batch =
            usize::try_from(looptake_db::idempotency::MAX_SWEEP_BATCH).expect("a batch size");
        for index in 0..(batch + 5) {
            claim_fresh_at(&store, team, &format!("old-{index:04}"), now).await;
        }

        let later = now + chrono::TimeDelta::days(2);
        claim_fresh_at(&store, team, "first-new", later).await;
        assert_eq!(
            held(&store).len(),
            5 + 1,
            "one claim collected more than its batch"
        );

        claim_fresh_at(&store, team, "second-new", later).await;
        assert_eq!(
            held(&store).len(),
            2,
            "the residue did not drain on the next claim, so a backlog would never clear"
        );
    }

    #[tokio::test]
    async fn a_replay_pays_for_no_housekeeping() {
        // The sweep runs only on a claim that found no row, the one event that grows the table.
        // A replay does not sweep.
        let (store, team, now) = store();
        claim_fresh_at(&store, team, "expired", now).await;
        // This claim sweeps nothing, and its window runs to `now + 44h`, past the replay below.
        let settled_at = now + chrono::TimeDelta::hours(20);
        claim_fresh_at(&store, team, "live", settled_at).await;
        store
            .complete_key(
                team,
                "live",
                201,
                &serde_json::json!({"id": "x"}),
                settled_at,
            )
            .await
            .expect("the settle must answer");

        // `expired` closed at `now + 24h`; `live` is open until `now + 44h`.
        let replayed_at = now + chrono::TimeDelta::hours(30);
        let replay = store
            .begin_key(
                team,
                uuid::Uuid::nil(),
                "live",
                "POST /posts",
                &serde_json::json!({"caption": "one"}),
                replayed_at,
                replayed_at + chrono::TimeDelta::days(1),
            )
            .await
            .expect("the claim must answer");
        assert!(matches!(replay, KeyState::Replay { .. }), "{replay:?}");
        assert!(
            held(&store).contains(&"expired".to_owned()),
            "a replay swept, so the trigger is no longer the row that grew the table"
        );
    }

    #[tokio::test]
    async fn a_stored_response_is_not_overwritten_by_a_second_settle() {
        // `COMPLETE_KEY` is guarded on `completed_at is null`: a replay must never return
        // something different from the original answer. The double must agree with Postgres.
        let (store, team, now) = store();
        claim_fresh(&store, team, "k-1", now).await;

        assert!(
            store
                .complete_key(team, "k-1", 201, &serde_json::json!({"id": "first"}), now)
                .await
                .expect("the settle must answer"),
            "the first settle stores the answer"
        );
        assert!(
            !store
                .complete_key(team, "k-1", 500, &serde_json::json!({"id": "second"}), now)
                .await
                .expect("the settle must answer"),
            "a second settle overwrote a stored response"
        );

        let replay = store
            .begin_key(
                team,
                uuid::Uuid::nil(),
                "k-1",
                "POST /posts",
                &serde_json::json!({"caption": "one"}),
                now,
                now + chrono::TimeDelta::days(1),
            )
            .await
            .expect("the claim must answer");
        let KeyState::Replay { status_code, body } = replay else {
            panic!("a completed key must replay, got {replay:?}");
        };
        assert_eq!(status_code, 201, "the customer was given 201");
        assert_eq!(body, serde_json::json!({"id": "first"}));
    }

    #[tokio::test]
    async fn releasing_a_settled_key_cannot_delete_its_stored_response() {
        // `RELEASE_KEY` is `delete ... where completed_at is null`. Unguarded, the double would
        // drop a completed request and the retry would run the work and the spend again.
        let (store, team, now) = store();
        claim_fresh(&store, team, "k-2", now).await;
        store
            .complete_key(team, "k-2", 202, &serde_json::json!({"id": "kept"}), now)
            .await
            .expect("the settle must answer");

        assert!(
            !store
                .release_key(team, "k-2")
                .await
                .expect("the release must answer"),
            "a release deleted a stored response"
        );

        let after = store
            .begin_key(
                team,
                uuid::Uuid::nil(),
                "k-2",
                "POST /posts",
                &serde_json::json!({"caption": "one"}),
                now,
                now + chrono::TimeDelta::days(1),
            )
            .await
            .expect("the claim must answer");
        assert!(
            matches!(
                after,
                KeyState::Replay {
                    status_code: 202,
                    ..
                }
            ),
            "the retry re-ran work that had already been paid for: {after:?}"
        );

        // A key that never completed is still handed back, or a request that 400s holds its key
        // for the whole replay window.
        claim_fresh(&store, team, "k-3", now).await;
        assert!(
            store
                .release_key(team, "k-3")
                .await
                .expect("the release must answer"),
            "an unfinished key must still be releasable"
        );
    }

    #[test]
    fn a_missing_header_is_not_an_error() {
        assert!(matches!(key_of(&HeaderMap::new()), Ok(None)));
    }

    #[test]
    fn an_empty_or_oversized_key_is_refused() {
        let mut headers = HeaderMap::new();
        headers.insert(HEADER, HeaderValue::from_static("   "));
        assert!(key_of(&headers).is_err());

        let mut headers = HeaderMap::new();
        let long = "a".repeat(MAX_KEY_LEN + 1);
        headers.insert(HEADER, HeaderValue::from_str(&long).expect("header"));
        assert!(key_of(&headers).is_err());
    }

    #[test]
    fn a_key_is_trimmed() {
        let mut headers = HeaderMap::new();
        headers.insert(HEADER, HeaderValue::from_static(" abc-123 "));
        assert_eq!(key_of(&headers).expect("read"), Some("abc-123".to_owned()));
    }

    #[test]
    fn a_stored_response_replays_with_its_own_status() {
        let response = render_stored(202, &serde_json::json!({"success": true}));
        assert_eq!(response.status(), 202);
        assert_eq!(response.headers()["idempotent-replay"], "true");

        // A stored status that is not a status cannot panic a replay.
        assert_eq!(render_stored(-1, &serde_json::Value::Null).status(), 200);
    }

    #[test]
    fn a_stored_failure_replays_as_the_same_failure() {
        // The body must be the one `IntoResponse` writes, so a retry says the same as the first
        // attempt.
        let error = ApiError::Conflict("That conflicts with the current state.");
        let body = error_body(&error);
        assert_eq!(body["success"], serde_json::json!(false));
        assert_eq!(body["error"]["type"], serde_json::json!("conflict"));
        assert_eq!(
            body["error"]["message"],
            serde_json::json!("That conflicts with the current state.")
        );
        assert_eq!(error.status(), 409);

        // It survives a replay's round trip.
        let replayed = render_stored(i32::from(error.status()), &body);
        assert_eq!(replayed.status(), 409);
    }

    /// Every handler that hands an idempotency key back, and why each one may.
    ///
    /// `Receipt::release` is only correct when the request had no effect. The set is reconciled
    /// exactly against the source, so a new releasing endpoint fails until its row is added.
    #[test]
    fn every_handler_that_releases_a_key_has_said_why_it_may() {
        const DECLARED: &[(&str, &str)] = &[
            (
                "v1/posts.rs",
                "guarded by `Wrote`: `create` and `import` both write and then enqueue, so the \
                 release arm is taken only when nothing was written",
            ),
            (
                "v1/videos.rs",
                "no write before the failure: the spend, the row and the job are one \
                 `start_creation` call, and only `notify_usage` follows it",
            ),
            (
                "v1/remix.rs",
                "no write before the failure: `videos::launch` ends in one `start_creation` call",
            ),
            (
                "v1/edit.rs",
                "no write before the failure: `videos::launch_with` ends in one `start_creation` \
                 call",
            ),
            (
                "v1/clips.rs",
                "no write before the failure: `videos::reserve_and_start` ends in one \
                 `start_creation` call",
            ),
            (
                "v1/bulk.rs",
                "no write before the failure: every row, spend and job is one `start_creations` \
                 transaction, and only `notify_usage` follows it",
            ),
            (
                "v1/studio.rs",
                "no write before the failure: the spend, the row and the render job are one \
                 `reserve` call, and only `notify_usage` follows it",
            ),
            (
                "v1/lab.rs",
                "no write before the failure: `start_lab_run` carries the run, every item, every \
                 spend and every job in one transaction, and only `notify_usage` follows it",
            ),
            (
                "v1/automations.rs",
                "no write before the failure: `advance_automation` carries the transition and the \
                 job together, and the resuming arm is the enqueue alone",
            ),
            (
                "v1/productions/mod.rs",
                "no write before the failure: `create_production` writes the production and its \
                 first look in one transaction, the last fallible step",
            ),
            (
                "v1/influencers.rs",
                "no write before the failure: `create_influencer` and `create_video` each carry \
                 the row, the consent record, the spend and the job in one reservation",
            ),
        ];

        let routes = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/routes");
        let mut found: Vec<String> = Vec::new();
        let mut stack = vec![routes.clone()];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).expect("routes must be readable") {
                let path = entry.expect("a directory entry").path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                if path.extension().is_none_or(|ext| ext != "rs") {
                    continue;
                }
                let source = std::fs::read_to_string(&path).expect("a route module");
                if source.contains("receipt.release(") {
                    let name = path
                        .strip_prefix(&routes)
                        .expect("under routes/")
                        .to_string_lossy()
                        .replace('\\', "/");
                    found.push(name);
                }
            }
        }
        found.sort();

        // The floor first, so a matcher that stops matching cannot pass with an empty set.
        assert!(
            found.len() >= 5,
            "found {} module(s) calling `receipt.release(`, which is too few to be the real set: \
             {found:?}",
            found.len()
        );

        let mut declared: Vec<&str> = DECLARED.iter().map(|(file, _)| *file).collect();
        declared.sort_unstable();
        let found_refs: Vec<&str> = found.iter().map(String::as_str).collect();
        assert_eq!(
            found_refs, declared,
            "a module hands an idempotency key back and this list does not say why it may. Read \
             the handler: if anything it writes happens BEFORE a later fallible step, the release \
             arm has to be guarded by `Wrote` the way `v1/posts.rs` guards its two. Then add the \
             row."
        );
    }
}
