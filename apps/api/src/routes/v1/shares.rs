//! `/lab/items/{id}/share` and `/assets/{id}/share`: a public link to one take or one asset.
//!
//! A link opens a page at `/s/<token>` and a player at `/embed/<token>` on the site, which read
//! `GET /api/session/share/{token}` ([`crate::routes::session::share`]). An item has no link until
//! someone shares it. Sharing again keeps the link and changes its title or prompt setting;
//! revoking deletes it, so the page and the player answer 404 at once and the token never comes
//! back. A take is shared with the Lab's scopes and an asset with the library's, so a reviewer,
//! who holds no write scope, can read a link but not make or revoke one.

use axum::extract::State;
use axum::response::Response;
use looptake_core::AssetId;
use looptake_db::AssetKind;
use looptake_db::lab::ItemStatus;
use looptake_db::shares::{ShareEdit, ShareLink, ShareTarget};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::envelope::ok;
use crate::error::ApiError;
use crate::extract::{Auth, Body, Id, Scoped};
use crate::routes::view;
use crate::state::AppState;

/// Random bytes in a token: 128 bits, 22 base64url characters. `0113` checks the shape.
pub const TOKEN_BYTES: usize = 16;

#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShareBody {
    pub title: Option<String>,
    pub show_prompt: Option<bool>,
}

/// A link as its owner sees it.
fn link_view(state: &AppState, row: &ShareLink) -> Value {
    let origin = state.config.public_url.trim_end_matches('/');
    json!({
        "id": row.id,
        "url": format!("{origin}/s/{}", row.token),
        "embedUrl": format!("{origin}/embed/{}", row.token),
        "title": row.title,
        "showPrompt": row.show_prompt,
        "createdAt": view::stamp(row.created_at),
    })
}

/// The catalog's name for a model, or its id when the catalog no longer lists it.
pub(crate) fn model_name(id: &str) -> String {
    looptake_core::Catalog::get()
        .model(id)
        .map_or_else(|| id.to_owned(), |model| model.name.clone())
}

/// A succeeded take of this team that the caller may reach. Its model names a new link.
async fn take(state: &AppState, auth: &Auth, id: Uuid) -> Result<String, ApiError> {
    let (run, item) = state.store.lab_item(auth.team, id).await?;
    auth.may_reach(run.workspace_id)?;
    if item.status != ItemStatus::Succeeded {
        return Err(ApiError::Conflict(
            "Only a succeeded take can be shared. Wait for it to finish.",
        ));
    }
    Ok(model_name(&item.model))
}

/// An image, video or audio asset of this team that the caller may reach. Its name, or for a Lab
/// output its model's, names a new link.
async fn asset(state: &AppState, auth: &Auth, id: AssetId) -> Result<String, ApiError> {
    let row = state.store.asset(auth.team, id).await?;
    auth.may_reach(row.workspace_id)?;
    if row.kind == AssetKind::Font {
        return Err(ApiError::Conflict(
            "A font cannot be shared: only images, videos and audio can.",
        ));
    }
    // A Lab output's name is its prompt, which the page shows only when the owner says so.
    if let Some(item) = row.lab_item_id {
        let (_, item) = state.store.lab_item(auth.team, item).await?;
        return Ok(model_name(&item.model));
    }
    Ok(row
        .name
        .trim()
        .chars()
        .take(looptake_db::shares::MAX_TITLE)
        .collect())
}

fn title_of(body: &ShareBody) -> Result<Option<String>, ApiError> {
    let Some(raw) = body.title.as_deref() else {
        return Ok(None);
    };
    let title = raw.trim();
    if title.is_empty() || title.chars().count() > looptake_db::shares::MAX_TITLE {
        return Err(ApiError::Invalid("`title` must be 1 to 120 characters."));
    }
    Ok(Some(title.to_owned()))
}

async fn read(state: &AppState, auth: &Auth, target: ShareTarget) -> Result<Response, ApiError> {
    let row = state.store.share_link(auth.team, target).await?;
    Ok(ok(row.map(|row| link_view(state, &row))))
}

