//! The two promises `/api/v1` makes to every script written against it.
//!
//! Scopes: a narrow key cannot do the wide thing, and is refused with `403`, not `404`.
//! Idempotency: a retried `POST /posts` replays the first answer; a reused key with a different
//! body is refused. `apps/api` tests the layer; this checks the database and queue afterwards
//! (one row, one job; nothing left by a `403`).

use looptake_e2e::{World, post_id};

/// Sign up and connect one account, returning the session and the workspace.
async fn tenant(world: &World) -> (looptake_e2e::Account, String, looptake_core::AccountId) {
    let account = world.sign_up("owner@northwind.example").await;
    let full = world
        .mint_key(
            &account.session,
            &["posts:write", "posts:read", "workspaces:read"],
        )
        .await;
    let workspace = world.default_workspace(&account.session).await;
    let tiktok = world.connect_account(workspace, "tiktok", "@northwind");
    (account, full, tiktok)
}

/// A body that would create a post if the caller were allowed to.
fn body(account: looptake_core::AccountId) -> serde_json::Value {
    serde_json::json!({
        "videoUrl": "https://cdn.looptake.test/final.mp4",
        "selectedAccounts": { "vicevox": [account] },
        "caption": "The maths nobody runs before they run out.",
    })
}

#[tokio::test]
async fn a_key_without_posts_write_is_refused_and_writes_nothing() {
    let world = World::new();
    let (account, _full, tiktok) = tenant(&world).await;

    // Everything a reporting integration needs and nothing that publishes.
    let read_only = world
        .mint_key(&account.session, &["posts:read", "analytics:read"])
        .await;

    let refused = world.post(&read_only, "/api/v1/posts", body(tiktok)).await;
    assert_eq!(refused.status, 403, "{}", refused.body());
    assert_eq!(refused.error_type().as_deref(), Some("forbidden_scope"));

    // 403, not 404: the object exists and the caller may not act on it.
    assert!(
        world.store.post_rows().is_empty(),
        "a refused request created a post anyway"
    );
    assert!(
        world
            .bridge
            .queued()
            .iter()
            // Only what sign-up queues: the brand crawl, the first renewal and its two mails. Named
            // explicitly, so anything else on the queue fails the assertion.
            .all(|job| {
                job.kind == "brand.analyze" || job.kind == "usage.period"
                    // The sign-up's verification email.
                    || job.kind == "email.send"
                    // The mail to a new account that makes nothing in its first days.
                    || (job.kind == "email.notify" && job.payload["event"] == "first_video")
            }),
        "a refused request queued work anyway: {:?}",
        world.bridge.queued()
    );

    // The same key can still read, which is the point of narrowing it.
    assert_eq!(world.get(&read_only, "/api/v1/posts").await.status, 200);
}

#[tokio::test]
async fn the_scope_check_runs_before_the_lookup() {
    // A key without the scope is refused for a missing id too, or status codes would reveal which
    // ids exist.
    let world = World::new();
    let (account, _full, _tiktok) = tenant(&world).await;
    let read_only = world.mint_key(&account.session, &["posts:read"]).await;

    let missing = looptake_core::PostId::generate(world.entropy.as_ref());
    let refused = world
        .delete(&read_only, &format!("/api/v1/posts/{missing}"))
        .await;
    assert_eq!(refused.status, 403, "{}", refused.body());
    assert_eq!(refused.error_type().as_deref(), Some("forbidden_scope"));
}

