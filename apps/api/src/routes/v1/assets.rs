//! `/assets` — the workspace library a deck draws on.

use axum::extract::State;
use axum::response::Response;
use looptake_core::{AssetId, TeamId, WorkspaceId};
use looptake_db::{AssetKind, AssetSource};

use crate::envelope::{Envelope, created, ok, paged};
use crate::error::ApiError;
use crate::extract::{Body, Id, Query, Scoped};
use crate::routes::common::PageQuery;
use crate::routes::{common, view};
use crate::state::AppState;
use crate::store::{AssetEdit, AssetFilter};

/// The longest asset name. A filename plus a description of the shot, and no more.
const MAX_NAME: usize = 120;
/// The longest category. These are a customer's own grouping words, not free text.
const MAX_CATEGORY: usize = 48;
/// The longest search. A few words of a name, and no more.
const MAX_SEARCH: usize = 100;

/// How close to expiry a stored URL is re-signed rather than served as it stands.
///
/// Two minutes covers the response, the render and a click.
const REFRESH_MARGIN: chrono::TimeDelta = chrono::TimeDelta::minutes(2);

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Filter {
    pub kind: Option<String>,
    pub source: Option<String>,
    pub category: Option<String>,
    pub turbo_enabled: Option<bool>,
    pub liked: Option<bool>,
    pub search: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub workspace_id: Option<WorkspaceId>,
    // Not flattened: `serde_urlencoded` cannot deserialise a flattened struct, and a flattened
    // field silently fails the whole query.
    pub page: Option<u32>,
    pub limit: Option<u32>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Create {
    pub url: Option<String>,
    pub kind: Option<String>,
    pub name: Option<String>,
    pub category: Option<String>,
    /// Whether the Turbo formats may draw on this file when they build a deck. Off by default.
    pub turbo_enabled: Option<bool>,
    pub workspace_id: Option<WorkspaceId>,
}

/// `GET /assets` — the library, with the URLs of anything we hold re-signed if they have aged out.
pub async fn list(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::AssetsRead>,
    Query(filter): Query<Filter>,
) -> Result<Response, ApiError> {
    let kind = parse_kind(filter.kind.as_deref())?;
    let source = filter
        .source
        .as_deref()
        .filter(|raw| !raw.trim().is_empty())
        .map(|raw| {
            raw.parse::<AssetSource>()
                .map_err(|_| ApiError::Invalid("`source` must be upload, lab or import."))
        })
        .transpose()?;
    let search = filter
        .search
        .as_deref()
        .map(str::trim)
        .filter(|words| !words.is_empty())
        .map(|words| {
            if words.chars().count() > MAX_SEARCH {
                Err(ApiError::Invalid("`search` is too long."))
            } else {
                Ok(words.to_owned())
            }
        })
        .transpose()?;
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
    let workspace = common::workspace(&state, &auth, filter.workspace_id).await?;
    let mut page = state
        .store
        .assets(
            auth.team,
            workspace.id,
            AssetFilter {
                kind,
                source,
                category: filter.category.clone(),
                turbo_enabled: filter.turbo_enabled,
                liked: filter.liked,
                search,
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
    refresh_expired_urls(&state, auth.team, &mut page.items).await;
    Ok(Envelope::respond(
        paged(page, |row| view::asset(&row)),
        axum::http::StatusCode::OK,
    ))
}

/// Re-sign every row on this page whose presigned URL has aged out, and write the new one back.
///
/// The row holds a presigned `GET` that expires, and nothing else revisits asset rows. The new URL
/// is written back because decks and other readers use the column, not only this response.
/// Rows with no `storage_key` (customer URL) or no `url_expires_at` (CDN URL) are skipped here and
/// by the statement. A failure to sign or write is logged and swallowed; the stale URL is served.
pub(crate) async fn refresh_expired_urls(
    state: &AppState,
    team: TeamId,
    rows: &mut [looptake_db::assets::Asset],
) {
    let deadline = state.clock.now() + REFRESH_MARGIN;
    for row in rows.iter_mut() {
        let (Some(key), Some(expires_at)) = (row.storage_key.as_deref(), row.url_expires_at) else {
            continue;
        };
        if expires_at > deadline {
            continue;
        }
        let Ok(parsed) = looptake_storage::StorageKey::parse(key) else {
            // A key that does not parse is a deploy problem, and no sweep can remove it.
            tracing::error!(asset = %row.id, "an asset holds a storage key that does not parse");
            continue;
        };
        // The same twelve hours the ingest signed for, so a listing rarely has to write.
        let ttl = looptake_storage::Ttl::new(looptake_storage::Ttl::MAX);
        let signed = match state.storage.presigned_get(&parsed, ttl).await {
            Ok(signed) => signed,
            Err(error) => {
                tracing::warn!(asset = %row.id, %error, "could not re-sign an asset URL");
                continue;
            }
        };
        let url = signed.url().as_str().to_owned();
        let expires_at = signed.expires_at();
        if let Err(error) = state
            .store
            .refresh_asset_url(team, row.id, &url, expires_at)
            .await
        {
            // The row keeps its old URL, so the next listing tries again.
            tracing::warn!(asset = %row.id, %error, "could not record a re-signed asset URL");
            continue;
        }
        row.url = url;
        row.url_expires_at = Some(expires_at);
    }
}

/// `POST /assets` — add by URL.
///
/// The row gets the declared kind and no dimensions. The worker reads the real dimensions, because
/// fetching a customer-supplied URL in a handler would be an SSRF risk.
pub async fn create(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::AssetsWrite>,
    Body(body): Body<Create>,
) -> Result<Response, ApiError> {
    let url = common::web_url(body.url.as_deref().unwrap_or_default(), "url")?;
    let declared = parse_kind(body.kind.as_deref())?;
    let workspace = common::workspace(&state, &auth, body.workspace_id).await?;

    let name = match body
        .name
        .as_deref()
        .filter(|value| !value.trim().is_empty())
    {
        Some(value) => common::required_text(
            Some(value),
            MAX_NAME,
            "`name` is required.",
            "`name` is too long.",
        )?,
        // The filename, which is what a customer recognises in a library of forty clips.
        None => filename_of(&url),
    };
    if let Some(category) = body.category.as_deref().filter(|v| !v.trim().is_empty()) {
        common::required_text(
            Some(category),
            MAX_CATEGORY,
            "`category` is required.",
            "`category` is too long.",
        )?;
    }

    let asset = state
        .store
        .create_asset(
            auth.team,
            looptake_db::assets::NewAsset {
                id: AssetId::generate(state.entropy.as_ref()),
                workspace_id: workspace.id,
                // Until the worker has fetched it, the extension is the best guess.
                kind: declared.unwrap_or_else(|| kind_of(&url)),
                category: body.category.map(|value| value.trim().to_owned()),
                name,
                url: url.clone(),
                // `None` until the ingest has the bytes: the URL is the customer's and has no
                // known expiry. The ingest writes all three together.
                url_expires_at: None,
                storage_key: None,
                bytes: None,
                width: None,
                height: None,
                duration_ms: None,
                checksum: None,
                // Off unless the caller opts in: a Turbo format must not draw on a clip nobody
                // chose for it.
                turbo_enabled: body.turbo_enabled.unwrap_or(false),
                source: AssetSource::Import,
            },
        )
        .await?;

    // Queued rather than done here: fetching a customer-supplied URL in a handler is an SSRF risk.
    let job = crate::jobs::asset_probe(
        looptake_core::JobId::generate(state.entropy.as_ref()),
        workspace.id,
        asset.id,
    );
    state.store.enqueue(auth.team, job).await?;

    Ok(created(view::asset(&asset)))
}

/// A library edit.
///
/// `category` is a nested option and `name` is not: a name is `not null`, while a category can be
/// cleared. The statement assigns both columns, so a flat category would erase it on every rename.
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Update {
    pub name: Option<String>,
    #[serde(default, deserialize_with = "present")]
    pub category: Option<Option<String>>,
    pub turbo_enabled: Option<bool>,
    pub liked: Option<bool>,
}

/// Deserialize a field so that being present is distinguishable from being `null`.
///
/// serde collapses an explicit `null` into the outer `None`, so the outer layer must be filled
/// only by `#[serde(default)]`, by absence.
#[allow(
    clippy::option_option,
    reason = "the nesting is the distinction between an absent field and an explicit null, and \
              `RENAME_ASSET` assigns both columns unconditionally. Flattening it would clear a \
              category on every rename that did not mention one."
)]
fn present<'de, D>(deserializer: D) -> Result<Option<Option<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    serde::Deserialize::deserialize(deserializer).map(Some)
}

