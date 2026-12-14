//! Fetch a newly added asset, store it in our own bucket, and record what it is.
//!
//! A job, not part of `POST /assets`: the URL is customer-supplied, so it is fetched through the
//! guarded [`RemoteMedia`](looptake_providers::RemoteMedia) port (address guard, byte cap, format
//! allowlist, deadline). Audio and fonts are refused by that allowlist and skipped. Bytes and
//! checksum are always recorded; [`crate::probe`] reads dimensions and duration from headers only.
//! Unmeasured columns stay `None`, never zero. A failed fetch is a skip: the asset stays usable.
//!
//! An upload (`POST /uploads`) is already in our bucket, so [`measure_upload`] reads it from there
//! and fetches nothing.

use bytes::Bytes;
use looptake_core::AssetId;
use looptake_db::assets::Probe;
use looptake_db::enums::AssetKind;
use looptake_db::jobs::Job;
use looptake_storage::{ObjectKind, PutOptions, StorageKey};
use serde::Deserialize;
use sha2::{Digest as _, Sha256};

use crate::context::WorkerContext;
use crate::error::{WorkerError, WorkerResult};
use crate::jobs::{payload, team};

/// What an asset ingest is told.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbePayload {
    /// The asset to measure.
    pub asset_id: AssetId,
}

/// Fetch, store and measure one asset.
///
/// # Errors
///
/// [`WorkerError`]. A row that is gone is terminal; a source that will not answer, or answers with
/// something this build does not store, is a skip rather than a failure, because the asset itself
/// is fine. A bucket that will not take the object *is* a failure and is retried: the row would
/// otherwise keep pointing at the customer's server while claiming to have been ingested.
pub async fn run(context: &WorkerContext, job: &Job) -> WorkerResult<serde_json::Value> {
    let team = team(job)?;
    let input: ProbePayload = payload(job)?;

    let asset = context.assets.asset(team, input.asset_id).await?;
    if asset.source == looptake_db::AssetSource::Upload {
        return measure_upload(context, team, &asset).await;
    }
    // Both columns: a row with measurements but no object died between the two writes and must
    // re-run; a row with both is finished.
    if asset.bytes.is_some() && asset.storage_key.is_some() {
        return Err(WorkerError::skipped("this asset has already been ingested"));
    }

    // The guarded outbound port, not the renderer's local media cache.
    let fetched = match context.remote_media.fetch(&asset.url).await {
        Ok(fetched) => fetched,
        Err(error) => {
            // The asset stays usable through its URL, so this is a skip with a reason, not a dead
            // letter. Audio and font assets, refused by the allowlist, land here too.
            tracing::warn!(asset_id = %asset.id, %error, "an asset could not be fetched to ingest");
            return Err(WorkerError::skipped(format!(
                "the asset could not be fetched to store and measure: {error}"
            )));
        }
    };

    // Named by the hash of its bytes under the asset's id: a reclaimed ingest overwrites the same
    // key, and one row owns its object, so `DELETE /assets/{id}` can sweep the entity prefix.
    let digest = Sha256::digest(&fetched.bytes);
    let filename = format!("{}.{}", super::hex(&digest), fetched.media_type.extension());
    let key = StorageKey::new(
        team,
        asset.workspace_id,
        // `Asset`, not `Render`: the customer's own file. It never expires, and sweeps over our
        // renders must not reach it.
        ObjectKind::Asset,
        asset.id.as_uuid(),
        &filename,
    )?;
    let options = PutOptions::for_key(&key).with_content_type(fetched.media_type.content_type())?;
    context
        .objects
        .put(&key, Bytes::clone(&fetched.bytes), &options)
        .await?;

    // The URL and its expiry together. Written before the measurements, so a partial run leaves a
    // row that a re-run fixes (object, no numbers) rather than one skipped for ever.
    let (url, expires_at) = super::render::reachable_url_and_expiry(context, &key).await?;
    let stored_key = key.to_path();
    context
        .assets
        .record_object(team, asset.id, &stored_key, &url, expires_at)
        .await?;

    // One measurer: `crate::probe` handles ISO base media and Matroska and falls back to this
    // module's PNG/JPEG walk, so assets and ingested `videoUrl`s are measured by the same code.
    let shape = crate::probe::probe(&fetched.bytes);
    let detected = detect_kind(&fetched.bytes);
    let probe = Probe {
        bytes: i64::try_from(fetched.bytes.len()).ok(),
        width: shape.width.and_then(|width| i32::try_from(width).ok()),
        height: shape.height.and_then(|height| i32::try_from(height).ok()),
        duration_ms: shape.duration_ms.and_then(|ms| i32::try_from(ms).ok()),
        checksum: Some(digest.into()),
    };

    // Only when the octets disagree with what was declared. A caller who said `video` and uploaded
    // a PNG has an asset no deck can draw, and the row is the only place that can say so.
    let corrected = detected.filter(|kind| *kind != asset.kind);
    context
        .assets
        .record_probe(team, asset.id, &probe, corrected)
        .await?;

    Ok(serde_json::json!({
        "assetId": asset.id,
        // The key, never the URL: a presigned URL is a bearer credential, and job records are
        // widely readable.
        "storageKey": stored_key,
        "urlExpiresAt": expires_at,
        "bytes": probe.bytes,
        "width": probe.width,
        "height": probe.height,
        "durationMs": probe.duration_ms,
        "kind": corrected.map(AssetKind::as_str),
    }))
}

