//! `/uploads` — a file from the caller's disk straight to our bucket, then into the library.
//!
//! Two calls around one `PUT`. [`mint`] checks the type and the size, keys the object under a new
//! asset id and signs a `PUT` with the type, the headers and the exact length in it, so the bucket
//! refuses any other body. [`complete`] finds the object under that id, checks it again, records the
//! asset and queues the probe that measures it. No row exists until the file does, so an abandoned
//! upload leaves an object under its own entity prefix, where a sweep can find it, and nothing else.
//!
//! The rule table is mirrored in `apps/web/src/lib/uploads.ts`, which refuses a file before it
//! leaves the browser; [`tests::the_browser_checks_the_same_rules`] holds the two together.

use axum::extract::State;
use axum::response::Response;
use looptake_core::{AssetId, WorkspaceId};
use looptake_db::{AssetKind, AssetSource, DbError};
use looptake_storage::{KeyPrefix, ObjectKind, ObjectStore as _, PutOptions, StorageKey, Ttl};

use crate::envelope::{created, ok};
use crate::error::ApiError;
use crate::extract::{Body, Id, Scoped};
use crate::routes::{common, view};
use crate::state::AppState;

/// The longest asset name, as `POST /assets` has it.
const MAX_NAME: usize = 120;
/// The longest category, as `POST /assets` has it.
const MAX_CATEGORY: usize = 48;
/// The longest stem kept in the stored filename. The display name keeps the whole of it.
const MAX_STEM: usize = 80;

const MIB: u64 = 1024 * 1024;

/// One type this endpoint takes: the canonical `Content-Type`, the extension the object is stored
/// under (which is what the bucket serves it as), and the library kind.
struct Rule {
    content_type: &'static str,
    extension: &'static str,
    kind: AssetKind,
}

const RULES: &[Rule] = &[
    Rule {
        content_type: "image/png",
        extension: "png",
        kind: AssetKind::Image,
    },
    Rule {
        content_type: "image/jpeg",
        extension: "jpg",
        kind: AssetKind::Image,
    },
    Rule {
        content_type: "image/webp",
        extension: "webp",
        kind: AssetKind::Image,
    },
    Rule {
        content_type: "video/mp4",
        extension: "mp4",
        kind: AssetKind::Video,
    },
    Rule {
        content_type: "video/quicktime",
        extension: "mov",
        kind: AssetKind::Video,
    },
    Rule {
        content_type: "video/webm",
        extension: "webm",
        kind: AssetKind::Video,
    },
    Rule {
        content_type: "audio/mpeg",
        extension: "mp3",
        kind: AssetKind::Audio,
    },
    Rule {
        content_type: "audio/wav",
        extension: "wav",
        kind: AssetKind::Audio,
    },
    Rule {
        content_type: "audio/mp4",
        extension: "m4a",
        kind: AssetKind::Audio,
    },
];

/// The largest file of a kind. `None` for a kind that cannot be uploaded.
const fn max_bytes(kind: AssetKind) -> Option<u64> {
    match kind {
        AssetKind::Image => Some(20 * MIB),
        AssetKind::Audio => Some(50 * MIB),
        AssetKind::Video => Some(500 * MIB),
        AssetKind::Font => None,
    }
}