async fn put(
    state: &AppState,
    auth: &Auth,
    target: ShareTarget,
    default_title: String,
    body: &ShareBody,
) -> Result<Response, ApiError> {
    let edit = ShareEdit {
        id: looptake_core::uuid_v4(state.entropy.as_ref()),
        target,
        token: state.entropy.token(TOKEN_BYTES),
        title: title_of(body)?,
        default_title,
        show_prompt: body.show_prompt,
        created_by: auth.user,
    };
    let (row, _) = state.store.put_share_link(auth.team, edit).await?;
    Ok(ok(link_view(state, &row)))
}

async fn revoke(state: &AppState, auth: &Auth, target: ShareTarget) -> Result<Response, ApiError> {
    let revoked = state.store.delete_share_link(auth.team, target).await?;
    Ok(ok(json!({ "revoked": revoked })))
}

/// `GET /lab/items/{id}/share` — the take's link, or `null` when it is not shared.
pub async fn take_link(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::GenerationsRead>,
    Id(id): Id<Uuid>,
) -> Result<Response, ApiError> {
    let (run, _) = state.store.lab_item(auth.team, id).await?;
    auth.may_reach(run.workspace_id)?;
    read(&state, &auth, ShareTarget::Take(id)).await
}

/// `POST /lab/items/{id}/share` — share a succeeded take, or change its link.
pub async fn share_take(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::GenerationsWrite>,
    Id(id): Id<Uuid>,
    Body(body): Body<ShareBody>,
) -> Result<Response, ApiError> {
    let title = take(&state, &auth, id).await?;
    put(&state, &auth, ShareTarget::Take(id), title, &body).await
}

/// `DELETE /lab/items/{id}/share` — revoke the take's link.
pub async fn revoke_take(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::GenerationsWrite>,
    Id(id): Id<Uuid>,
) -> Result<Response, ApiError> {
    let (run, _) = state.store.lab_item(auth.team, id).await?;
    auth.may_reach(run.workspace_id)?;
    revoke(&state, &auth, ShareTarget::Take(id)).await
}

/// `GET /assets/{id}/share` — the asset's link, or `null` when it is not shared.
pub async fn asset_link(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::AssetsRead>,
    Id(id): Id<AssetId>,
) -> Result<Response, ApiError> {
    let row = state.store.asset(auth.team, id).await?;
    auth.may_reach(row.workspace_id)?;
    read(&state, &auth, ShareTarget::Asset(id)).await
}

/// `POST /assets/{id}/share` — share an image, video or audio asset, or change its link.
pub async fn share_asset(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::AssetsWrite>,
    Id(id): Id<AssetId>,
    Body(body): Body<ShareBody>,
) -> Result<Response, ApiError> {
    let title = asset(&state, &auth, id).await?;
    put(&state, &auth, ShareTarget::Asset(id), title, &body).await
}

/// `DELETE /assets/{id}/share` — revoke the asset's link.
pub async fn revoke_asset(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::AssetsWrite>,
    Id(id): Id<AssetId>,
) -> Result<Response, ApiError> {
    let row = state.store.asset(auth.team, id).await?;
    auth.may_reach(row.workspace_id)?;
    revoke(&state, &auth, ShareTarget::Asset(id)).await
}

#[cfg(test)]
mod tests {
    use looptake_core::{AssetId, LabKind, TeamId, UsageKind, WorkspaceId};
    use looptake_db::lab::{ITEM_REF_KIND, ItemStatus, NewLabItem, NewLabRun, PURPOSE_RUN};
    use serde_json::json;
    use uuid::Uuid;

    use crate::store::{LabItemReservation, LabReservation, LabStore as _};
    use crate::testing::{Harness, Reply};

    const SEEDANCE: &str = "bytedance/seedance-2.5";
    const PROMPT: &str = "a fox in the snow";

