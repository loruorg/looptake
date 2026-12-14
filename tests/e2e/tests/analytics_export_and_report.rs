//! The analytics export and the shareable report, reached the way a customer reaches them: publish,
//! poll, take the file, mint the link, open it with no account, revoke it, and find it gone.

use looptake_e2e::{World, all_settled};

const VIEWS: i64 = 4_820;
const LIKES: i64 = 311;

/// A post published to a TikTok `ViceVox` account, whose numbers have come back.
async fn with_numbers(world: &World) -> (String, looptake_e2e::Account) {
    let account = world.sign_up("owner@northwind.example").await;
    let key = world
        .mint_key(
            &account.session,
            &["posts:write", "posts:read", "analytics:read"],
        )
        .await;
    let workspace = world.default_workspace(&account.session).await;
    let tiktok = world.connect_account(workspace, "tiktok", "@northwind");

    world.seed_video("https://cdn.looptake.test/final.mp4", 12, 1080, 1920);
    let created = world
        .post(
            &key,
            "/api/v1/posts",
            serde_json::json!({
                "videoUrl": "https://cdn.looptake.test/final.mp4",
                "selectedAccounts": { "vicevox": [tiktok] },
                "caption": "The maths nobody runs before they run out.",
            }),
        )
        .await;
    assert_eq!(created.status, 202, "{}", created.body());
    let post = looptake_e2e::post_id(&created);

    assert_eq!(
        all_settled(
            &world
                .run_kind(looptake_worker::JobKind::MediaIngest, 2)
                .await
        ),
        Ok(())
    );
    assert_eq!(
        all_settled(&world.run_kind(looptake_worker::JobKind::Publish, 4).await),
        Ok(())
    );

    for row in world.store.target_rows(post) {
        // The poller asks `ViceVox` about the post's URL.
        if let Some(url) = row.post_url {
            world.publisher.set_insights(
                &url,
                looptake_providers::Insights {
                    views: Some(VIEWS),
                    likes: Some(LIKES),
                    comments: Some(24),
                    shares: Some(61),
                    saves: Some(88),
                    fetched_at: world.now(),
                },
            );
        }
    }

    world
        .context
        .queue
        .enqueue(
            Some(account.team),
            &looptake_db::jobs::NewJob {
                id: looptake_core::JobId::from_uuid(world.context.uuid()),
                workspace_id: None,
                kind: "analytics.poll".to_owned(),
                payload: serde_json::json!({ "reschedule": false }),
                run_at: None,
                priority: None,
                max_attempts: None,
                dedupe_key: None,
            },
        )
        .await
        .unwrap_or_else(|error| panic!("the queue must accept this job: {error}"));
    assert_eq!(
        all_settled(&world.run_kind(looptake_worker::JobKind::Analytics, 2).await),
        Ok(())
    );

    (key, account)
}

#[tokio::test]
async fn the_export_hands_back_a_csv_the_table_agrees_with() {
    let world = World::new();
    let (key, _account) = with_numbers(&world).await;

    let export = world.get(&key, "/api/v1/analytics/export").await;
    assert_eq!(export.status, 200, "{}", export.text());
    assert_eq!(
        export.header("content-type").as_deref(),
        Some("text/csv; charset=utf-8"),
        "a browser has to know what it has"
    );
    assert!(
        export
            .header("content-disposition")
            .is_some_and(|value| value.starts_with("attachment; filename=\"looptake-analytics-")),
        "{:?}",
        export.header("content-disposition")
    );

    let lines: Vec<&str> = export.text().lines().collect();
    assert!(
        export.text().starts_with('\u{feff}'),
        "the byte-order mark Excel needs is missing"
    );
    // Every field is quoted and the file opens with a BOM (see `apps/api/src/csv.rs`). Stripped
    // here so this asserts the column list, not the writer's rules.
    let header = lines[0].trim_start_matches('\u{feff}').replace('"', "");
    assert_eq!(
        header,
        "postId,platform,publishedAt,format,angle,caption,views,likes,comments,shares,saves,clicks"
    );
    assert_eq!(lines.len(), 2, "one published target, one row: {lines:?}");
    // The account's network, not `vicevox`.
    assert!(lines[1].contains("\"tiktok\""), "{}", lines[1]);
    assert!(
        lines[1].contains(&VIEWS.to_string()) && lines[1].contains(&LIKES.to_string()),
        "the file carries the numbers the table shows: {}",
        lines[1]
    );

    // The screen sends the table's own filters. A filter that selected nothing must produce a file
    // with a header and no rows rather than every row.
    let filtered = world
        .get(&key, "/api/v1/analytics/export?from=2026-09-01")
        .await;
    assert_eq!(filtered.status, 200, "{}", filtered.text());
    assert_eq!(
        filtered.text().lines().count(),
        1,
        "the export ignored its filter: {}",
        filtered.text()
    );
}

