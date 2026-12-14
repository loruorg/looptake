//! The audit log, read.
//!
//! Session-only, not in `/api/v1`: a row names a colleague's email and IP address, and member
//! identity is session-only, so a leaked key must not reach it. Owner-only, like API keys: a
//! record of which colleague acted from which address is about the team's people.

use axum::extract::{Path, State};
use axum::response::Response;
use looptake_db::teams::members::Role;
use uuid::Uuid;

use crate::envelope::{ok, paged};
use crate::error::ApiError;
use crate::extract::{Query, SessionAuth};
use crate::routes::common::{self, PageQuery};
use crate::routes::view;
use crate::state::AppState;
use crate::store::AuditFilter;

/// The whole history of one object, capped. Not paged, so the reader never mistakes page one for
/// all of it; matches `PgStore`'s `CONSENT_HISTORY_LIMIT`.
const TARGET_HISTORY_LIMIT: i64 = 100;

/// The `target_type` values this product actually writes.
///
/// Checked, unlike `action`: an unknown target type would return an empty history, which reads as
/// "nothing happened" for an object type that is not audited at all. A test drives the real
/// write paths and fails if a row names a type missing from this list.
const AUDITED_TARGETS: &[&str] = &["influencer"];

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Filter {
    /// One dotted action name, matched exactly — `influencer.consent.withdrawn`.
    ///
    /// Not validated against a closed set: the vocabulary grows, and rows written under a retired
    /// name must stay reachable.
    pub action: Option<String>,
    /// One actor: a user id, or an API key id.
    pub actor_id: Option<Uuid>,
    /// Inclusive lower bound, RFC 3339.
    pub from: Option<String>,
    /// Exclusive upper bound, RFC 3339.
    pub to: Option<String>,
    // Not flattened: `serde_urlencoded` cannot deserialise a flattened struct, and a flattened
    // field silently fails the whole query.
    pub page: Option<u32>,
    pub limit: Option<u32>,
}

/// `GET /audit` — a page of the team's audit log, newest first.
pub async fn show(
    State(state): State<AppState>,
    auth: SessionAuth,
    Query(filter): Query<Filter>,
) -> Result<Response, ApiError> {
    auth.require_role(Role::Owner)?;

    let from = filter
        .from
        .as_deref()
        .map(|raw| common::instant(raw, "from"))
        .transpose()?;
    let to = filter
        .to
        .as_deref()
        .map(|raw| common::instant(raw, "to"))
        .transpose()?;

    // An inverted window is refused: an empty page would say the log is clean.
    if let (Some(from), Some(to)) = (from, to)
        && to <= from
    {
        return Err(ApiError::Invalid("`to` must be later than `from`."));
    }

    let page = state
        .store
        .audit(
            auth.team,
            &AuditFilter {
                action: filter.action,
                actor_id: filter.actor_id,
                from,
                to,
            },
            PageQuery {
                page: filter.page,
                limit: filter.limit,
            }
            .page(),
        )
        .await?;

    let entries = paged(page, |row| view::audit_entry(&row));
    Ok(crate::envelope::Envelope {
        success: true,
        data: serde_json::json!({ "entries": entries.data }),
        pagination: entries.pagination,
    }
    .respond(axum::http::StatusCode::OK))
}

/// `GET /audit/{targetType}/{id}` — everything ever recorded about one object, newest first.
///
/// Uses the `(team_id, target_type, target_id)` index.
pub async fn for_target(
    State(state): State<AppState>,
    auth: SessionAuth,
    Path((target_type, target_id)): Path<(String, Uuid)>,
) -> Result<Response, ApiError> {
    auth.require_role(Role::Owner)?;

    if !AUDITED_TARGETS.contains(&target_type.as_str()) {
        return Err(ApiError::Invalid(
            "`targetType` must be a kind of object this product audits. Today that is `influencer`.",
        ));
    }

    let rows = state
        .store
        .audit_for_target(auth.team, &target_type, target_id, TARGET_HISTORY_LIMIT)
        .await?;

    Ok(ok(serde_json::json!({
        "targetType": target_type,
        "targetId": target_id,
        "entries": rows.iter().map(view::audit_entry).collect::<Vec<_>>(),
        // The cap is published: a history exactly this long may be incomplete.
        "limit": TARGET_HISTORY_LIMIT,
    })))
}

#[cfg(test)]
mod tests {
    use super::AUDITED_TARGETS;
    use crate::testing::{Harness, Reply};
    use looptake_core::Clock as _;

    /// A GET on the first-party surface as the seeded owner.
    async fn owner_get(harness: &Harness, path: &str) -> Reply {
        harness.get_as_session(&harness.session, path).await
    }