/// Measure an uploaded file where it already is.
///
/// Read whole, as the fetch path reads a remote file, so the same cap applies: a file over
/// [`MAX_MEDIA_BYTES`](looptake_providers::MAX_MEDIA_BYTES) keeps the size `POST /uploads/{id}/complete`
/// recorded and nothing more. Re-running writes the same numbers.
async fn measure_upload(
    context: &WorkerContext,
    team: looptake_core::TeamId,
    asset: &crate::ports::AssetSubject,
) -> WorkerResult<serde_json::Value> {
    let key = asset
        .storage_key
        .as_deref()
        .ok_or_else(|| WorkerError::skipped("an upload with no object has nothing to measure"))?;
    let key = StorageKey::parse(key)?;
    let meta = context.objects.head(&key).await?;
    if meta.size > looptake_providers::MAX_MEDIA_BYTES {
        return Err(WorkerError::skipped(
            "the upload is too large to measure in process; its size is recorded",
        ));
    }
    let bytes = context.objects.get(&key).await?;

    let digest = Sha256::digest(&bytes);
    let shape = crate::probe::probe(&bytes);
    let probe = Probe {
        bytes: i64::try_from(bytes.len()).ok(),
        width: shape.width.and_then(|width| i32::try_from(width).ok()),
        height: shape.height.and_then(|height| i32::try_from(height).ok()),
        duration_ms: shape.duration_ms.and_then(|ms| i32::try_from(ms).ok()),
        checksum: Some(digest.into()),
    };
    let corrected = detect_kind(&bytes).filter(|kind| *kind != asset.kind);
    context
        .assets
        .record_probe(team, asset.id, &probe, corrected)
        .await?;

    Ok(serde_json::json!({
        "assetId": asset.id,
        "storageKey": key.to_path(),
        "bytes": probe.bytes,
        "width": probe.width,
        "height": probe.height,
        "durationMs": probe.duration_ms,
        "kind": corrected.map(AssetKind::as_str),
    }))
}

/// Pixel dimensions read out of an image header, without decoding the image.
///
/// Parses headers, never decodes: a decoder is an attack surface, and a huge image must not be
/// rasterised to learn its size.
#[must_use]
pub fn image_dimensions(bytes: &[u8]) -> Option<(i32, i32)> {
    png_dimensions(bytes).or_else(|| jpeg_dimensions(bytes))
}

/// PNG: an 8-byte signature, then an `IHDR` chunk whose first eight bytes are width and height as
/// big-endian `u32`s. Fixed offsets, because `IHDR` must be the first chunk.
fn png_dimensions(bytes: &[u8]) -> Option<(i32, i32)> {
    const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    if bytes.len() < 24 || bytes[..8] != SIGNATURE || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
    Some((i32::try_from(width).ok()?, i32::try_from(height).ok()?))
}

