//! The asset library: a presigned link that ages out, and two rows holding one file.
//!
//! `GET /assets` re-signs expired URLs and writes them back (`refresh_expired_urls`), and
//! `jobs/asset.rs` names objects by asset id, not by bytes. `looptake_storage::MemoryStore` honours
//! presigned expiry (`resolve_presigned`), so this can check whether a link still opens.

use looptake_e2e::{World, mp4};

/// The presigned TTL the ingest signs for and the listing re-signs for: `Ttl::MAX`.
const PRESIGN_HOURS: i64 = 12;

/// Sign up, mint a library key, and hand back both.
async fn library(world: &World) -> (looptake_e2e::Account, String) {
    let account = world.sign_up("owner@northwind.example").await;
    let key = world
        .mint_key(&account.session, &["assets:read", "assets:write"])
        .await;
    (account, key)
}

/// Add one asset by URL and run the ingest that fetches, stores and measures it.
async fn ingest(world: &World, key: &str, url: &str, name: &str) -> String {
    let created = world
        .post(
            key,
            "/api/v1/assets",
            serde_json::json!({ "url": url, "kind": "video", "name": name }),
        )
        .await;
    assert_eq!(created.status, 201, "{}", created.body());
    let id = created.id();

    let reports = world
        .run_kind(looptake_worker::JobKind::AssetProbe, 4)
        .await;
    assert_eq!(
        looptake_e2e::all_settled(&reports),
        Ok(()),
        "the ingest must succeed or this scenario is about a row that was never stored"
    );
    id
}

/// The one row's URL, off the listing the customer reads.
async fn listed_url(world: &World, key: &str, id: &str) -> String {
    let listing = world.get(key, "/api/v1/assets").await;
    assert_eq!(listing.status, 200, "{}", listing.body());
    listing
        .data()
        .as_array()
        .and_then(|rows| {
            rows.iter()
                .find(|row| row["id"] == serde_json::json!(id))
                .and_then(|row| row["url"].as_str())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| panic!("the asset must be in its own library: {}", listing.body()))
}

/// Follow a link exactly as a browser would, and say whether the bucket served it.
fn opens(world: &World, url: &str) -> bool {
    let parsed = url::Url::parse(url).unwrap_or_else(|error| panic!("a URL we minted: {error}"));
    world.objects.resolve_presigned(&parsed).is_ok()
}

#[tokio::test]
async fn a_library_opened_after_its_links_aged_out_serves_links_that_still_work() {
    let world = World::new();
    let (_account, key) = library(&world).await;
    let source = "https://cdn.northwind.example/shelf.mp4";
    world.remote_media.insert(source, mp4(12, 1080, 1920));

    let id = ingest(&world, &key, source, "shelf.mp4").await;

    // ── the day it was uploaded ───────────────────────────────────────────
    let fresh = listed_url(&world, &key, &id).await;
    assert!(
        opens(&world, &fresh),
        "the link the ingest minted must open on the day it was minted: {fresh}"
    );

    // ── the next morning ──────────────────────────────────────────────────
    // Thirteen hours, past the twelve the ingest signed for: the stored URL is now refused.
    world.advance(chrono::TimeDelta::hours(PRESIGN_HOURS + 1));
    assert!(
        !opens(&world, &fresh),
        "the aged URL must be genuinely dead, or this test is not about the state it claims"
    );

    let served = listed_url(&world, &key, &id).await;
    assert_ne!(
        served, fresh,
        "the listing served the same dead credential it stored"
    );
    assert!(
        opens(&world, &served),
        "a customer opening their library got a link that 403s: {served}"
    );

    // ── and the row was written, not only the response ────────────────────
    // A minute later a re-sign would give a different URL, so an unchanged URL proves
    // `refresh_asset_url` wrote the column.
    world.advance(chrono::TimeDelta::minutes(1));
    let again = listed_url(&world, &key, &id).await;
    assert_eq!(
        again, served,
        "the re-signed URL was not written back, so every other reader of this row still holds a \
         dead credential"
    );
    assert!(opens(&world, &again), "{again}");
}

#[tokio::test]
async fn a_row_pointing_at_the_customers_own_address_is_left_alone() {
    // A row whose ingest stored nothing holds the customer's URL and no `url_expires_at`; it must
    // not be re-signed.
    let world = World::new();
    let (_account, key) = library(&world).await;

    // No `remote_media` entry, so the fetch cannot answer and the ingest skips: row created, no
    // object, no expiry — the state `POST /assets` leaves and the worker could not improve on.
    let source = "https://northwind.example/not-there.mp4";
    let created = world
        .post(
            &key,
            "/api/v1/assets",
            serde_json::json!({ "url": source, "kind": "video", "name": "not-there.mp4" }),
        )
        .await;
    assert_eq!(created.status, 201, "{}", created.body());
    let id = created.id();
    let reports = world
        .run_kind(looptake_worker::JobKind::AssetProbe, 4)
        .await;
    assert!(
        reports
            .iter()
            .all(|report| matches!(report.outcome, looptake_worker::JobOutcome::Skipped { .. })),
        "a source that will not answer is a skip, not a failure: {reports:?}"
    );

    world.advance(chrono::TimeDelta::hours(PRESIGN_HOURS + 1));
    assert_eq!(
        listed_url(&world, &key, &id).await,
        source,
        "the listing rewrote an address that was never ours to sign"
    );
}

#[tokio::test]
async fn the_same_file_added_twice_is_two_objects_and_deleting_one_leaves_the_other() {
    // `db::assets::find_by_checksum` is unwired: without reference counts, sharing an object races
    // `DELETE /assets/{id}`. So the same octets are stored twice, and deleting one keeps the other.
    let world = World::new();
    let (_account, key) = library(&world).await;
    let bytes = mp4(12, 1080, 1920);

    let first_url = "https://cdn.northwind.example/shelf.mp4";
    let second_url = "https://cdn.northwind.example/shelf-copy.mp4";
    world.remote_media.insert(first_url, bytes.clone());
    world.remote_media.insert(second_url, bytes);

    let before = world.objects.len();
    let first = ingest(&world, &key, first_url, "shelf.mp4").await;
    let second = ingest(&world, &key, second_url, "shelf-copy.mp4").await;

    assert_eq!(
        world.objects.len() - before,
        2,
        "one object for two rows means one row's delete takes the other's bytes: {:?}",
        world.objects.paths()
    );

    let survivor = listed_url(&world, &key, &second).await;
    assert!(opens(&world, &survivor), "{survivor}");

    let removed = world.delete(&key, &format!("/api/v1/assets/{first}")).await;
    assert_eq!(removed.status, 200, "{}", removed.body());
    assert_eq!(
        removed.data()["objectsRemoved"],
        serde_json::json!(1),
        "the delete must take its own object: {}",
        removed.body()
    );

    assert!(
        opens(&world, &survivor),
        "deleting one copy took the other row's file: {survivor}"
    );
}