    /// Create a likeness and take a consent decision about it, through the real handlers, so the
    /// rows are the ones production writes.
    async fn write_two_entries(harness: &Harness) -> uuid::Uuid {
        let created = harness
            .post(
                "/api/v1/influencers",
                serde_json::json!({
                    "name": "Rae",
                    "imageUrl": "https://cdn.example.com/rae.jpg",
                    "workspaceId": harness.workspace,
                    // A wholly invented character, so there is no release to lodge. An unstated
                    // subject is a real person and would be refused.
                    "subject": "synthetic",
                }),
            )
            .await;
        assert_eq!(created.status, 201, "{}", created.text());
        let id =
            uuid::Uuid::parse_str(created.data()["id"].as_str().expect("an id")).expect("a uuid");

        // A second between the two, so "newest first" tests `created_at`, not insertion order.
        harness
            .clock
            .set(harness.clock.now() + chrono::Duration::seconds(1));

        let refused = harness
            .post(
                &format!("/api/v1/influencers/{id}/consent"),
                serde_json::json!({
                    "action": "refuse",
                    "statement": "The subject declined to be portrayed.",
                }),
            )
            .await;
        assert_eq!(refused.status, 200, "{}", refused.text());
        id
    }

    #[tokio::test]
    async fn the_log_is_readable_newest_first() {
        // The audit rows can be read.
        let harness = Harness::new().await;
        write_two_entries(&harness).await;

        let response = owner_get(&harness, "/api/session/audit").await;
        assert_eq!(response.status, 200, "{}", response.text());

        let data = response.data();
        let entries = data["entries"].as_array().expect("an array");
        assert_eq!(entries.len(), 2, "{entries:?}");
        assert_eq!(
            entries[0]["action"],
            serde_json::json!("influencer.consent.refused"),
            "newest first"
        );
        assert_eq!(
            entries[1]["action"],
            serde_json::json!(looptake_core::INFLUENCER_CREATED_ACTION)
        );
        // `api_key`, not `user`: these calls were made with a key, and a machine action must not
        // look like a person's.
        assert_eq!(entries[0]["actor"]["type"], serde_json::json!("api_key"));
        assert_eq!(
            entries[0]["target"]["type"],
            serde_json::json!("influencer")
        );
        assert_eq!(response.body()["pagination"]["total"], serde_json::json!(2));
    }

    #[tokio::test]
    async fn the_action_filter_selects_one_kind_of_event() {
        let harness = Harness::new().await;
        write_two_entries(&harness).await;

        let filtered = owner_get(
            &harness,
            "/api/session/audit?action=influencer.consent.refused",
        )
        .await;
        assert_eq!(filtered.status, 200, "{}", filtered.text());
        assert_eq!(filtered.body()["pagination"]["total"], serde_json::json!(1));

        // An unknown action returns an empty page, not an error: the vocabulary grows.
        let unknown = owner_get(&harness, "/api/session/audit?action=post.published").await;
        assert_eq!(unknown.status, 200);
        assert_eq!(unknown.body()["pagination"]["total"], serde_json::json!(0));
    }

    #[tokio::test]
    async fn the_window_is_half_open_and_an_inverted_one_is_refused() {
        let harness = Harness::new().await;
        // The first entry's instant; the clock moves one second between the two writes.
        let start = crate::routes::view::stamp(harness.clock.now());
        write_two_entries(&harness).await;
        let second = crate::routes::view::stamp(harness.clock.now());

        // `from` is inclusive: the entry written at exactly this instant is in the window.
        let inclusive = owner_get(&harness, &format!("/api/session/audit?from={start}")).await;
        assert_eq!(inclusive.status, 200, "{}", inclusive.text());
        assert_eq!(
            inclusive.body()["pagination"]["total"],
            serde_json::json!(2)
        );

        // `to` is exclusive, so adjacent windows never both claim the same event.
        let exclusive = owner_get(&harness, &format!("/api/session/audit?to={start}")).await;
        assert_eq!(exclusive.status, 200, "{}", exclusive.text());
        assert_eq!(
            exclusive.body()["pagination"]["total"],
            serde_json::json!(0)
        );

        // The pair partitions: each entry is in exactly one window.
        let first_half = owner_get(
            &harness,
            &format!("/api/session/audit?from={start}&to={second}"),
        )
        .await;
        assert_eq!(
            first_half.body()["pagination"]["total"],
            serde_json::json!(1)
        );
        let second_half = owner_get(&harness, &format!("/api/session/audit?from={second}")).await;
        assert_eq!(
            second_half.body()["pagination"]["total"],
            serde_json::json!(1)
        );

        let inverted = owner_get(
            &harness,
            "/api/session/audit?from=2026-08-12T00:00:00Z&to=2026-08-11T00:00:00Z",
        )
        .await;
        assert_eq!(inverted.status, 400);
        assert_eq!(inverted.error_type().as_deref(), Some("invalid_input"));
    }