/// `PATCH /assets/{id}` — rename, refile, like, or change what Turbo may draw on.
///
/// `turboEnabled` is a label, not yet a permission: `GET /assets?turboEnabled=` filters on it, but
/// nothing reads the pool it describes, because this build's rasteriser cannot draw a clip.
pub async fn update(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::AssetsWrite>,
    Id(id): Id<AssetId>,
    Body(body): Body<Update>,
) -> Result<Response, ApiError> {
    let name = match body.name.as_deref().map(str::trim) {
        Some(value) => Some(common::required_text(
            Some(value),
            MAX_NAME,
            "`name` cannot be blank.",
            "`name` is too long.",
        )?),
        None => None,
    };
    // A blank string clears, as does `null`: both arrive here as `Some(None)`.
    let category = match &body.category {
        Some(Some(value)) if value.trim().is_empty() => Some(None),
        Some(Some(value)) => Some(Some(common::required_text(
            Some(value.trim()),
            MAX_CATEGORY,
            "`category` cannot be blank.",
            "`category` is too long.",
        )?)),
        Some(None) => Some(None),
        None => None,
    };

    let edit = AssetEdit {
        name,
        category,
        turbo_enabled: body.turbo_enabled,
        liked: body.liked,
    };
    if edit.is_empty() {
        // An empty `PATCH` is refused: `200` would report an edit that did not happen.
        return Err(ApiError::Invalid(
            "Send at least one of `name`, `category`, `turboEnabled` or `liked`.",
        ));
    }

    let asset = state.store.update_asset(auth.team, id, &edit).await?;
    Ok(ok(view::asset(&asset)))
}