    /// One take on the store, as `POST /lab/runs` writes it.
    async fn take_in(harness: &Harness, team: TeamId, workspace: WorkspaceId) -> Uuid {
        let run_id = Uuid::new_v4();
        let id = Uuid::new_v4();
        let (_, terms) = crate::routes::common::terms(&harness.state, team)
            .await
            .expect("terms");
        harness
            .store
            .start_lab_run(
                team,
                LabReservation {
                    run: NewLabRun {
                        id: run_id,
                        workspace_id: workspace,
                        kind: LabKind::Video,
                        prompt: PROMPT.to_owned(),
                        draft: false,
                        purpose: PURPOSE_RUN,
                        source_item_id: None,
                        params: json!({}),
                    },
                    items: vec![LabItemReservation {
                        item: NewLabItem {
                            id,
                            run_id,
                            model: SEEDANCE.to_owned(),
                            tier: "480p".to_owned(),
                            seed: None,
                            quote_micros: 10,
                            reserved_micros: 10,
                            lane: looptake_core::Lane::Metered,
                            params: json!({}),
                        },
                        reservation: crate::store::Reservation {
                            entry_id: Uuid::new_v4(),
                            kind: UsageKind::Lab,
                            lane: looptake_core::Lane::Metered,
                            micros: 10,
                            terms,
                            ref_id: id,
                            ref_kind: ITEM_REF_KIND,
                        },
                        job: crate::jobs::lab_item(
                            looptake_core::JobId::from_uuid(Uuid::new_v4()),
                            workspace,
                            id,
                        ),
                    }],
                    queue_limit: 100,
                },
            )
            .await
            .expect("affordable");
        id
    }

    fn succeed(harness: &Harness, item: Uuid) {
        harness.store.settle_lab_item(item, ItemStatus::Succeeded);
        harness.store.with_lab_item(item, |row| {
            row.outputs = json!([{
                "url": "https://cdn.looptake.com/media/fox.mp4", "kind": "video",
                "width": 720, "height": 1280, "seconds": 5, "storageKey": "private"
            }]);
        });
    }

    fn asset_in(
        harness: &Harness,
        workspace: WorkspaceId,
        kind: looptake_db::AssetKind,
        lab_item: Option<Uuid>,
    ) -> AssetId {
        let id = AssetId::from_uuid(Uuid::new_v4());
        let now = harness.state.clock.now();
        harness.store.put_asset(looptake_db::assets::Asset {
            id,
            workspace_id: workspace,
            kind,
            category: None,
            name: if lab_item.is_some() {
                PROMPT
            } else {
                "Shop front.png"
            }
            .to_owned(),
            url: "https://cdn.looptake.com/media/shop.png".to_owned(),
            url_expires_at: None,
            storage_key: None,
            bytes: Some(64),
            width: Some(1080),
            height: Some(1920),
            duration_ms: None,
            checksum: None,
            turbo_enabled: false,
            source: if lab_item.is_some() {
                looptake_db::AssetSource::Lab
            } else {
                looptake_db::AssetSource::Upload
            },
            liked: false,
            lab_item_id: lab_item,
            created_at: now,
            updated_at: now,
        });
        id
    }

    /// The token at the end of a link.
    fn token_of(reply: &Reply) -> String {
        let url = reply.data()["url"].as_str().expect("a url").to_owned();
        url.rsplit('/').next().expect("a token").to_owned()
    }

    async fn public(harness: &Harness, token: &str) -> Reply {
        harness
            .request_from_ip("203.0.113.9", "GET", &format!("/api/session/share/{token}"))
            .await
    }