#[tokio::test]
async fn a_shared_report_opens_for_a_stranger_and_stops_when_it_is_revoked() {
    let world = World::new();
    let (key, _account) = with_numbers(&world).await;

    let minted = world
        .post(
            &key,
            "/api/v1/analytics/reports",
            serde_json::json!({
                "recipientLabel": "Priya at Halberd Media",
                "window": "28d",
                "expiresInDays": 14,
            }),
        )
        .await;
    assert_eq!(minted.status, 201, "{}", minted.body());
    let id = minted.id();
    let url = minted.data()["url"]
        .as_str()
        .unwrap_or_else(|| panic!("a url: {}", minted.body()))
        .to_owned();
    let token = url.rsplit_once("/report/").map_or_else(
        || panic!("a report url: {url}"),
        |(_, token)| token.to_owned(),
    );

    // Somebody with no account. The cookie is deliberately nonsense: this page is the one surface
    // in the product a stranger is meant to open.
    let seen = world
        .get_session("not-a-session", &format!("/api/session/report/{token}"))
        .await;
    assert_eq!(seen.status, 200, "{}", seen.body());
    assert_eq!(
        seen.data()["totals"]["views"],
        serde_json::json!(VIEWS),
        "{}",
        seen.body()
    );
    assert_eq!(seen.data()["window"], serde_json::json!("28d"));

    // ── revoked ───────────────────────────────────────────────────────────
    let revoked = world
        .delete(&key, &format!("/api/v1/analytics/reports/{id}"))
        .await;
    assert_eq!(revoked.status, 200, "{}", revoked.body());
    assert!(
        revoked.data()["revokedAt"].is_string(),
        "{}",
        revoked.body()
    );

    let after = world
        .get_session("not-a-session", &format!("/api/session/report/{token}"))
        .await;
    assert_eq!(
        after.status,
        404,
        "the copy already in somebody's inbox still answers: {}",
        after.body()
    );
}

/// The three numbers `api-spec.ts` and the screen both publish for `expiresInDays`.
#[tokio::test]
async fn the_published_bounds_on_a_report_link_are_the_ones_the_handler_applies() {
    let world = World::new();
    let (key, _account) = with_numbers(&world).await;

    for days in [0, 31] {
        let refused = world
            .post(
                &key,
                "/api/v1/analytics/reports",
                serde_json::json!({ "recipientLabel": "Priya", "expiresInDays": days }),
            )
            .await;
        assert_eq!(refused.status, 400, "{days} days: {}", refused.body());
    }
    for days in [1, 30] {
        let accepted = world
            .post(
                &key,
                "/api/v1/analytics/reports",
                serde_json::json!({ "recipientLabel": "Priya", "expiresInDays": days }),
            )
            .await;
        assert_eq!(accepted.status, 201, "{days} days: {}", accepted.body());
    }

    // The default, shown as the pre-filled value. The instant is taken before the request, because
    // this world's clock moves whenever a job sleeps.
    let minted_at = world.now();
    let defaulted = world
        .post(
            &key,
            "/api/v1/analytics/reports",
            serde_json::json!({ "recipientLabel": "Priya" }),
        )
        .await;
    assert_eq!(defaulted.status, 201, "{}", defaulted.body());
    let expires: chrono::DateTime<chrono::Utc> = defaulted.data()["expiresAt"]
        .as_str()
        .and_then(|value| value.parse().ok())
        .unwrap_or_else(|| panic!("an expiry: {}", defaulted.body()));
    // Seconds rather than days: `view::stamp` prints whole seconds, so an expiry can come back up
    // to a second early and `num_days` would floor it to six.
    let seconds = (expires - minted_at).num_seconds();
    assert!(
        (7 * 86_400 - 1..=7 * 86_400).contains(&seconds),
        "the default link life is not the seven days the screen and the registry publish: \
         {seconds} seconds"
    );
}