/// `DELETE /assets/{id}` — take the row and the bytes behind it.
///
/// The row goes first and the objects second. Storage is not transactional with Postgres, and an
/// orphan object that a prefix sweep can find is survivable, while a row with lost bytes is not.
/// The whole entity prefix is swept, because a failed ingest can leave objects no row names. This
/// is safe for assets because each object is keyed under its own asset id and never shared.
pub async fn remove(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::AssetsWrite>,
    Id(id): Id<AssetId>,
) -> Result<Response, ApiError> {
    // The row first. Another team's id gets a `404` here, before the bucket is touched.
    let deleted = state.store.delete_asset(auth.team, id).await?;

    let swept = match looptake_storage::delete_entity_objects(
        state.storage.as_ref(),
        auth.team,
        deleted.workspace_id,
        looptake_storage::ObjectKind::Asset,
        id.as_uuid(),
    )
    .await
    {
        Ok(swept) => swept,
        Err(error) => {
            // The row is already gone, so the request still succeeds. The orphan stays under a
            // prefix a sweep can find; logged at `error` because nothing else will notice it.
            tracing::error!(asset = %id, %error, "an asset's row went and its objects did not");
            looptake_storage::Swept::default()
        }
    };
    if deleted.storage_key.is_some() && swept.deleted == 0 {
        // The row named an object and the prefix held none: a key this crate's listing cannot see.
        tracing::warn!(asset = %id, "an asset named an object the sweep did not find");
    }

    Ok(ok(serde_json::json!({
        "id": id,
        "deleted": true,
        // Reported, so the customer can tell "the row is gone" from "the file is gone".
        "objectsRemoved": swept.deleted,
    })))
}

fn parse_kind(value: Option<&str>) -> Result<Option<AssetKind>, ApiError> {
    value
        .filter(|raw| !raw.trim().is_empty())
        .map(|raw| {
            raw.parse::<AssetKind>()
                .map_err(|_| ApiError::Invalid("`kind` must be image, video, audio or font."))
        })
        .transpose()
}

/// The last path segment, or a fixed word when there is none.
fn filename_of(url: &str) -> String {
    url.rsplit('/')
        .find(|segment| !segment.is_empty())
        .map(|segment| segment.split('?').next().unwrap_or(segment))
        .filter(|segment| !segment.is_empty())
        .map_or_else(
            || "Untitled asset".to_owned(),
            |segment| segment.chars().take(MAX_NAME).collect(),
        )
}

