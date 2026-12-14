//! Disconnect a `ViceVox` account. Connecting is in [`super::vicevox`].

use axum::extract::State;
use axum::response::Response;
use looptake_core::AccountId;
use looptake_db::teams::members::Role;

use crate::envelope::ok;
use crate::error::ApiError;
use crate::extract::{Id, SessionAuth};
use crate::state::AppState;

/// `DELETE /accounts/{id}` — disconnect.
///
/// Looptake stops posting to the account and makes no remote call: the account holds no key, and
/// the team's `ViceVox` connection stays for its other accounts. The row is marked revoked, not
/// deleted, because posts still name it.
pub async fn disconnect(
    State(state): State<AppState>,
    auth: SessionAuth,
    Id(id): Id<AccountId>,
) -> Result<Response, ApiError> {
    auth.require_role(Role::Admin)?;
    // Inside the tenant scope: another team's account is a not-found here.
    state.store.revoke_account(auth.team, id).await?;
    Ok(ok(serde_json::json!({ "id": id, "disconnected": true })))
}

#[cfg(test)]
mod tests {
    use crate::store::CatalogStore as _;
    use crate::testing::Harness;
    use looptake_core::Clock as _;

    /// Every row `/api/v1/accounts` lists, in the shape it publishes them.
    async fn rows(harness: &Harness) -> Vec<serde_json::Value> {
        harness
            .get("/api/v1/accounts")
            .await
            .data()
            .as_array()
            .cloned()
            .unwrap_or_default()
    }

    async fn disconnect(harness: &Harness, id: looptake_core::AccountId) -> u16 {
        harness
            .delete_as_session(&harness.session, &format!("/api/session/accounts/{id}"))
            .await
            .status
    }

    /// An account the store accepts for `remote`, as `vicevox::connect` would write it.
    fn new_account(harness: &Harness, remote: &str) -> looptake_db::accounts::NewAccount {
        looptake_db::accounts::NewAccount {
            id: looptake_core::AccountId::generate(&looptake_core::OsEntropy),
            workspace_id: harness.workspace,
            vicevox_platform: "tiktok".to_owned(),
            remote_account_id: remote.to_owned(),
            handle: "@northwind".to_owned(),
            display_name: None,
            avatar_url: None,
            owner_type: looptake_db::OwnerType::Brand,
            influencer_id: None,
            connected_at: harness.clock.now(),
        }
    }

    /// The connected-account cap every team works under.
    fn cap() -> usize {
        looptake_core::LIMITS
            .accounts
            .limit()
            .map_or(usize::MAX, |cap| cap as usize)
    }

    /// Bring the seeded team to exactly `held` live connections. It starts with two.
    fn hold(harness: &Harness, held: usize) {
        for index in 2..held {
            harness.connect_extra_account("instagram", &format!("extra-{index}"));
        }
    }

    #[tokio::test]
    async fn disconnecting_marks_it_revoked_rather_than_deleting_it() {
        let harness = Harness::new().await;
        assert_eq!(disconnect(&harness, harness.tiktok_account).await, 200);

        let rows = rows(&harness).await;
        let row = rows
            .iter()
            .find(|row| row["id"] == serde_json::json!(harness.tiktok_account))
            .expect("the row survives so old posts still name it");
        assert_eq!(row["status"], serde_json::json!("revoked"));
        assert_eq!(row["platform"], serde_json::json!("vicevox"));
    }

    #[tokio::test]
    async fn disconnecting_an_account_keeps_the_teams_connection() {
        let harness = Harness::new().await;
        assert_eq!(disconnect(&harness, harness.tiktok_account).await, 200);
        let status = harness
            .get_as_session(&harness.session, "/api/session/vicevox")
            .await;
        assert_eq!(status.data()["connection"]["status"], "connected");
    }

    #[tokio::test]
    async fn disconnecting_twice_is_the_same_answer_twice() {
        let harness = Harness::new().await;
        assert_eq!(disconnect(&harness, harness.tiktok_account).await, 200);
        assert_eq!(
            disconnect(&harness, harness.tiktok_account).await,
            200,
            "a second disconnect must not be an error"
        );
    }

    #[tokio::test]
    async fn another_teams_account_cannot_be_disconnected() {
        let harness = Harness::new().await;
        assert_eq!(disconnect(&harness, harness.other_account).await, 404);
    }

    #[tokio::test]
    async fn a_member_cannot_disconnect_an_account() {
        let harness = Harness::new().await;
        let member = harness.member_session();
        let response = harness
            .delete_as_session(
                &member,
                &format!("/api/session/accounts/{}", harness.tiktok_account),
            )
            .await;
        assert_eq!(response.status, 403);
    }

    // ── the connected-account cap ────────────────────────────────────────────
    //
    // Every team may connect up to `LIMITS.accounts`. `connect_account` enforces it inside the
    // write; see `looptake_db::accounts::connect`.