    #[tokio::test]
    async fn a_take_is_shared_read_with_no_account_and_revoked_at_once() {
        let harness = Harness::new().await;
        let item = take_in(&harness, harness.team, harness.workspace).await;
        succeed(&harness, item);
        let path = format!("/api/v1/lab/items/{item}/share");

        let before = harness.get(&path).await;
        assert_eq!(before.status, 200, "{:?}", before.body());
        assert_eq!(before.data(), json!(null), "off until someone shares it");

        let shared = harness.post(&path, json!({})).await;
        assert_eq!(shared.status, 200, "{:?}", shared.body());
        let token = token_of(&shared);
        assert_eq!(token.len(), 22);
        let origin = harness.state.config.public_url.trim_end_matches('/');
        assert_eq!(shared.data()["url"], json!(format!("{origin}/s/{token}")));
        assert_eq!(
            shared.data()["embedUrl"],
            json!(format!("{origin}/embed/{token}"))
        );
        assert_eq!(shared.data()["title"], "Seedance 2.5", "the model names it");
        assert_eq!(shared.data()["showPrompt"], false);
        assert_eq!(harness.get(&path).await.data(), shared.data());

        let page = public(&harness, &token).await;
        assert_eq!(page.status, 200, "{:?}", page.body());
        assert_eq!(page.header("cache-control").as_deref(), Some("no-store"));
        assert_eq!(
            page.data(),
            json!({
                "title": "Seedance 2.5",
                "media": [{
                    "url": "https://cdn.looptake.com/media/fox.mp4", "kind": "video",
                    "width": 720, "height": 1280, "seconds": 5
                }],
                "model": { "id": SEEDANCE, "name": "Seedance 2.5" },
                "prompt": null,
            }),
            "the media, the title and the model, and no ids"
        );

        // Sharing again keeps the link and changes what it shows.
        let changed = harness
            .post(&path, json!({ "title": "  Fox  ", "showPrompt": true }))
            .await;
        assert_eq!(changed.status, 200, "{:?}", changed.body());
        assert_eq!(token_of(&changed), token);
        assert_eq!(changed.data()["title"], "Fox");
        let page = public(&harness, &token).await.data();
        assert_eq!(page["title"], "Fox");
        assert_eq!(page["prompt"], PROMPT);
        let kept = harness.post(&path, json!({})).await.data();
        assert_eq!(
            (kept["title"].clone(), kept["showPrompt"].clone()),
            (json!("Fox"), json!(true))
        );

        let revoked = harness.delete(&path).await;
        assert_eq!(revoked.status, 200, "{:?}", revoked.body());
        assert_eq!(revoked.data(), json!({ "revoked": true }));
        let gone = public(&harness, &token).await;
        assert_eq!(gone.status, 404);
        assert_eq!(gone.error_type().as_deref(), Some("not_found"));
        assert_eq!(harness.get(&path).await.data(), json!(null));
        assert_eq!(
            harness.delete(&path).await.data(),
            json!({ "revoked": false })
        );

        // A new share is a new link; the old one stays dead.
        let again = harness.post(&path, json!({})).await;
        assert_ne!(token_of(&again), token);
        assert_eq!(public(&harness, &token).await.status, 404);
        assert_eq!(again.data()["showPrompt"], false);
    }

    #[tokio::test]
    async fn an_asset_is_shared_and_a_lab_output_hides_its_prompt() {
        let harness = Harness::new().await;
        let upload = asset_in(
            &harness,
            harness.workspace,
            looptake_db::AssetKind::Image,
            None,
        );
        let shared = harness
            .post(&format!("/api/v1/assets/{upload}/share"), json!({}))
            .await;
        assert_eq!(shared.status, 200, "{:?}", shared.body());
        assert_eq!(shared.data()["title"], "Shop front.png");
        let page = public(&harness, &token_of(&shared)).await.data();
        assert_eq!(
            page,
            json!({
                "title": "Shop front.png",
                "media": [{
                    "url": "https://cdn.looptake.com/media/shop.png", "kind": "image",
                    "width": 1080, "height": 1920
                }],
                "model": null,
                "prompt": null,
            })
        );

        // A Lab output's name is its prompt, so its link is named by its model until asked.
        let item = take_in(&harness, harness.team, harness.workspace).await;
        succeed(&harness, item);
        let output = asset_in(
            &harness,
            harness.workspace,
            looptake_db::AssetKind::Image,
            Some(item),
        );
        let path = format!("/api/v1/assets/{output}/share");
        let shared = harness.post(&path, json!({})).await;
        assert_eq!(shared.data()["title"], "Seedance 2.5");
        let token = token_of(&shared);
        let page = public(&harness, &token).await.data();
        assert_eq!(page["model"]["name"], "Seedance 2.5");
        assert_eq!(page["prompt"], json!(null));
        harness.post(&path, json!({ "showPrompt": true })).await;
        assert_eq!(public(&harness, &token).await.data()["prompt"], PROMPT);
    }