#[tokio::test]
async fn the_same_key_and_body_replays_and_leaves_one_post_and_one_job() {
    let world = World::new();
    let (_account, key, tiktok) = tenant(&world).await;
    let idempotency_key = "post-key-1";

    world.seed_video("https://cdn.looptake.test/final.mp4", 12, 1080, 1920);
    let first = world
        .post_idempotent(&key, "/api/v1/posts", body(tiktok), idempotency_key)
        .await;
    assert_eq!(first.status, 202, "{}", first.body());
    let post = post_id(&first);

    let replay = world
        .post_idempotent(&key, "/api/v1/posts", body(tiktok), idempotency_key)
        .await;
    assert_eq!(replay.status, 202);
    assert_eq!(replay.header("idempotent-replay").as_deref(), Some("true"));
    assert_eq!(
        replay.data(),
        first.data(),
        "a replay returns the stored response, byte for byte"
    );

    // One row, one fetch, one video. The ingest is deduplicated on the content row, so a replay
    // does not transfer the file twice.
    assert_eq!(
        world.store.post_rows().len(),
        1,
        "a replay made a second post"
    );
    assert_eq!(
        world
            .bridge
            .queued()
            .iter()
            .filter(|job| job.kind == "media.ingest")
            .count(),
        1,
        "a replay queued a second fetch"
    );

    world
        .run_kind(looptake_worker::JobKind::MediaIngest, 4)
        .await;
    assert_eq!(
        world
            .bridge
            .queued()
            .iter()
            .filter(|job| job.kind == "post.publish")
            .count(),
        1,
        "the ingest queued more than one publisher"
    );
    world.run_kind(looptake_worker::JobKind::Publish, 4).await;
    assert_eq!(world.publisher.publish_count(), 1);
    assert_eq!(
        world
            .get(&key, &format!("/api/v1/posts/{post}"))
            .await
            .data()["status"],
        serde_json::json!("posted")
    );
}

#[tokio::test]
async fn the_same_key_with_a_different_body_is_a_conflict() {
    // The alternative is answering one request with another request's result, which is worse than
    // refusing: the caller believes their second post is scheduled and it is not.
    let world = World::new();
    let (_account, key, tiktok) = tenant(&world).await;
    let idempotency_key = "post-key-2";

    assert_eq!(
        world
            .post_idempotent(&key, "/api/v1/posts", body(tiktok), idempotency_key)
            .await
            .status,
        202
    );

    let mut different = body(tiktok);
    different["caption"] = serde_json::json!("A different caption entirely.");
    let conflict = world
        .post_idempotent(&key, "/api/v1/posts", different, idempotency_key)
        .await;

    assert_eq!(conflict.status, 409, "{}", conflict.body());
    assert_eq!(conflict.error_type().as_deref(), Some("conflict"));
    assert_eq!(
        world.store.post_rows().len(),
        1,
        "a mismatched key created a post anyway"
    );
}

#[tokio::test]
async fn a_failed_request_hands_its_key_back_so_the_retry_is_a_fresh_attempt() {
    // Without this a request that 400s holds its key for the whole replay window, and the client's
    // retry — the correct thing for them to do — is answered with `in flight` for a day.
    let world = World::new();
    let (_account, key, tiktok) = tenant(&world).await;
    let idempotency_key = "post-key-3";

    let bad = world
        .post_idempotent(
            &key,
            "/api/v1/posts",
            serde_json::json!({ "selectedAccounts": { "vicevox": [tiktok] } }),
            idempotency_key,
        )
        .await;
    assert_eq!(bad.status, 400, "{}", bad.body());

    let retry = world
        .post_idempotent(&key, "/api/v1/posts", body(tiktok), idempotency_key)
        .await;
    assert_eq!(retry.status, 202, "{}", retry.body());
}

#[tokio::test]
async fn another_tenants_ids_are_not_found_rather_than_forbidden() {
    // A row in another team looks the same as a missing row; a `403` would confirm the id is real.
    let world = World::new();
    let (_account, key, tiktok) = tenant(&world).await;
    let first = world
        .post_idempotent(&key, "/api/v1/posts", body(tiktok), "post-key-4")
        .await;
    let theirs = post_id(&first);

    let stranger = world.sign_up("someone@elsewhere.example").await;
    let their_key = world
        .mint_key(&stranger.session, &["posts:read", "posts:write"])
        .await;

    let read = world
        .get(&their_key, &format!("/api/v1/posts/{theirs}"))
        .await;
    assert_eq!(read.status, 404, "{}", read.body());
    assert_eq!(read.error_type().as_deref(), Some("not_found"));

    // And they cannot publish to an account they do not own either.
    let stolen = world.post(&their_key, "/api/v1/posts", body(tiktok)).await;
    assert_eq!(stolen.status, 404, "{}", stolen.body());
}