/// A guess from the extension, replaced by the worker once the bytes are in hand.
fn kind_of(url: &str) -> AssetKind {
    let lower = url.to_lowercase();
    let extension = lower.rsplit('.').next().unwrap_or_default();
    match extension {
        "mp4" | "mov" | "webm" | "m4v" => AssetKind::Video,
        "mp3" | "wav" | "m4a" | "aac" | "ogg" => AssetKind::Audio,
        "ttf" | "otf" | "woff" | "woff2" => AssetKind::Font,
        _ => AssetKind::Image,
    }
}

#[cfg(test)]
mod tests {
    use crate::testing::Harness;

    /// Seed a row in the state the ingest leaves one in: our object, our URL, and an expiry.
    ///
    /// `ages` is how long ago the credential died. A positive value is the case the read path
    /// exists for; a negative one is a URL with life left in it.
    async fn stored_asset(
        harness: &Harness,
        ages: chrono::TimeDelta,
    ) -> (looptake_core::AssetId, String) {
        use looptake_storage::ObjectStore as _;

        let id = looptake_core::AssetId::from_uuid(uuid::Uuid::from_u128(0x005a_55e7));
        let key = looptake_storage::StorageKey::new(
            harness.team,
            harness.workspace,
            looptake_storage::ObjectKind::Asset,
            id.as_uuid(),
            "aisle.mp4",
        )
        .expect("a key the ingest could have built");
        harness
            .storage
            .put(
                &key,
                bytes::Bytes::from_static(b"\0\0\0\x14ftypisom\0\0\0\0isomiso2"),
                &looptake_storage::PutOptions::for_key(&key),
            )
            .await
            .expect("the fixture stores the object");

        let now = harness.state.clock.now();
        let stale = "https://memory.invalid/signed-a-while-ago".to_owned();
        harness.store.put_asset(looptake_db::assets::Asset {
            id,
            workspace_id: harness.workspace,
            kind: looptake_db::AssetKind::Video,
            category: None,
            name: "Aisle".to_owned(),
            url: stale.clone(),
            url_expires_at: Some(now - ages),
            storage_key: Some(key.to_path()),
            bytes: Some(64),
            width: None,
            height: None,
            duration_ms: None,
            checksum: None,
            turbo_enabled: false,
            source: looptake_db::AssetSource::Import,
            liked: false,
            lab_item_id: None,
            created_at: now,
            updated_at: now,
        });
        (id, stale)
    }

    fn row_for(rows: &[serde_json::Value], id: looptake_core::AssetId) -> &serde_json::Value {
        rows.iter()
            .find(|row| row["id"] == serde_json::json!(id))
            .expect("the seeded row is on the page")
    }

    #[tokio::test]
    async fn a_url_that_has_aged_out_is_re_signed_before_the_listing_answers() {
        // Without a CDN base the ingest leaves a presigned `GET` that dies after twelve hours.
        let harness = Harness::new().await;
        let (id, stale) = stored_asset(&harness, chrono::TimeDelta::hours(1)).await;

        let response = harness.get("/api/v1/assets").await;
        assert_eq!(response.status, 200);
        let rows = response.data();
        let rows = rows.as_array().expect("an array");
        let url = row_for(rows, id)["url"].as_str().unwrap_or_default();
        assert_ne!(url, stale, "the expired credential was served as it stood");
        assert!(url.starts_with("http"), "{url}");

        // Written back, not only signed for this response.
        let row = harness.store.asset_row(id).expect("the row is still there");
        assert_eq!(row.url, url);
        assert!(
            row.url_expires_at
                .is_some_and(|at| at > harness.state.clock.now()),
            "the new expiry has to move with the new URL"
        );
    }

    #[tokio::test]
    async fn a_url_with_life_left_in_it_is_served_as_it_stands() {
        // A credential that has not aged out is not re-signed.
        let harness = Harness::new().await;
        let (id, fresh) = stored_asset(&harness, -chrono::TimeDelta::hours(6)).await;

        let response = harness.get("/api/v1/assets").await;
        let rows = response.data();
        let rows = rows.as_array().expect("an array");
        assert_eq!(row_for(rows, id)["url"], serde_json::json!(fresh));
    }

    #[tokio::test]
    async fn the_customers_own_address_is_never_re_signed() {
        // The fixture asset has the customer's own URL and no object of ours; it must not be
        // replaced with a credential.
        let harness = Harness::new().await;
        let response = harness.get("/api/v1/assets").await;
        let rows = response.data();
        let rows = rows.as_array().expect("an array");
        let theirs = rows
            .iter()
            .find(|row| row["name"] == serde_json::json!("Warehouse aisle, slow pan"))
            .expect("the fixture row");
        assert_eq!(
            theirs["url"],
            serde_json::json!("https://cdn.looptake.test/clip.mp4")
        );
    }