    #[tokio::test]
    async fn the_cap_refuses_a_new_connection_and_a_disconnect_frees_a_slot() {
        let harness = Harness::new().await;
        hold(&harness, cap());

        let refused = harness
            .store
            .connect_account(
                harness.team,
                new_account(&harness, "one-too-many"),
                looptake_core::LIMITS.accounts,
            )
            .await;
        assert!(
            matches!(
                refused,
                Err(looptake_db::DbError::QuotaExhausted { metric: "accounts" })
            ),
            "{refused:?}"
        );

        assert_eq!(disconnect(&harness, harness.tiktok_account).await, 200);
        harness
            .store
            .connect_account(
                harness.team,
                new_account(&harness, "one-too-many"),
                looptake_core::LIMITS.accounts,
            )
            .await
            .expect("a revoked account frees its slot");
    }

    #[tokio::test]
    async fn a_team_above_the_cap_keeps_every_account_it_holds() {
        // A team over the cap (an older, larger limit) keeps every account: revoking them would
        // silently stop publishing.
        let harness = Harness::new().await;
        hold(&harness, cap() + 2);

        let rows = rows(&harness).await;
        assert_eq!(rows.len(), cap() + 2, "nothing is taken away");
        assert!(
            rows.iter()
                .all(|row| row["status"] == serde_json::json!("connected")),
            "and it leaves every one of them publishable"
        );
    }

    // ── where the two stores could disagree ──────────────────────────────────
    //
    // `social_accounts_one_connected` is a partial unique index, so `UPSERT_ACCOUNT` conflicts
    // only with a live row.

    #[tokio::test]
    async fn reconnecting_an_account_brings_back_the_row_its_posts_name() {
        // `post_targets` and automations name the account row, so a reconnect sets that row back
        // to `connected` rather than inserting a second one.
        let harness = Harness::new().await;
        assert!(harness.store.set_account_status(
            harness.tiktok_account,
            looptake_core::AccountStatus::Connected,
            looptake_core::AccountStatus::Expired,
            Some("ViceVox refused the key"),
        ));
        for from in ["expired", "revoked"] {
            if from == "revoked" {
                assert_eq!(disconnect(&harness, harness.tiktok_account).await, 200);
            }
            let row = harness
                .store
                .connect_account(
                    harness.team,
                    looptake_db::accounts::NewAccount {
                        remote_account_id: "remote-tiktok".to_owned(),
                        ..new_account(&harness, "")
                    },
                    looptake_core::LIMITS.accounts,
                )
                .await
                .expect("a reconnect");
            assert_eq!(row.id, harness.tiktok_account, "the {from} row comes back");
            assert_eq!(row.status, looptake_core::AccountStatus::Connected);
            assert_eq!(row.last_error, None);
        }
        assert_eq!(rows(&harness).await.len(), 2, "no second row");
    }

    #[tokio::test]
    async fn a_revive_takes_a_slot_under_the_cap() {
        let harness = Harness::new().await;
        assert_eq!(disconnect(&harness, harness.tiktok_account).await, 200);
        hold(&harness, cap() + 1);
        let refused = harness
            .store
            .connect_account(
                harness.team,
                looptake_db::accounts::NewAccount {
                    remote_account_id: "remote-tiktok".to_owned(),
                    ..new_account(&harness, "")
                },
                looptake_core::LIMITS.accounts,
            )
            .await;
        assert!(
            matches!(
                refused,
                Err(looptake_db::DbError::QuotaExhausted { metric: "accounts" })
            ),
            "{refused:?}"
        );
    }

    #[tokio::test]
    async fn a_reconnect_of_a_live_account_takes_every_column_the_upsert_overwrites() {
        // `do update` also sets `owner_type`, `influencer_id` and `connected_at`; the double must
        // do the same.
        let harness = Harness::new().await;
        let later = harness.clock.now() + chrono::Duration::days(3);

        let refreshed = harness
            .store
            .connect_account(
                harness.team,
                looptake_db::accounts::NewAccount {
                    // Ignored on a refresh: the live row keeps its own id. Nil so misuse is
                    // obvious.
                    id: looptake_core::AccountId::nil(),
                    remote_account_id: "remote-tiktok".to_owned(),
                    handle: "@renamed".to_owned(),
                    owner_type: looptake_db::OwnerType::Influencer,
                    influencer_id: Some(harness.influencer),
                    connected_at: later,
                    ..new_account(&harness, "")
                },
                looptake_core::LIMITS.accounts,
            )
            .await
            .expect("a refresh of a live row is never refused");

        assert_eq!(
            refreshed.id, harness.tiktok_account,
            "a refresh updates the live row rather than inserting a second one"
        );
        assert_eq!(refreshed.owner_type, looptake_db::OwnerType::Influencer);
        assert_eq!(refreshed.influencer_id, Some(harness.influencer));
        assert_eq!(refreshed.connected_at, later);
        assert_eq!(refreshed.handle, "@renamed");
        assert_eq!(refreshed.status, looptake_core::AccountStatus::Connected);
    }
}