/// JPEG: walk the marker segments to the frame header, whose payload carries height then width.
///
/// The walk is bounded by the buffer and every length is checked, because the length fields are
/// attacker-controlled: a segment claiming to be 65,535 bytes long in a 40-byte file must end the
/// walk rather than index past the end.
fn jpeg_dimensions(bytes: &[u8]) -> Option<(i32, i32)> {
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return None;
    }
    let mut cursor = 2_usize;
    while cursor + 4 <= bytes.len() {
        if bytes[cursor] != 0xFF {
            cursor += 1;
            continue;
        }
        let marker = bytes[cursor + 1];
        // Standalone markers carry no length: padding, restart markers, and the start of scan,
        // past which there are no more headers to find.
        if marker == 0xFF {
            cursor += 1;
            continue;
        }
        if matches!(marker, 0xD8 | 0xD9) || (0xD0..=0xD7).contains(&marker) {
            cursor += 2;
            continue;
        }
        let length = usize::from(u16::from_be_bytes([bytes[cursor + 2], bytes[cursor + 3]]));
        if length < 2 || cursor + 2 + length > bytes.len() {
            return None;
        }
        // SOF0..SOF15, excluding the four that are not frame headers at all.
        if (0xC0..=0xCF).contains(&marker) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
            let payload = &bytes[cursor + 4..cursor + 2 + length];
            if payload.len() < 5 {
                return None;
            }
            let height = u16::from_be_bytes([payload[1], payload[2]]);
            let width = u16::from_be_bytes([payload[3], payload[4]]);
            return Some((i32::from(width), i32::from(height)));
        }
        cursor += 2 + length;
    }
    None
}

