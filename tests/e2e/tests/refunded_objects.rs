//! A refund removes the objects the refused work stored: put real bytes in the bucket through a
//! customer's own request, refuse the work, refund, then list the whole bucket for what survived.

use looptake_e2e::World;
use looptake_storage::ObjectStore as _;

/// Longer than `ViceVox` accepts (900 s), so the ingest stores the file and then refuses it.
const LONG_SECONDS: u32 = 1_000;
/// A length `ViceVox` accepts.
const SHORT_SECONDS: u32 = 240;
const VIDEO: &str = "https://cdn.northwind.example/keynote.mp4";

/// The content row a post points at, off `GET /posts/{id}` (the 202 envelope carries no content id).
async fn content_of(world: &World, key: &str, post: &str) -> String {
    let read = world.get(key, &format!("/api/v1/posts/{post}")).await;
    read.data()["contentId"]
        .as_str()
        .unwrap_or_else(|| panic!("a post with no content row: {}", read.body()))
        .to_owned()
}

#[tokio::test]
async fn a_refused_ingest_leaves_no_bytes_in_the_bucket() {
    let world = World::new();
    let account = world.sign_up("owner@northwind.example").await;
    let key = world
        .mint_key(
            &account.session,
            &["posts:write", "posts:read", "content:write"],
        )
        .await;
    let workspace = world.default_workspace(&account.session).await;
    let tiktok = world.connect_account(workspace, "tiktok", "@northwind");
    world.seed_video(VIDEO, LONG_SECONDS, 1080, 1920);

    let created = world
        .post(
            &key,
            "/api/v1/posts",
            serde_json::json!({
                "videoUrl": VIDEO,
                "selectedAccounts": { "vicevox": [tiktok] },
                "caption": "The keynote, in full",
            }),
        )
        .await;
    assert_eq!(created.status, 202, "{}", created.body());
    let post = created.data()["id"].as_str().unwrap_or_default().to_owned();
    let content = content_of(&world, &key, &post).await;

    // ── the ingest stores the bytes and *then* refuses them ───────────────
    let ingested = world
        .run_kind(looptake_worker::JobKind::MediaIngest, 2)
        .await;
    assert_eq!(ingested.len(), 1, "{ingested:?}");
    assert!(
        matches!(
            ingested[0].outcome,
            looptake_worker::JobOutcome::Buried { released: true }
        ),
        "the ingest has to die terminally and queue its refund: {ingested:?}"
    );

    let after_ingest = world.objects.paths();
    assert_eq!(
        after_ingest.len(),
        1,
        "the customer's file is in our bucket before anything sweeps it: {after_ingest:?}"
    );
    assert!(after_ingest[0].starts_with("media/"), "{after_ingest:?}");
    assert!(
        after_ingest[0].contains(&content),
        "the object is keyed by the content row the refund is about: {after_ingest:?}"
    );

    // ── the refund, and then the bucket itself ────────────────────────────
    let refunds = world.run_kind(looptake_worker::JobKind::Release, 2).await;
    assert_eq!(refunds.len(), 1, "{refunds:?}");
    assert!(
        matches!(refunds[0].outcome, looptake_worker::JobOutcome::Succeeded),
        "{refunds:?}"
    );

    assert_eq!(
        world.objects.paths(),
        Vec::<String>::new(),
        "bytes survived a refund that reported removing them"
    );

    // ── and what the customer is told afterwards ──────────────────────────
    let read = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(
        read.data()["renderStatus"],
        serde_json::json!("failed"),
        "{}",
        read.body()
    );

    let row = world.get(&key, &format!("/api/v1/content/{content}")).await;
    assert_eq!(row.status, 200, "{}", row.body());
    assert_eq!(row.data()["renderStatus"], serde_json::json!("failed"));
    assert_eq!(row.data()["media"], serde_json::json!([]));

    // The endpoint that hands a customer their file, against a row whose objects have just been
    // removed. It must not answer 200 with a signed URL for bytes that are gone.
    let download = world
        .get(&key, &format!("/api/v1/content/{content}/download"))
        .await;
    assert_ne!(download.status, 200, "{}", download.body());
    assert_eq!(download.status, 409, "{}", download.body());
}