    #[tokio::test]
    async fn renaming_leaves_the_grouping_the_request_did_not_mention() {
        // `RENAME_ASSET` assigns both columns. The fixture asset is filed under `b-roll`.
        let harness = Harness::new().await;
        let listing = harness.get("/api/v1/assets").await;
        let rows = listing.data();
        let id = rows.as_array().expect("an array")[0]["id"].clone();
        let id = id.as_str().expect("an id");

        let response = harness
            .patch(
                &format!("/api/v1/assets/{id}"),
                serde_json::json!({ "name": "Aisle, slow pan" }),
            )
            .await;
        assert_eq!(response.status, 200, "{}", response.body());
        let data = response.data();
        assert_eq!(data["name"], serde_json::json!("Aisle, slow pan"));
        assert_eq!(data["category"], serde_json::json!("b-roll"));
    }

    #[tokio::test]
    async fn a_null_category_clears_the_grouping() {
        // The distinction the nested option carries. Absent leaves it; `null` clears it.
        let harness = Harness::new().await;
        let listing = harness.get("/api/v1/assets").await;
        let rows = listing.data();
        let id = rows.as_array().expect("an array")[0]["id"].clone();
        let id = id.as_str().expect("an id");

        let response = harness
            .patch(
                &format!("/api/v1/assets/{id}"),
                serde_json::json!({ "category": serde_json::Value::Null }),
            )
            .await;
        assert_eq!(response.status, 200, "{}", response.body());
        assert_eq!(response.data()["category"], serde_json::Value::Null);
    }

    #[tokio::test]
    async fn turbo_membership_can_be_taken_back() {
        // The flag can be changed after upload.
        let harness = Harness::new().await;
        let listing = harness.get("/api/v1/assets").await;
        let rows = listing.data();
        let row = &rows.as_array().expect("an array")[0];
        assert_eq!(row["turboEnabled"], serde_json::json!(true), "the fixture");
        let id = row["id"].as_str().expect("an id");

        let response = harness
            .patch(
                &format!("/api/v1/assets/{id}"),
                serde_json::json!({ "turboEnabled": false }),
            )
            .await;
        assert_eq!(response.status, 200, "{}", response.body());
        assert_eq!(response.data()["turboEnabled"], serde_json::json!(false));

        // The filter is the only thing in this build that reads the flag.
        let opted_in = harness.get("/api/v1/assets?turboEnabled=true").await;
        assert_eq!(opted_in.body()["pagination"]["total"], serde_json::json!(0));
    }

    #[tokio::test]
    async fn a_patch_that_asks_for_nothing_is_refused_rather_than_answered_200() {
        // A `200` here would report an edit that did not happen.
        let harness = Harness::new().await;
        let listing = harness.get("/api/v1/assets").await;
        let rows = listing.data();
        let id = rows.as_array().expect("an array")[0]["id"].clone();
        let response = harness
            .patch(
                &format!("/api/v1/assets/{}", id.as_str().expect("an id")),
                serde_json::json!({}),
            )
            .await;
        assert_eq!(response.status, 400, "{}", response.body());
    }

    #[tokio::test]
    async fn deleting_takes_the_row_and_the_bytes_behind_it() {
        // The row goes first and the object second, so a failure leaves an orphan a prefix sweep
        // can find rather than a row pointing at missing bytes.
        use looptake_storage::ObjectStore as _;

        let harness = Harness::new().await;
        let (id, _) = stored_asset(&harness, chrono::TimeDelta::hours(1)).await;
        let key = harness
            .store
            .asset_row(id)
            .and_then(|row| row.storage_key)
            .expect("the seeded row names its object");
        let parsed = looptake_storage::StorageKey::parse(&key).expect("a well-formed key");
        assert!(harness.storage.head(&parsed).await.is_ok(), "seeded");

        let response = harness.delete(&format!("/api/v1/assets/{id}")).await;
        assert_eq!(response.status, 200, "{}", response.body());
        assert_eq!(response.data()["objectsRemoved"], serde_json::json!(1));

        assert!(harness.store.asset_row(id).is_none(), "the row went");
        assert!(
            harness.storage.head(&parsed).await.is_err(),
            "and so did the bytes"
        );

        // A second delete is a 404, not a second success.
        let again = harness.delete(&format!("/api/v1/assets/{id}")).await;
        assert_eq!(again.status, 404);
    }