/// The kind the octets say the file is, when they say it unambiguously.
///
/// Magic numbers only. A file whose bytes name no format this build recognises leaves the declared
/// kind alone: overwriting a caller's `video` with a guess would be worse than trusting them.
#[must_use]
pub fn detect_kind(bytes: &[u8]) -> Option<AssetKind> {
    let starts = |prefix: &[u8]| bytes.starts_with(prefix);
    if starts(&[0x89, b'P', b'N', b'G']) || starts(&[0xFF, 0xD8, 0xFF]) || starts(b"GIF8") {
        return Some(AssetKind::Image);
    }
    // RIFF containers name their form at offset 8: `WEBP` is an image, `WAVE` is audio.
    if starts(b"RIFF") && bytes.len() >= 12 {
        return match &bytes[8..12] {
            b"WEBP" => Some(AssetKind::Image),
            b"WAVE" => Some(AssetKind::Audio),
            _ => None,
        };
    }
    // ISO base media: a `ftyp` box at offset 4. MP4, M4A and MOV all land here, and telling audio
    // from video needs the brand, which is why only the video brands are claimed.
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        return match &bytes[8..12] {
            b"M4A " => Some(AssetKind::Audio),
            _ => Some(AssetKind::Video),
        };
    }
    if starts(&[0x1A, 0x45, 0xDF, 0xA3]) {
        // Matroska/WebM. Both are containers; short-form use is video.
        return Some(AssetKind::Video);
    }
    if starts(b"ID3") || starts(&[0xFF, 0xFB]) {
        return Some(AssetKind::Audio);
    }
    if starts(b"OTTO") || starts(&[0x00, 0x01, 0x00, 0x00]) || starts(b"wOF2") || starts(b"wOFF") {
        return Some(AssetKind::Font);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::{Harness, job, team, workspace};
    use crate::jobs::JobKind;
    use crate::ports::AssetSubject;

    /// A one-pixel PNG, written by hand so the header offsets are the ones under test.
    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        bytes.extend_from_slice(&13_u32.to_be_bytes());
        bytes.extend_from_slice(b"IHDR");
        bytes.extend_from_slice(&width.to_be_bytes());
        bytes.extend_from_slice(&height.to_be_bytes());
        bytes.extend_from_slice(&[8, 6, 0, 0, 0]);
        bytes
    }

    /// An ISO box: `[u32 size][4-byte type][payload]`.
    fn iso(kind: [u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(payload.len() + 8);
        let size = u32::try_from(payload.len() + 8).expect("small fixture");
        out.extend_from_slice(&size.to_be_bytes());
        out.extend_from_slice(&kind);
        out.extend_from_slice(payload);
        out
    }

    /// A minimal MP4: an `ftyp`, then a `moov` carrying an `mvhd` and one `trak`.
    ///
    /// Written by hand rather than checked in as a binary, so the offsets under test are the ones
    /// this fixture states and a reader can see what the walker is being asked to find.
    fn mp4(timescale: u32, duration: u32, width: u32, height: u32) -> Vec<u8> {
        let mut mvhd = vec![0, 0, 0, 0];
        mvhd.extend_from_slice(&0_u32.to_be_bytes()); // creation
        mvhd.extend_from_slice(&0_u32.to_be_bytes()); // modification
        mvhd.extend_from_slice(&timescale.to_be_bytes());
        mvhd.extend_from_slice(&duration.to_be_bytes());
        mvhd.extend_from_slice(&[0; 80]); // rate, volume, matrix, predefined

        let mut tkhd = vec![0, 0, 0, 0];
        tkhd.extend_from_slice(&[0; 20]); // creation, modification, id, reserved, duration
        tkhd.extend_from_slice(&[0; 16]); // reserved, layer, group, volume, reserved
        tkhd.extend_from_slice(&[0; 36]); // matrix
        // 16.16 fixed point, which is the one thing about `tkhd` that is easy to get wrong.
        tkhd.extend_from_slice(&(width << 16).to_be_bytes());
        tkhd.extend_from_slice(&(height << 16).to_be_bytes());

        let mut moov = iso(*b"mvhd", &mvhd);
        moov.extend_from_slice(&iso(*b"trak", &iso(*b"tkhd", &tkhd)));
        let mut out = iso(*b"ftyp", b"isom\0\0\0\0isomiso2");
        out.extend_from_slice(&iso(*b"moov", &moov));
        out
    }

    fn asset_id(n: u128) -> AssetId {
        AssetId::from_uuid(uuid::Uuid::from_u128(0xc000 + n))
    }

    fn probe_job(id: AssetId) -> Job {
        job(
            JobKind::AssetProbe,
            Some(team()),
            serde_json::json!({ "assetId": id }),
        )
    }

    #[tokio::test]
    async fn a_probe_writes_the_size_the_dimensions_and_the_checksum() {
        // The file's real width and height, not the declared ones.
        let h = Harness::new();
        let id = asset_id(1);
        let url = "https://cdn.example/aisle.png";
        h.remote_media.insert(url, png(1080, 1920));
        h.store.seed_asset(
            team(),
            AssetSubject {
                id,
                workspace_id: workspace(),
                url: url.to_owned(),
                kind: AssetKind::Image,
                bytes: None,
                storage_key: None,
                source: looptake_db::AssetSource::Import,
            },
        );

        let result = run(&h.context, &probe_job(id))
            .await
            .expect("the probe runs");
        assert_eq!(result["width"], serde_json::json!(1080));
        assert_eq!(result["height"], serde_json::json!(1920));

        let row = h.store.asset_probe(id).expect("the probe landed");
        assert_eq!(row.width, Some(1080));
        assert_eq!(row.height, Some(1920));
        assert!(row.bytes.is_some_and(|count| count > 0));
        assert!(row.checksum.is_some(), "the dedupe key has to be written");
    }

    #[tokio::test]
    async fn a_video_asset_is_measured_out_of_its_own_container_header() {
        // The file's real duration, read from `mvhd`.
        let h = Harness::new();
        let id = asset_id(5);
        let url = "https://cdn.example/aisle.mp4";
        // timescale 600, duration 5,520 ticks — 9.2 seconds, which is the published example.
        h.remote_media.insert(url, mp4(600, 5_520, 1080, 1920));
        h.store.seed_asset(
            team(),
            AssetSubject {
                id,
                workspace_id: workspace(),
                url: url.to_owned(),
                kind: AssetKind::Video,
                bytes: None,
                storage_key: None,
                source: looptake_db::AssetSource::Import,
            },
        );

        let result = run(&h.context, &probe_job(id))
            .await
            .expect("the probe runs");
        assert_eq!(result["durationMs"], serde_json::json!(9_200));

        let row = h.store.asset_probe(id).expect("the probe landed");
        assert_eq!(row.duration_ms, Some(9_200));
        assert_eq!(row.width, Some(1080));
        assert_eq!(row.height, Some(1920));
    }

    #[tokio::test]
    async fn a_container_this_build_cannot_read_leaves_the_columns_unestablished() {
        // `None` stays fillable by a later build (`record_probe` uses `coalesce`); a zero would let
        // `Platform::validate_duration` pass an unmeasured file.
        //
        // A GIF passes the fetcher's allowlist, so it is stored, but nothing reads its dimensions.
        // A container the allowlist refuses has its own test below.
        let h = Harness::new();
        let id = asset_id(6);
        let url = "https://cdn.example/unknown.gif";
        h.remote_media
            .insert(url, b"GIF89a\x40\x00\x40\x00".to_vec());
        h.store.seed_asset(
            team(),
            AssetSubject {
                id,
                workspace_id: workspace(),
                url: url.to_owned(),
                kind: AssetKind::Video,
                bytes: None,
                storage_key: None,
                source: looptake_db::AssetSource::Import,
            },
        );

        let result = run(&h.context, &probe_job(id))
            .await
            .expect("the probe runs");
        assert_eq!(result["durationMs"], serde_json::Value::Null);
        assert_eq!(result["width"], serde_json::Value::Null);
        // The bytes and the checksum are a property of the octets, so they land regardless.
        assert!(result["bytes"].as_i64().is_some_and(|count| count > 0));
    }

    #[tokio::test]
    async fn a_declared_kind_that_the_octets_contradict_is_corrected() {
        // A caller who said `video` and uploaded a PNG has an asset no deck can draw. The row is
        // the only place that can say so, and it says so from the bytes rather than the extension.
        let h = Harness::new();
        let id = asset_id(2);
        let url = "https://cdn.example/mislabelled.mp4";
        h.remote_media.insert(url, png(64, 64));
        h.store.seed_asset(
            team(),
            AssetSubject {
                id,
                workspace_id: workspace(),
                url: url.to_owned(),
                kind: AssetKind::Video,
                bytes: None,
                storage_key: None,
                source: looptake_db::AssetSource::Import,
            },
        );

        let result = run(&h.context, &probe_job(id))
            .await
            .expect("the probe runs");
        assert_eq!(result["kind"], serde_json::json!("image"));
    }

    #[tokio::test]
    async fn a_source_that_will_not_answer_is_a_skip_rather_than_a_dead_letter() {
        // The asset is usable through its URL; a failed probe costs only the measurements.
        let h = Harness::new();
        let id = asset_id(3);
        h.store.seed_asset(
            team(),
            AssetSubject {
                id,
                workspace_id: workspace(),
                url: "https://cdn.example/gone.png".to_owned(),
                kind: AssetKind::Image,
                bytes: None,
                storage_key: None,
                source: looptake_db::AssetSource::Import,
            },
        );

        let error = run(&h.context, &probe_job(id))
            .await
            .expect_err("nothing to fetch");
        assert!(error.completes_job(), "{error:?}");
    }

    #[tokio::test]
    async fn an_already_measured_asset_is_not_fetched_again() {
        // A reclaimed probe must not re-fetch to write the same numbers.
        let h = Harness::new();
        let id = asset_id(4);
        h.store.seed_asset(
            team(),
            AssetSubject {
                id,
                workspace_id: workspace(),
                url: "https://cdn.example/already.png".to_owned(),
                kind: AssetKind::Image,
                bytes: Some(4_096),
                storage_key: Some(
                    "media/00000000-0000-0000-0000-0000000000a1/00000000-0000-0000-0000-\
0000000000b1/asset/00000000-0000-0000-0000-00000000c004/already.png"
                        .to_owned(),
                ),
                source: looptake_db::AssetSource::Import,
            },
        );

        let error = run(&h.context, &probe_job(id))
            .await
            .expect_err("already measured");
        assert!(error.completes_job(), "{error:?}");
    }

    #[tokio::test]
    async fn the_bytes_land_in_our_bucket_and_the_row_stops_pointing_at_the_customers_server() {
        // "fetches the file, stores it": the object is written and `storage_key` set.
        let h = Harness::new();
        let id = asset_id(7);
        let url = "https://cdn.example/aisle.png";
        h.remote_media.insert(url, png(1080, 1920));
        h.store.seed_asset(
            team(),
            AssetSubject {
                id,
                workspace_id: workspace(),
                url: url.to_owned(),
                kind: AssetKind::Image,
                bytes: None,
                storage_key: None,
                source: looptake_db::AssetSource::Import,
            },
        );

        let result = run(&h.context, &probe_job(id))
            .await
            .expect("the ingest runs");

        let (key, stored_url, expires_at) = h.store.asset_object(id).expect("the row is there");
        let key = key.expect("the row names the object");
        assert_eq!(result["storageKey"], serde_json::json!(key));

        // The object is really there, under a key `StorageKey::parse` accepts — an object whose
        // path this crate cannot parse is one `list_prefix` skips and no sweep can ever remove.
        let parsed = looptake_storage::StorageKey::parse(&key).expect("a key this crate can parse");
        assert_eq!(parsed.kind(), looptake_storage::ObjectKind::Asset);
        assert!(
            h.context.objects.head(&parsed).await.is_ok(),
            "the bytes are in the bucket at {key}"
        );

        // The row points at our object, not the customer's server.
        assert_ne!(stored_url, url, "still the customer's address");
        assert!(stored_url.contains("memory.invalid"), "{stored_url}");
        // No CDN base in this harness, so the URL is a presigned credential and the row has to say
        // when it dies. With a base configured it would be `None` and nothing would re-sign it.
        assert!(expires_at.is_some(), "a credential with no expiry recorded");
        // The credential itself never reaches the job record.
        assert!(
            !result.to_string().contains("memory.invalid"),
            "a presigned URL must not be written into a job result: {result}"
        );
    }

    #[tokio::test]
    async fn the_renderers_local_cache_is_not_where_an_asset_comes_from() {
        // `context.media` is the renderer's local cache, not a fetcher. Bytes there and nowhere
        // else must ingest nothing.
        let h = Harness::new();
        let id = asset_id(8);
        let url = "https://cdn.example/only-in-the-render-cache.png";
        h.media.insert(url, png(64, 64));
        h.store.seed_asset(
            team(),
            AssetSubject {
                id,
                workspace_id: workspace(),
                url: url.to_owned(),
                kind: AssetKind::Image,
                bytes: None,
                storage_key: None,
                source: looptake_db::AssetSource::Import,
            },
        );

        let error = run(&h.context, &probe_job(id))
            .await
            .expect_err("the renderer's cache is not an outbound fetcher");
        assert!(error.completes_job(), "{error:?}");
        assert!(
            h.store
                .asset_probe(id)
                .is_some_and(|probe| probe.bytes.is_none()),
            "nothing was measured"
        );
        assert!(
            h.remote_media.fetched().contains(&url.to_owned()),
            "and the guarded port is the one that was asked"
        );
    }

    #[tokio::test]
    async fn a_format_this_build_will_not_store_leaves_the_customers_url_alone() {
        // `MediaType` allows only what the platforms accept, so an `audio` asset is fetched,
        // refused, and left as `POST /assets` wrote it: a skip with a reason.
        let h = Harness::new();
        let id = asset_id(9);
        let url = "https://cdn.example/voiceover.wav";
        h.remote_media
            .insert(url, b"RIFF\x24\x00\x00\x00WAVEfmt ".to_vec());
        h.store.seed_asset(
            team(),
            AssetSubject {
                id,
                workspace_id: workspace(),
                url: url.to_owned(),
                kind: AssetKind::Audio,
                bytes: None,
                storage_key: None,
                source: looptake_db::AssetSource::Import,
            },
        );

        let error = run(&h.context, &probe_job(id))
            .await
            .expect_err("audio is not a format this build stores");
        assert!(error.completes_job(), "{error:?}");

        let (key, stored_url, expires_at) = h.store.asset_object(id).expect("the row is there");
        assert_eq!(key, None, "no object was written");
        assert_eq!(stored_url, url, "the customer's own address survives");
        assert_eq!(expires_at, None);
    }

    #[tokio::test]
    async fn an_ingest_that_stored_the_object_and_measured_nothing_runs_again() {
        // `record_object` runs before `record_probe`, so a killed worker leaves a key and no
        // numbers. The guard checks both columns; the re-run overwrites the same key.
        let h = Harness::new();
        let id = asset_id(10);
        let url = "https://cdn.example/half-done.png";
        h.remote_media.insert(url, png(720, 1280));
        h.store.seed_asset(
            team(),
            AssetSubject {
                id,
                workspace_id: workspace(),
                url: url.to_owned(),
                kind: AssetKind::Image,
                bytes: None,
                storage_key: Some("media/whatever/asset".to_owned()),
                source: looptake_db::AssetSource::Import,
            },
        );

        let result = run(&h.context, &probe_job(id))
            .await
            .expect("the half-finished ingest runs again");
        assert_eq!(result["width"], serde_json::json!(720));
        assert!(
            h.store
                .asset_probe(id)
                .is_some_and(|probe| probe.bytes.is_some()),
            "the measurement landed on the second run"
        );
    }

    #[tokio::test]
    async fn an_upload_is_measured_from_our_bucket_and_never_fetched() {
        // The URL is ours, so nothing goes through the remote fetcher: it holds nothing here, and
        // the measurement still lands.
        use looptake_storage::ObjectStore as _;

        let h = Harness::new();
        let id = asset_id(11);
        let key = StorageKey::new(
            team(),
            workspace(),
            ObjectKind::Asset,
            id.as_uuid(),
            "aisle.mp4",
        )
        .expect("a key");
        h.context
            .objects
            .put(
                &key,
                Bytes::from(mp4(600, 5_520, 1080, 1920)),
                &PutOptions::for_key(&key),
            )
            .await
            .expect("the browser's upload");
        h.store.seed_asset(
            team(),
            AssetSubject {
                id,
                workspace_id: workspace(),
                url: "https://cdn.looptake.test/aisle.mp4".to_owned(),
                kind: AssetKind::Video,
                bytes: Some(1_024),
                storage_key: Some(key.to_path()),
                source: looptake_db::AssetSource::Upload,
            },
        );

        let result = run(&h.context, &probe_job(id))
            .await
            .expect("the upload is measured");
        assert_eq!(result["durationMs"], serde_json::json!(9_200));
        let probe = h.store.asset_probe(id).expect("the probe landed");
        assert_eq!((probe.width, probe.height), (Some(1080), Some(1920)));
        assert!(probe.checksum.is_some());
    }

    #[test]
    fn a_jpeg_header_is_walked_rather_than_decoded() {
        // SOI, an APP0 segment to walk past, then a SOF0 carrying height then width — in that
        // order, which is the one thing about this format that is easy to get backwards.
        let mut bytes = vec![0xFF, 0xD8];
        bytes.extend_from_slice(&[0xFF, 0xE0, 0x00, 0x04, 0x00, 0x00]);
        bytes.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x0B, 0x08]);
        bytes.extend_from_slice(&1920_u16.to_be_bytes());
        bytes.extend_from_slice(&1080_u16.to_be_bytes());
        // One component, so the declared segment length of 11 is the length this really is: a
        // walker that trusted a length longer than the buffer is the bug the next test is about.
        bytes.extend_from_slice(&[0x01, 0x01, 0x11, 0x00]);
        assert_eq!(image_dimensions(&bytes), Some((1080, 1920)));
    }

    #[test]
    fn a_truncated_header_is_none_rather_than_a_panic() {
        // The length fields are attacker-controlled: a segment claiming 65,535 bytes in a 40-byte
        // file must end the walk rather than index past the end of the buffer.
        assert_eq!(
            image_dimensions(&[0xFF, 0xD8, 0xFF, 0xC0, 0xFF, 0xFF]),
            None
        );
        assert_eq!(image_dimensions(&[0x89, b'P', b'N', b'G']), None);
        assert_eq!(image_dimensions(&[]), None);
    }

    #[test]
    fn the_kind_is_read_from_magic_numbers_and_never_guessed() {
        assert_eq!(detect_kind(&png(1, 1)), Some(AssetKind::Image));
        assert_eq!(detect_kind(b"RIFF\0\0\0\0WEBP"), Some(AssetKind::Image));
        assert_eq!(detect_kind(b"RIFF\0\0\0\0WAVE"), Some(AssetKind::Audio));
        assert_eq!(detect_kind(b"\0\0\0\x18ftypisom"), Some(AssetKind::Video));
        assert_eq!(detect_kind(b"\0\0\0\x18ftypM4A "), Some(AssetKind::Audio));
        // Bytes this build does not recognise leave the caller's declaration alone. Overwriting it
        // with a guess would be worse than trusting them.
        assert_eq!(detect_kind(b"not a media file at all"), None);
    }
}