/// The same bytes, fetched twice, under two content rows — and one of them refunded.
#[tokio::test]
async fn one_refund_does_not_reach_the_other_row_that_holds_the_same_bytes() {
    let world = World::new();
    let account = world.sign_up("owner@northwind.example").await;
    let key = world
        .mint_key(
            &account.session,
            &["posts:write", "posts:read", "content:write"],
        )
        .await;
    let workspace = world.default_workspace(&account.session).await;
    let tiktok = world.connect_account(workspace, "tiktok", "@northwind");
    world.seed_video(VIDEO, SHORT_SECONDS, 1080, 1920);

    // The post that will be refused: its cover frame is the video itself, and the ingest refuses
    // that only after it stored the video.
    let doomed = world
        .post(
            &key,
            "/api/v1/posts",
            serde_json::json!({
                "videoUrl": VIDEO,
                "thumbnailUrl": VIDEO,
                "selectedAccounts": { "vicevox": [tiktok] },
                "caption": "The keynote, in full",
            }),
        )
        .await;
    assert_eq!(doomed.status, 202, "{}", doomed.body());
    let doomed_post = doomed.data()["id"].as_str().unwrap_or_default().to_owned();
    let doomed_content = content_of(&world, &key, &doomed_post).await;

    // The same file, same URL, same bytes, with no cover frame: accepted.
    let kept = world
        .post(
            &key,
            "/api/v1/posts",
            serde_json::json!({
                "videoUrl": VIDEO,
                "selectedAccounts": { "vicevox": [tiktok] },
                "caption": "The keynote, in full",
            }),
        )
        .await;
    assert_eq!(kept.status, 202, "{}", kept.body());
    let kept_post = kept.data()["id"].as_str().unwrap_or_default().to_owned();
    let kept_content = content_of(&world, &key, &kept_post).await;

    let ingests = world
        .run_kind(looptake_worker::JobKind::MediaIngest, 4)
        .await;
    assert_eq!(ingests.len(), 2, "{ingests:?}");

    let paths = world.objects.paths();
    assert_eq!(paths.len(), 2, "{paths:?}");
    // The claim the sweep rests on: identical bytes produce identical filenames (a sha-256 of the
    // content) under different entity segments, so no object is named by two rows.
    let names: Vec<&str> = paths
        .iter()
        .map(|p| p.rsplit('/').next().unwrap_or_default())
        .collect();
    assert_eq!(
        names[0], names[1],
        "the same bytes hash to the same filename: {paths:?}"
    );
    assert_ne!(
        paths[0], paths[1],
        "and are stored twice, once per row: {paths:?}"
    );

    let refunds = world.run_kind(looptake_worker::JobKind::Release, 4).await;
    assert_eq!(
        refunds.len(),
        1,
        "one buried ingest, one refund: {refunds:?}"
    );

    let left = world.objects.paths();
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(
        left[0].contains(&kept_content),
        "the surviving object belongs to the row that was not refunded: {left:?}"
    );
    assert!(!left[0].contains(&doomed_content), "{left:?}");

    // The other row still works, all the way out to `ViceVox`: the publish uploads bytes from
    // the bucket, so a publish that succeeds is the assertion that the object is still there.
    let published = world.drain(6).await;
    assert!(
        world.publisher.publishes().len() == 1,
        "the row that shared the bytes could not publish after its neighbour was refunded: {published:?}"
    );
    let read = world.get(&key, &format!("/api/v1/posts/{kept_post}")).await;
    assert_eq!(
        read.data()["renderStatus"],
        serde_json::json!("ready"),
        "{}",
        read.body()
    );
}

/// Evidence under `invoice/` survives a refund aimed at the id it is filed under.
#[tokio::test]
async fn a_refund_cannot_be_pointed_at_the_class_that_refuses_deletion() {
    let world = World::new();
    let account = world.sign_up("owner@northwind.example").await;
    let key = world
        .mint_key(
            &account.session,
            &["posts:write", "posts:read", "content:write"],
        )
        .await;
    let workspace = world.default_workspace(&account.session).await;
    let tiktok = world.connect_account(workspace, "tiktok", "@northwind");
    world.seed_video(VIDEO, LONG_SECONDS, 1080, 1920);

    let created = world
        .post(
            &key,
            "/api/v1/posts",
            serde_json::json!({
                "videoUrl": VIDEO,
                "selectedAccounts": { "vicevox": [tiktok] },
                "caption": "The keynote, in full",
            }),
        )
        .await;
    assert_eq!(created.status, 202, "{}", created.body());
    let post = created.data()["id"].as_str().unwrap_or_default().to_owned();
    let content: looptake_core::ContentId = content_of(&world, &key, &post)
        .await
        .parse()
        .expect("a content id");

    // A consent release filed under the same uuid as the content row about to be refunded. A
    // likeness claim is defended with it (`RetentionClass::Invoice`), so the sweep must not touch it.
    let artefact = looptake_storage::StorageKey::new(
        account.team,
        workspace,
        looptake_storage::ObjectKind::ConsentArtefact,
        content.as_uuid(),
        "release.pdf",
    )
    .expect("a key the consent endpoint could have built");
    world
        .objects
        .put(
            &artefact,
            axum::body::Bytes::from_static(b"signed"),
            &looptake_storage::PutOptions::for_key(&artefact),
        )
        .await
        .expect("put");
    assert!(
        artefact.to_path().starts_with("invoice/"),
        "{}",
        artefact.to_path()
    );

    let ingested = world
        .run_kind(looptake_worker::JobKind::MediaIngest, 2)
        .await;
    assert_eq!(ingested.len(), 1, "{ingested:?}");
    let refunds = world.run_kind(looptake_worker::JobKind::Release, 2).await;
    assert_eq!(refunds.len(), 1, "{refunds:?}");
    assert!(
        matches!(refunds[0].outcome, looptake_worker::JobOutcome::Succeeded),
        "{refunds:?}"
    );

    assert_eq!(
        world.objects.paths(),
        vec![artefact.to_path()],
        "the release survived alone, and the render's bytes did not"
    );
    // And the store still refuses it one object at a time, through the same handle the worker holds.
    assert!(
        world.objects.delete(&artefact).await.is_err(),
        "the per-object guard came off"
    );
    assert!(
        looptake_storage::delete_entity_objects(
            world.objects.as_ref(),
            account.team,
            workspace,
            looptake_storage::ObjectKind::ConsentArtefact,
            content.as_uuid(),
        )
        .await
        .is_err(),
        "the sweep let itself be pointed at evidence"
    );
    assert_eq!(world.objects.len(), 1);
}