/// The refusal for a file over its kind's limit.
const fn too_large(kind: AssetKind) -> ApiError {
    ApiError::Invalid(match kind {
        AssetKind::Image => "An image can be up to 20 MiB (20971520 bytes).",
        AssetKind::Audio => "An audio file can be up to 50 MiB (52428800 bytes).",
        AssetKind::Video | AssetKind::Font => "A video can be up to 500 MiB (524288000 bytes).",
    })
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mint {
    pub filename: Option<String>,
    pub content_type: Option<String>,
    pub bytes: Option<u64>,
    pub workspace_id: Option<WorkspaceId>,
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Complete {
    pub name: Option<String>,
    pub category: Option<String>,
    pub workspace_id: Option<WorkspaceId>,
}

/// `POST /uploads` — 201 with a `PUT` URL. Free, and writes no row.
pub async fn mint(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::AssetsWrite>,
    Body(body): Body<Mint>,
) -> Result<Response, ApiError> {
    let filename = body
        .filename
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .ok_or(ApiError::Invalid("`filename` is required."))?;
    let rule = RULES
        .iter()
        .find(|rule| Some(rule.content_type) == body.content_type.as_deref().map(str::trim))
        .ok_or(ApiError::Invalid(
            "`contentType` must be image/png, image/jpeg, image/webp, video/mp4, video/quicktime, \
             video/webm, audio/mpeg, audio/wav or audio/mp4.",
        ))?;
    let limit = max_bytes(rule.kind).ok_or(ApiError::Internal)?;
    let bytes = match body.bytes {
        Some(bytes) if bytes > limit => return Err(too_large(rule.kind)),
        Some(bytes) if bytes > 0 => bytes,
        _ => {
            return Err(ApiError::Invalid(
                "`bytes` is required and must be the exact size of the file.",
            ));
        }
    };

    let workspace = common::workspace(&state, &auth, body.workspace_id).await?;
    let id = AssetId::generate(state.entropy.as_ref());
    // Built from our own characters only, so a customer's filename cannot fail the key's rules.
    let key = StorageKey::new(
        auth.team,
        workspace.id,
        ObjectKind::Asset,
        id.as_uuid(),
        &stored_name(filename, rule.extension),
    )
    .map_err(|error| {
        tracing::error!(%error, "an upload key built from a sanitised name was refused");
        ApiError::Internal
    })?;

    // The length is signed into the URL, so the bucket refuses a body of any other size.
    let options = PutOptions::for_key(&key).with_declared_size(bytes);
    let signed = state
        .storage
        .presigned_put(&key, Ttl::for_put(), &options)
        .await?;

    Ok(created(serde_json::json!({
        "assetId": id,
        "kind": rule.kind.as_str(),
        "bytes": bytes,
        "uploadUrl": signed.url().as_str(),
        "method": "PUT",
        // Signed, so the `PUT` must carry exactly these. `Content-Length` is signed too, and a
        // browser sets it from the file.
        "headers": {
            "Content-Type": options.content_type(),
            "Cache-Control": options.cache_control().as_str(),
            "Content-Disposition": options.content_disposition(),
        },
        "url": state.storage.public_url(&key).map(|url| url.to_string()),
        "expiresAt": view::stamp(signed.expires_at()),
    })))
}

/// `POST /uploads/{id}/complete` — 201 with the new asset, or 200 with the one already recorded.
pub async fn complete(
    State(state): State<AppState>,
    auth: Scoped<crate::extract::AssetsWrite>,
    Id(id): Id<AssetId>,
    Body(body): Body<Complete>,
) -> Result<Response, ApiError> {
    // A retried complete answers with what the first one recorded.
    match state.store.asset(auth.team, id).await {
        Ok(existing) => return Ok(ok(view::asset(&existing))),
        Err(DbError::NotFound) => {}
        Err(error) => return Err(error.into()),
    }

    let name = text(body.name.as_deref(), MAX_NAME, "`name` is too long.")?;
    let category = text(
        body.category.as_deref(),
        MAX_CATEGORY,
        "`category` is too long.",
    )?;
    let workspace = common::workspace(&state, &auth, body.workspace_id).await?;

    // The tenant and the id are in the prefix, so another team's upload cannot be found from here.
    let prefix = KeyPrefix::entity(auth.team, workspace.id, ObjectKind::Asset, id.as_uuid())
        .map_err(|_| ApiError::Internal)?;
    let listed = state.storage.list_prefix(&prefix, 1).await?;
    let found = listed.first().ok_or(ApiError::Invalid(
        "Nothing was uploaded for this id in this workspace. PUT the file to `uploadUrl` first, \
         and send the same `workspaceId`.",
    ))?;
    let meta = state.storage.head(&found.key).await?;

    let rule = RULES
        .iter()
        .find(|rule| rule.extension == meta.key.filename().extension())
        .ok_or(ApiError::Invalid(
            "This object was not uploaded through POST /uploads.",
        ))?;
    if max_bytes(rule.kind).is_none_or(|limit| meta.size == 0 || meta.size > limit) {
        // The length was signed, so this is a file that should not exist. It goes, rather than
        // waiting in the bucket for a sweep.
        if let Err(error) = state.storage.delete(&meta.key).await {
            tracing::warn!(asset = %id, %error, "could not delete a refused upload");
        }
        return Err(too_large(rule.kind));
    }

    let (url, url_expires_at) = if let Some(url) = state.storage.public_url(&meta.key) {
        (url.to_string(), None)
    } else {
        // No CDN in this deployment: a twelve-hour link, re-signed by `GET /assets` when it ages.
        let signed = state
            .storage
            .presigned_get(&meta.key, Ttl::new(Ttl::MAX))
            .await?;
        (signed.url().to_string(), Some(signed.expires_at()))
    };

    let new = looptake_db::assets::NewAsset {
        id,
        workspace_id: workspace.id,
        kind: rule.kind,
        category,
        name: name.unwrap_or_else(|| meta.key.filename().as_str().to_owned()),
        url,
        url_expires_at,
        storage_key: Some(meta.key.to_path()),
        bytes: i64::try_from(meta.size).ok(),
        width: None,
        height: None,
        duration_ms: None,
        checksum: None,
        turbo_enabled: false,
        source: AssetSource::Upload,
    };
    let asset = match state.store.create_asset(auth.team, new).await {
        Ok(asset) => asset,
        // Two completes raced and the other one won: answer with its row.
        Err(DbError::Conflict { .. }) => {
            return Ok(ok(view::asset(&state.store.asset(auth.team, id).await?)));
        }
        Err(error) => return Err(error.into()),
    };

    // Dimensions and length come from the bytes, which the worker reads; the handler never does.
    let job = crate::jobs::asset_probe(
        looptake_core::JobId::generate(state.entropy.as_ref()),
        workspace.id,
        asset.id,
    );
    state.store.enqueue(auth.team, job).await?;

    Ok(created(view::asset(&asset)))
}

/// An optional label: trimmed, `None` when blank, refused when longer than `max` characters.
fn text(
    value: Option<&str>,
    max: usize,
    too_long: &'static str,
) -> Result<Option<String>, ApiError> {
    match value.map(str::trim).filter(|value| !value.is_empty()) {
        Some(value) if value.chars().count() > max => Err(ApiError::Invalid(too_long)),
        Some(value) => Ok(Some(value.to_owned())),
        None => Ok(None),
    }
}

/// The stored filename: the stem's ASCII letters, digits and `_`, every other run of characters as
/// one `-`, then the extension the type implies. `upload` when nothing is left.
///
/// The display name keeps what the customer called it; this only has to satisfy
/// [`looptake_storage::FileName`] and stay readable in a bucket listing.
fn stored_name(filename: &str, extension: &str) -> String {
    let stem = filename.rsplit_once('.').map_or(filename, |(stem, _)| stem);
    let mut out = String::with_capacity(stem.len().min(MAX_STEM));
    for c in stem.chars() {
        if out.len() >= MAX_STEM {
            break;
        }
        if c.is_ascii_alphanumeric() || c == '_' {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let stem = out.trim_end_matches('-');
    let stem = if stem.is_empty() { "upload" } else { stem };
    format!("{stem}.{extension}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Harness;

    fn mint_body(filename: &str, content_type: &str, bytes: u64) -> serde_json::Value {
        serde_json::json!({ "filename": filename, "contentType": content_type, "bytes": bytes })
    }

    /// Mint, then do what the browser does with the URL.
    async fn uploaded(
        harness: &Harness,
        filename: &str,
        content_type: &str,
        body: &[u8],
    ) -> String {
        let minted = harness
            .post(
                "/api/v1/uploads",
                mint_body(filename, content_type, body.len() as u64),
            )
            .await;
        assert_eq!(minted.status, 201, "{}", minted.body());
        let data = minted.data();
        let url =
            url::Url::parse(data["uploadUrl"].as_str().expect("an upload URL")).expect("a URL");
        harness
            .storage
            .upload_to_presigned(&url, bytes::Bytes::copy_from_slice(body))
            .expect("the bucket takes the signed body");
        data["assetId"].as_str().expect("an id").to_owned()
    }

    #[test]
    fn a_customers_filename_becomes_a_key_the_bucket_accepts() {
        for (given, stored) in [
            ("aisle.mp4", "aisle.mp4"),
            ("Warehouse aisle (1).MOV", "Warehouse-aisle-1.mov"),
            ("../../etc/passwd.png", "etc-passwd.png"),
            ("Café crème.png", "Caf-cr-me.png"),
            ("...", "upload.png"),
            ("名前.png", "upload.png"),
            ("no-extension", "no-extension.png"),
        ] {
            let extension = stored.rsplit_once('.').map_or("png", |(_, ext)| ext);
            let name = stored_name(given, extension);
            assert_eq!(name, stored, "{given}");
            assert!(looptake_storage::FileName::new(&name).is_ok(), "{name}");
        }
        let long = "a".repeat(500);
        assert!(looptake_storage::FileName::new(&stored_name(&long, "webm")).is_ok());
    }

    #[test]
    fn every_type_this_takes_is_one_the_store_serves_as_media() {
        // The stored extension decides the served type; a mismatch would serve a WAV as a PNG.
        for rule in RULES {
            let name = looptake_storage::FileName::new(&format!("a.{}", rule.extension))
                .expect("an extension the store knows");
            assert_eq!(name.content_type(), rule.content_type, "{}", rule.extension);
            assert_eq!(name.content_disposition(), "inline", "{}", rule.extension);
        }
    }

    #[test]
    fn the_browser_checks_the_same_rules() {
        // `lib/uploads.ts` refuses a file before it leaves the browser. A type or a limit that
        // drifts from this table would let it start uploads the API then refuses.
        let web = include_str!("../../../../web/src/lib/uploads.ts");
        for rule in RULES {
            assert!(
                web.contains(&format!("'{}'", rule.content_type)),
                "{}",
                rule.content_type
            );
        }
        for limit in ["20 * 1024 * 1024", "50 * 1024 * 1024", "500 * 1024 * 1024"] {
            assert!(web.contains(limit), "{limit}");
        }
        assert_eq!(max_bytes(AssetKind::Image), Some(20 * MIB));
        assert_eq!(max_bytes(AssetKind::Audio), Some(50 * MIB));
        assert_eq!(max_bytes(AssetKind::Video), Some(500 * MIB));
    }

    #[tokio::test]
    async fn an_upload_becomes_an_asset_the_library_lists() {
        let harness = Harness::new().await;
        let minted = harness
            .post(
                "/api/v1/uploads",
                mint_body("Aisle pan.mp4", "video/mp4", 24),
            )
            .await;
        assert_eq!(minted.status, 201, "{}", minted.body());
        let data = minted.data();
        assert_eq!(data["kind"], serde_json::json!("video"));
        assert_eq!(data["method"], serde_json::json!("PUT"));
        assert_eq!(
            data["headers"]["Content-Type"],
            serde_json::json!("video/mp4")
        );
        assert_eq!(
            data["headers"]["Content-Disposition"],
            serde_json::json!("inline")
        );
        // This harness has no CDN, so there is no public URL to promise.
        assert_eq!(data["url"], serde_json::Value::Null);
        let id = data["assetId"].as_str().expect("an id").to_owned();
        let upload = data["uploadUrl"].as_str().expect("a URL");
        assert!(upload.contains("/asset/"), "{upload}");
        assert!(upload.contains("/Aisle-pan.mp4"), "{upload}");

        harness
            .storage
            .upload_to_presigned(
                &url::Url::parse(upload).expect("a URL"),
                bytes::Bytes::from_static(b"\0\0\0\x14ftypisom\0\0\0\0isomiso2"),
            )
            .expect("the signed upload lands");

        let done = harness
            .post(
                &format!("/api/v1/uploads/{id}/complete"),
                serde_json::json!({ "name": "Aisle pan.mp4", "category": "b-roll" }),
            )
            .await;
        assert_eq!(done.status, 201, "{}", done.body());
        let asset = done.data();
        assert_eq!(asset["id"], serde_json::json!(id));
        assert_eq!(asset["source"], serde_json::json!("upload"));
        assert_eq!(asset["name"], serde_json::json!("Aisle pan.mp4"));
        assert_eq!(asset["category"], serde_json::json!("b-roll"));
        assert_eq!(asset["bytes"], serde_json::json!(24));
        assert_eq!(asset["liked"], serde_json::json!(false));

        // Without a CDN the row carries a signed link that the listing re-signs when it ages.
        let row = harness
            .store
            .asset_row(AssetId::from_uuid(
                uuid::Uuid::parse_str(&id).expect("a uuid"),
            ))
            .expect("the row");
        assert!(row.storage_key.is_some());
        assert!(row.url_expires_at.is_some());

        // The worker measures it.
        assert!(
            harness
                .store
                .queued_jobs()
                .iter()
                .any(|(_, job)| job.dedupe_key.as_deref() == Some(&format!("asset.probe:{id}"))),
            "the probe is queued"
        );

        let listed = harness.get("/api/v1/assets?source=upload").await;
        assert_eq!(listed.body()["pagination"]["total"], serde_json::json!(1));

        // A retried complete answers with the same row.
        let again = harness
            .post(
                &format!("/api/v1/uploads/{id}/complete"),
                serde_json::json!({}),
            )
            .await;
        assert_eq!(again.status, 200, "{}", again.body());
        assert_eq!(again.data()["id"], serde_json::json!(id));
    }

    #[tokio::test]
    async fn a_type_the_library_does_not_take_is_refused_before_anything_is_signed() {
        let harness = Harness::new().await;
        let before = harness.storage.len();
        for content_type in [
            "image/svg+xml",
            "text/html",
            "application/pdf",
            "image/gif",
            "",
            "VIDEO/MP4",
        ] {
            let response = harness
                .post("/api/v1/uploads", mint_body("x.bin", content_type, 10))
                .await;
            assert_eq!(response.status, 400, "{content_type}: {}", response.body());
            assert_eq!(response.error_type().as_deref(), Some("invalid_input"));
        }
        assert_eq!(harness.storage.len(), before, "nothing was written");
    }

    #[tokio::test]
    async fn each_kind_is_held_to_its_own_size() {
        let harness = Harness::new().await;
        for (content_type, limit) in [
            ("image/png", 20 * MIB),
            ("audio/wav", 50 * MIB),
            ("video/webm", 500 * MIB),
        ] {
            let at = harness
                .post("/api/v1/uploads", mint_body("a.bin", content_type, limit))
                .await;
            assert_eq!(at.status, 201, "{content_type} at its limit: {}", at.body());
            let over = harness
                .post(
                    "/api/v1/uploads",
                    mint_body("a.bin", content_type, limit + 1),
                )
                .await;
            assert_eq!(over.status, 400, "{content_type} over its limit");
        }
        for bytes in [serde_json::json!(0), serde_json::Value::Null] {
            let response = harness
                .post(
                    "/api/v1/uploads",
                    serde_json::json!({ "filename": "a.png", "contentType": "image/png", "bytes": bytes }),
                )
                .await;
            assert_eq!(response.status, 400, "{bytes}");
        }
        let nameless = harness
            .post("/api/v1/uploads", mint_body("  ", "image/png", 10))
            .await;
        assert_eq!(nameless.status, 400);
    }

    #[tokio::test]
    async fn the_signed_length_is_the_only_length_the_bucket_takes() {
        // A body of another size is refused by the bucket, so the limit is not advisory.
        let harness = Harness::new().await;
        let minted = harness
            .post("/api/v1/uploads", mint_body("a.png", "image/png", 10))
            .await;
        let url =
            url::Url::parse(minted.data()["uploadUrl"].as_str().expect("a URL")).expect("a URL");
        assert!(
            harness
                .storage
                .upload_to_presigned(&url, bytes::Bytes::from(vec![0_u8; 11]))
                .is_err()
        );
    }

    #[tokio::test]
    async fn completing_before_the_upload_is_refused_and_records_nothing() {
        let harness = Harness::new().await;
        let minted = harness
            .post("/api/v1/uploads", mint_body("a.png", "image/png", 10))
            .await;
        let id = minted.data()["assetId"].as_str().expect("an id").to_owned();
        let response = harness
            .post(
                &format!("/api/v1/uploads/{id}/complete"),
                serde_json::json!({}),
            )
            .await;
        assert_eq!(response.status, 400, "{}", response.body());
        let listed = harness.get("/api/v1/assets?source=upload").await;
        assert_eq!(listed.body()["pagination"]["total"], serde_json::json!(0));
    }

    #[tokio::test]
    async fn a_name_defaults_to_the_stored_filename() {
        let harness = Harness::new().await;
        let id = uploaded(
            &harness,
            "Voice note.m4a",
            "audio/mp4",
            b"\0\0\0\x14ftypM4A \0\0\0\0",
        )
        .await;
        let done = harness
            .post(
                &format!("/api/v1/uploads/{id}/complete"),
                serde_json::json!({}),
            )
            .await;
        assert_eq!(done.status, 201, "{}", done.body());
        assert_eq!(done.data()["name"], serde_json::json!("Voice-note.m4a"));
        assert_eq!(done.data()["kind"], serde_json::json!("audio"));
    }

    #[tokio::test]
    async fn another_teams_upload_cannot_be_completed_from_here() {
        // The prefix is built from the caller's own team, so a guessed id finds nothing.
        let harness = Harness::new().await;
        let stranger = looptake_core::TeamId::from_uuid(uuid::Uuid::from_u128(0x0bad));
        let id = AssetId::from_uuid(uuid::Uuid::from_u128(0x00a1_1e57));
        let key = StorageKey::new(
            stranger,
            harness.workspace,
            ObjectKind::Asset,
            id.as_uuid(),
            "theirs.png",
        )
        .expect("a key");
        harness
            .storage
            .put(
                &key,
                bytes::Bytes::from_static(b"\x89PNG"),
                &PutOptions::for_key(&key),
            )
            .await
            .expect("stored");
        let response = harness
            .post(
                &format!("/api/v1/uploads/{id}/complete"),
                serde_json::json!({}),
            )
            .await;
        assert_eq!(response.status, 400, "{}", response.body());
    }

    #[tokio::test]
    async fn uploading_needs_the_write_scope_and_a_session_has_it() {
        let harness = Harness::new().await;
        let reader = harness.mint_key(&[looptake_core::Scope::AssetsRead]);
        let refused = harness
            .post_as(
                &reader,
                "/api/v1/uploads",
                mint_body("a.png", "image/png", 10),
            )
            .await;
        assert_eq!(refused.status, 403);

        let session = harness
            .post_as_session(
                &harness.session,
                "/api/v1/uploads",
                mint_body("a.png", "image/png", 10),
            )
            .await;
        assert_eq!(session.status, 201, "{}", session.body());
    }
}
