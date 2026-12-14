//! What the deletes a customer can reach leave behind in the bucket. "A row removed and an object
//! left" is only visible by listing the bucket.

use looptake_e2e::World;
use looptake_storage::ObjectStore as _;

const RELEASE: &[u8] = b"%PDF-1.7 a signed release, scanned";

/// The consent release outlives the likeness it authorises, and the audit log still names it once
/// the consent row has cascaded away.
#[tokio::test]
async fn deleting_a_presenter_leaves_its_release_in_the_bucket() {
    let world = World::new();
    let account = world.sign_up("owner@northwind.example").await;
    let key = world
        .mint_key(&account.session, &["influencers:write", "influencers:read"])
        .await;
    let workspace = world.default_workspace(&account.session).await;

    let created = world
        .post(
            &key,
            "/api/v1/influencers",
            serde_json::json!({
                "name": "Mara",
                "imageUrl": "https://cdn.looptake.test/mara.jpg",
                "subject": "synthetic",
            }),
        )
        .await;
    assert_eq!(created.status, 201, "{}", created.body());
    let influencer = created.id();

    // ── the compliant path: mint an artefact id, upload the release, attest ──
    let minted = world
        .post(
            &key,
            "/api/v1/influencers/consent-artefacts",
            serde_json::json!({
                "kind": "written_release",
                "filename": "release.pdf",
                "bytes": RELEASE.len(),
            }),
        )
        .await;
    assert_eq!(minted.status, 201, "{}", minted.body());
    let artefact_id: uuid::Uuid = minted.data()["artefactId"]
        .as_str()
        .and_then(|value| value.parse().ok())
        .unwrap_or_else(|| panic!("an artefact id: {}", minted.body()));

    // The bytes landing. This world has no HTTP client for the presigned PUT, so the object is put
    // under the key the endpoint signed, which is what `verify` checks.
    let artefact_key = looptake_storage::StorageKey::new(
        account.team,
        workspace,
        looptake_storage::ObjectKind::ConsentArtefact,
        artefact_id,
        "release.pdf",
    )
    .expect("the key the endpoint signed");
    world
        .objects
        .put(
            &artefact_key,
            axum::body::Bytes::from_static(RELEASE),
            &looptake_storage::PutOptions::for_key(&artefact_key),
        )
        .await
        .expect("put");

    let attested = world
        .post(
            &key,
            &format!("/api/v1/influencers/{influencer}/consent"),
            serde_json::json!({
                "action": "attest",
                "subject": "real_person",
                "subjectName": "Mara Oyelaran",
                "statement": "I hold a signed release from the subject for commercial use.",
                "artefact": {
                    "id": artefact_id,
                    "kind": "written_release",
                    "filename": "release.pdf",
                },
            }),
        )
        .await;
    assert_eq!(attested.status, 200, "{}", attested.body());

    // ── the delete ────────────────────────────────────────────────────────
    let deleted = world
        .delete(&key, &format!("/api/v1/influencers/{influencer}"))
        .await;
    assert_eq!(deleted.status, 200, "{}", deleted.body());
    assert!(
        deleted.data()["consentRecordsDeleted"]
            .as_i64()
            .is_some_and(|count| count >= 1),
        "the evidence row cascaded away: {}",
        deleted.body()
    );

    // The object stays, by design: `RetentionClass::Invoice` refuses deletion, so the release
    // outlives the likeness it authorises.
    assert!(
        world.objects.contains(&artefact_key),
        "the release went with the likeness: {:?}",
        world.objects.paths()
    );
    assert!(
        world.objects.delete(&artefact_key).await.is_err(),
        "and nothing can remove it"
    );

    // And it is still findable: the audit entry the attestation wrote survives the cascade and
    // names the key.
    let history = world
        .get_session(
            &account.session,
            &format!("/api/session/audit/influencer/{influencer}"),
        )
        .await;
    assert_eq!(history.status, 200, "{}", history.body());
    let keys: Vec<String> = history.data()["entries"].as_array().map_or_default(|rows| {
        rows.iter()
            .filter_map(|row| row["metadata"]["artefactKey"].as_str())
            .map(ToOwned::to_owned)
            .collect()
    });
    assert!(
        keys.contains(&artefact_key.to_path()),
        "the surviving evidence is unaddressable: {}",
        history.body()
    );
}

/// Cancelling a post is not a deletion of the media it was going to publish.
#[tokio::test]
async fn cancelling_a_post_leaves_the_content_row_and_its_object_alone() {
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
    world.seed_video("https://cdn.northwind.example/clip.mp4", 30, 1080, 1920);

    let created = world
        .post(
            &key,
            "/api/v1/posts",
            serde_json::json!({
                "videoUrl": "https://cdn.northwind.example/clip.mp4",
                "selectedAccounts": { "vicevox": [tiktok] },
                "caption": "Thirty seconds on reorder points",
                "schedule": "scheduled",
                "scheduledTime": "2026-09-01T09:00:00Z",
                "timezone": "UTC",
            }),
        )
        .await;
    assert_eq!(created.status, 202, "{}", created.body());
    let post = created.data()["id"].as_str().unwrap_or_default().to_owned();

    let ingested = world
        .run_kind(looptake_worker::JobKind::MediaIngest, 2)
        .await;
    assert_eq!(ingested.len(), 1, "{ingested:?}");
    assert_eq!(world.objects.len(), 1, "{:?}", world.objects.paths());

    let read = world.get(&key, &format!("/api/v1/posts/{post}")).await;
    let content = read.data()["contentId"]
        .as_str()
        .unwrap_or_default()
        .to_owned();

    let cancelled = world.delete(&key, &format!("/api/v1/posts/{post}")).await;
    assert_eq!(cancelled.status, 200, "{}", cancelled.body());

    // Many posts may name one content row (`0014_posts.sql` is `on delete set null` with no unique
    // index), so a post going away must not take media with it.
    assert_eq!(
        world.objects.len(),
        1,
        "a cancelled post took its media: {:?}",
        world.objects.paths()
    );
    let row = world.get(&key, &format!("/api/v1/content/{content}")).await;
    assert_eq!(row.status, 200, "{}", row.body());
    assert_eq!(row.data()["renderStatus"], serde_json::json!("ready"));
}