    #[tokio::test]
    async fn deleting_a_row_the_ingest_never_reached_removes_no_object_and_says_so() {
        // The fixture asset has the customer's own URL and no key, so `0` objects are removed.
        let harness = Harness::new().await;
        let listing = harness.get("/api/v1/assets").await;
        let rows = listing.data();
        let id = rows.as_array().expect("an array")[0]["id"].clone();
        let response = harness
            .delete(&format!("/api/v1/assets/{}", id.as_str().expect("an id")))
            .await;
        assert_eq!(response.status, 200, "{}", response.body());
        assert_eq!(response.data()["objectsRemoved"], serde_json::json!(0));
        assert_eq!(response.data()["deleted"], serde_json::json!(true));
    }

    #[tokio::test]
    async fn editing_and_deleting_need_the_write_scope() {
        // Both need `assets:write`.
        let harness = Harness::new().await;
        let reader = harness.mint_key(&[looptake_core::Scope::AssetsRead]);
        let listing = harness.get("/api/v1/assets").await;
        let rows = listing.data();
        let id = rows.as_array().expect("an array")[0]["id"].clone();
        let id = id.as_str().expect("an id");

        let patched = harness
            .patch_as(
                &reader,
                &format!("/api/v1/assets/{id}"),
                serde_json::json!({ "name": "Nope" }),
            )
            .await;
        assert_eq!(patched.status, 403);

        let deleted = harness
            .delete_as(&reader, &format!("/api/v1/assets/{id}"))
            .await;
        assert_eq!(deleted.status, 403);
    }

    #[tokio::test]
    async fn the_library_lists_and_filters() {
        let harness = Harness::new().await;
        let all = harness.get("/api/v1/assets").await;
        assert_eq!(all.status, 200);
        assert_eq!(all.body()["pagination"]["total"], serde_json::json!(1));

        let filtered = harness
            .get("/api/v1/assets?kind=video&turboEnabled=true&limit=1")
            .await;
        let rows = filtered.data();
        let rows = rows.as_array().expect("an array");
        assert_eq!(rows[0]["kind"], serde_json::json!("video"));
        assert_eq!(rows[0]["turboEnabled"], serde_json::json!(true));

        // A filter that matches nothing is an empty page, not a 404.
        let none = harness.get("/api/v1/assets?kind=font").await;
        assert_eq!(none.status, 200);
        assert_eq!(none.body()["pagination"]["total"], serde_json::json!(0));
    }

    #[tokio::test]
    async fn adding_one_takes_its_name_from_the_url_when_none_is_given() {
        let harness = Harness::new().await;
        let response = harness
            .post(
                "/api/v1/assets",
                serde_json::json!({ "url": "https://cdn.example.com/aisle.mp4" }),
            )
            .await;
        assert_eq!(response.status, 201);

        let data = response.data();
        assert_eq!(data["name"], serde_json::json!("aisle.mp4"));
        assert_eq!(data["kind"], serde_json::json!("video"));
        // Never on by default: a Turbo format drawing on an unreviewed clip publishes it.
        assert_eq!(data["turboEnabled"], serde_json::json!(false));
        // The real dimensions are the worker's to read, not the caller's to declare.
        assert_eq!(data["durationMs"], serde_json::Value::Null);
    }

    #[tokio::test]
    async fn a_url_that_is_not_fetchable_is_invalid_input() {
        let harness = Harness::new().await;
        for hostile in ["file:///etc/passwd", "javascript:alert(1)", "nonsense"] {
            let response = harness
                .post("/api/v1/assets", serde_json::json!({ "url": hostile }))
                .await;
            assert_eq!(response.status, 400, "{hostile}");
        }
    }

    #[tokio::test]
    async fn writing_needs_the_write_scope() {
        let harness = Harness::new().await;
        let reader = harness.mint_key(&[looptake_core::Scope::AssetsRead]);
        let response = harness
            .post_as(
                &reader,
                "/api/v1/assets",
                serde_json::json!({ "url": "https://cdn.example.com/x.png" }),
            )
            .await;
        assert_eq!(response.status, 403);
    }
}