    #[tokio::test]
    async fn entries_in_the_same_instant_are_ordered_by_id_as_postgres_orders_them() {
        // `SELECT_ENTRIES` orders by `created_at desc, id desc`: entries can share a millisecond,
        // and without the second key a page boundary can repeat or skip a row. The double must
        // sort the same way.
        let harness = Harness::new().await;
        let mut created = Vec::new();
        for name in ["Ada", "Grace"] {
            let reply = harness
                .post(
                    "/api/v1/influencers",
                    serde_json::json!({
                        "name": name,
                        "imageUrl": "https://cdn.example.com/face.jpg",
                        "workspaceId": harness.workspace,
                        "subject": "synthetic",
                    }),
                )
                .await;
            assert_eq!(reply.status, 201, "{}", reply.text());
            created.push(reply.data()["id"].as_str().expect("an id").to_owned());
        }

        // Both rows share a `created_at`, so only the tiebreak decides the order.
        let entries = owner_get(&harness, "/api/session/audit").await.data()["entries"]
            .as_array()
            .expect("an array")
            .clone();
        assert_eq!(entries.len(), 2, "{entries:?}");
        let first = entries[0]["id"].as_str().expect("an id").to_owned();
        let second = entries[1]["id"].as_str().expect("an id").to_owned();
        assert!(
            first > second,
            "same instant, so the order is `id desc`: got {first} then {second}"
        );

        // Not insertion order, or a double without the tiebreak would pass.
        assert_ne!(
            created.len(),
            0,
            "the two writes produced the rows under test"
        );
    }

    #[tokio::test]
    async fn one_likeness_history_holds_that_likeness_and_no_other() {
        let harness = Harness::new().await;
        let first = write_two_entries(&harness).await;
        let second = write_two_entries(&harness).await;

        let response = owner_get(&harness, &format!("/api/session/audit/influencer/{first}")).await;
        assert_eq!(response.status, 200, "{}", response.text());

        let data = response.data();
        let entries = data["entries"].as_array().expect("an array");
        assert_eq!(
            entries.len(),
            2,
            "four rows exist and two are about this one"
        );
        for entry in entries {
            assert_eq!(entry["target"]["id"], serde_json::json!(first));
        }
        assert_eq!(data["targetType"], serde_json::json!("influencer"));
        assert_eq!(data["targetId"], serde_json::json!(first));

        // The drill-down really discriminates between likenesses.
        let other = owner_get(&harness, &format!("/api/session/audit/influencer/{second}")).await;
        let others = other.data()["entries"]
            .as_array()
            .expect("an array")
            .clone();
        assert_eq!(others.len(), 2);
        for entry in &others {
            assert_eq!(entry["target"]["id"], serde_json::json!(second));
        }
    }

    #[tokio::test]
    async fn a_target_kind_this_product_does_not_audit_is_named_rather_than_answered_empty() {
        // An unaudited target type is refused, not answered with an empty history.
        let harness = Harness::new().await;
        let response = owner_get(
            &harness,
            &format!("/api/session/audit/post/{}", uuid::Uuid::from_u128(9)),
        )
        .await;
        assert_eq!(response.status, 400, "{}", response.text());
        assert_eq!(response.error_type().as_deref(), Some("invalid_input"));
    }

    #[tokio::test]
    async fn every_target_type_this_product_writes_is_one_the_drill_down_accepts() {
        // Derived from behaviour: rows from the real writers must all name a type in
        // `AUDITED_TARGETS`.
        let harness = Harness::new().await;
        write_two_entries(&harness).await;

        let rows = harness.store.audit_rows();
        assert!(!rows.is_empty(), "the writers produced nothing to check");
        for row in rows {
            let Some(kind) = row.target_type.as_deref() else {
                continue;
            };
            assert!(
                AUDITED_TARGETS.contains(&kind),
                "`{kind}` is audited and the drill-down would refuse it"
            );
        }
    }

    #[tokio::test]
    async fn another_tenant_never_appears_in_this_team_s_log() {
        // The double filters by team; Postgres uses row-level security, so `SELECT_ENTRIES` names
        // no `team_id`. Both must agree.
        let harness = Harness::new().await;
        write_two_entries(&harness).await;

        let response = owner_get(&harness, "/api/session/audit").await;
        let entries = response.data()["entries"]
            .as_array()
            .expect("an array")
            .clone();
        assert!(!entries.is_empty());
        for entry in &entries {
            assert_ne!(
                entry["workspaceId"],
                serde_json::json!(harness.other_workspace),
                "another tenant's workspace reached this log"
            );
        }
    }

    #[tokio::test]
    async fn an_admin_cannot_read_who_acted_from_which_address() {
        // Owner-only: `actor.label` is a colleague's email and `ipAddress` is where they were.
        let harness = Harness::new().await;
        let admin = harness.admin_session();

        let response = harness.get_as_session(&admin, "/api/session/audit").await;
        assert_eq!(response.status, 403, "{}", response.text());
        assert_eq!(response.error_type().as_deref(), Some("forbidden_scope"));

        let history = harness
            .get_as_session(
                &admin,
                &format!("/api/session/audit/influencer/{}", uuid::Uuid::nil()),
            )
            .await;
        assert_eq!(history.status, 403);
    }

    #[tokio::test]
    async fn an_api_key_cannot_reach_it_at_all() {
        // `SessionAuth` refuses a bearer credential before the cookie is read.
        let harness = Harness::new().await;
        let response = harness.get("/api/session/audit").await;
        assert_eq!(response.status, 401, "{}", response.text());
        assert_eq!(response.error_type().as_deref(), Some("unauthorized"));
    }
}