    #[tokio::test]
    async fn only_a_finished_take_and_a_playable_asset_are_shared() {
        let harness = Harness::new().await;
        let queued = take_in(&harness, harness.team, harness.workspace).await;
        let refused = harness
            .post(&format!("/api/v1/lab/items/{queued}/share"), json!({}))
            .await;
        assert_eq!(refused.status, 409, "{:?}", refused.body());
        let font = asset_in(
            &harness,
            harness.workspace,
            looptake_db::AssetKind::Font,
            None,
        );
        let refused = harness
            .post(&format!("/api/v1/assets/{font}/share"), json!({}))
            .await;
        assert_eq!(refused.status, 409, "{:?}", refused.body());

        let item = take_in(&harness, harness.team, harness.workspace).await;
        succeed(&harness, item);
        let path = format!("/api/v1/lab/items/{item}/share");
        for body in [
            json!({ "title": "   " }),
            json!({ "title": "x".repeat(121) }),
            json!({ "public": true }),
        ] {
            let bad = harness.post(&path, body.clone()).await;
            assert_eq!(bad.status, 400, "{body}: {:?}", bad.body());
        }
        assert_eq!(harness.get(&path).await.data(), json!(null));
    }

    #[tokio::test]
    async fn another_team_cannot_read_share_or_revoke_an_item() {
        let harness = Harness::new().await;
        let theirs = take_in(&harness, harness.other_team, harness.other_workspace).await;
        succeed(&harness, theirs);
        let their_asset = asset_in(
            &harness,
            harness.other_workspace,
            looptake_db::AssetKind::Video,
            None,
        );
        for path in [
            format!("/api/v1/lab/items/{theirs}/share"),
            format!("/api/v1/assets/{their_asset}/share"),
        ] {
            assert_eq!(harness.get(&path).await.status, 404, "{path}");
            assert_eq!(harness.post(&path, json!({})).await.status, 404, "{path}");
            assert_eq!(harness.delete(&path).await.status, 404, "{path}");
        }

        // A key pinned to another workspace of the same team cannot reach the item either.
        let item = take_in(&harness, harness.team, harness.workspace).await;
        succeed(&harness, item);
        let pinned = harness.mint_key_pinned_to(
            &[looptake_core::Scope::GenerationsWrite],
            harness.bare_workspace,
        );
        let path = format!("/api/v1/lab/items/{item}/share");
        assert_eq!(harness.post_as(&pinned, &path, json!({})).await.status, 404);
    }

    #[tokio::test]
    async fn a_reviewer_reads_a_link_but_cannot_make_or_revoke_one() {
        let harness = Harness::new().await;
        let item = take_in(&harness, harness.team, harness.workspace).await;
        succeed(&harness, item);
        let path = format!("/api/v1/lab/items/{item}/share");
        let reviewer = harness.reviewer_session();
        let refused = harness.post_as_session(&reviewer, &path, json!({})).await;
        assert_eq!(refused.status, 403, "{:?}", refused.body());
        assert_eq!(harness.get_as_session(&reviewer, &path).await.status, 200);
        harness.post(&path, json!({})).await;
        assert_eq!(
            harness.delete_as_session(&reviewer, &path).await.status,
            403
        );
        // A member shares and revokes.
        let member = harness.member_session();
        assert_eq!(
            harness
                .post_as_session(&member, &path, json!({}))
                .await
                .status,
            200
        );
        assert_eq!(harness.delete_as_session(&member, &path).await.status, 200);
        // A key needs the write scope.
        let reader = harness.mint_key(&[looptake_core::Scope::GenerationsRead]);
        assert_eq!(harness.post_as(&reader, &path, json!({})).await.status, 403);
    }

    #[tokio::test]
    async fn a_token_that_is_not_a_link_is_a_404() {
        let harness = Harness::new().await;
        for token in ["short", "AAAAAAAAAAAAAAAAAAAAAA", "AAAAAAAAAAAAAAAAAAAA$A"] {
            let reply = public(&harness, token).await;
            assert_eq!(reply.status, 404, "{token}");
        }
        // A take whose item is gone answers the same 404.
        let item = take_in(&harness, harness.team, harness.workspace).await;
        succeed(&harness, item);
        let shared = harness
            .post(&format!("/api/v1/lab/items/{item}/share"), json!({}))
            .await;
        harness
            .store
            .with_lab_item(item, |row| row.outputs = json!([]));
        assert_eq!(public(&harness, &token_of(&shared)).await.status, 404);
    }
}
