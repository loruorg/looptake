//! A customer registers an endpoint, publishes a post, and their server receives a signed event.
//!
//! Proves across crates: the secret `POST /webhooks` returned once is the key deliveries are
//! signed with; a real publish causes the event; and `GET /webhooks` shows the outcome the worker
//! wrote, including why a delivery failed.

use looptake_e2e::{World, all_settled};

/// Everything up to "a post is about to publish", with an endpoint subscribed to both post events.
///
/// Returns the API key, the endpoint's id and the signing secret as the customer received it.
async fn subscribed(world: &World) -> (String, String, String) {
    let account = world.sign_up("owner@northwind.example").await;
    let key = world
        .mint_key(
            &account.session,
            &["posts:write", "posts:read", "webhooks:write"],
        )
        .await;
    let workspace = world.default_workspace(&account.session).await;
    let tiktok = world.connect_account(workspace, "tiktok", "@northwind");

    let subscription = world
        .post(
            &key,
            "/api/v1/webhooks",
            serde_json::json!({
                "url": "https://northwind.example/hooks/looptake",
                "events": ["post.published", "post.failed"],
            }),
        )
        .await;
    assert_eq!(subscription.status, 201, "{}", subscription.body());
    let endpoint = subscription.id();
    let secret = subscription.data()["secret"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    assert!(
        secret.starts_with("whsec_"),
        "the create is the one response that carries the secret: {}",
        subscription.body()
    );

    world.seed_video("https://cdn.looptake.test/final.mp4", 12, 1080, 1920);
    let created = world
        .post(
            &key,
            "/api/v1/posts",
            serde_json::json!({
                "videoUrl": "https://cdn.looptake.test/final.mp4",
                "selectedAccounts": { "vicevox": [tiktok] },
                "caption": "One stockout costs more than a year of forecasting",
            }),
        )
        .await;
    assert_eq!(created.status, 202, "{}", created.body());
    assert_eq!(
        all_settled(
            &world
                .run_kind(looptake_worker::JobKind::MediaIngest, 2)
                .await
        ),
        Ok(())
    );
    (key, endpoint, secret)
}

/// Run the publish, then everything it caused.
async fn publish_and_deliver(world: &World) {
    assert_eq!(
        all_settled(&world.run_kind(looptake_worker::JobKind::Publish, 2).await),
        Ok(())
    );
    // Two hops: the dispatch that resolves the subscriptions, then one attempt per endpoint.
    world
        .run_kind(looptake_worker::JobKind::WebhookDeliver, 6)
        .await;
}

#[tokio::test]
async fn a_published_post_reaches_the_customers_endpoint_signed_with_the_secret_they_were_given() {
    let world = World::new();
    let (_key, _endpoint, secret) = subscribed(&world).await;

    publish_and_deliver(&world).await;

    assert_eq!(world.publisher.publish_count(), 1);
    let sent = world.webhook_sender.sent();
    assert_eq!(sent.len(), 1, "one endpoint, one delivery: {sent:?}");
    let delivery = &sent[0];
    assert_eq!(delivery.url, "https://northwind.example/hooks/looptake");

    // The event, as a receiver routes it.
    assert_eq!(
        delivery.headers.get(looptake_providers::EVENT_HEADER),
        Some(&"post.published".to_owned())
    );
    assert!(
        delivery
            .headers
            .contains_key(looptake_providers::DELIVERY_HEADER),
        "the idempotency key a receiver deduplicates on is missing"
    );
    let body: serde_json::Value =
        serde_json::from_str(&delivery.body).expect("the body is the JSON we published");
    assert_eq!(body["event"], serde_json::json!("post.published"));
    assert!(body["data"]["postId"].is_string(), "{body}");
    assert_eq!(body["data"]["status"], serde_json::json!("posted"));

    // The assertion this whole file exists for: the customer's own verification, done exactly as
    // `/developers/docs/webhooks` describes it, against the secret the create returned.
    let header = delivery
        .headers
        .get(looptake_providers::SIGNATURE_HEADER)
        .expect("every delivery is signed");
    let (timestamp, mac) = header
        .split_once(',')
        .and_then(|(t, v)| Some((t.strip_prefix("t=")?, v.strip_prefix("v1=")?)))
        .expect("t=<unix>,v1=<hex>");
    let timestamp: i64 = timestamp.parse().expect("a unix timestamp");
    assert_eq!(
        mac,
        looptake_providers::mac_hex(&secret, timestamp, &delivery.body),
        "the delivery is signed with a key the customer does not have"
    );
    // And the timestamp is inside the signed message, so a captured delivery cannot be replayed
    // with a fresh `t` bolted on.
    assert_ne!(
        mac,
        looptake_providers::mac_hex(&secret, timestamp + 300, &delivery.body)
    );
}

#[tokio::test]
async fn the_customer_can_read_the_outcome_of_their_deliveries() {
    let world = World::new();
    let (key, _endpoint, _secret) = subscribed(&world).await;

    publish_and_deliver(&world).await;

    let listed = world.get(&key, "/api/v1/webhooks").await;
    let endpoint = &listed.data()[0];
    let delivery = &endpoint["deliveries"][0];
    assert_eq!(delivery["event"], serde_json::json!("post.published"));
    assert_eq!(delivery["status"], serde_json::json!("delivered"));
    assert_eq!(delivery["responseStatus"], serde_json::json!(200));
    assert_eq!(delivery["attempts"], serde_json::json!(1));
    assert_eq!(
        delivery["attemptLog"].as_array().map(Vec::len),
        Some(1),
        "{delivery}"
    );
    assert_eq!(endpoint["failureCount"], serde_json::json!(0));
    assert_eq!(endpoint["status"], serde_json::json!("active"));
    assert!(
        !listed.body().to_string().contains("whsec_"),
        "the signing secret must not be readable from a listing"
    );
}

#[tokio::test]
async fn an_endpoint_that_refuses_the_payload_is_recorded_and_not_retried() {
    // A 4xx other than 429 is the endpoint looking at the bytes and saying no. Retrying sends the
    // same bytes to the same refusal, six times, and fills the customer's log with it.
    let world = World::new();
    let (key, _endpoint, _secret) = subscribed(&world).await;
    world
        .webhook_sender
        .push_response(422, "we do not accept this event shape");

    publish_and_deliver(&world).await;

    assert_eq!(
        world.webhook_sender.count(),
        1,
        "a refused payload was sent again"
    );
    let listed = world.get(&key, "/api/v1/webhooks").await;
    let delivery = &listed.data()[0]["deliveries"][0];
    assert_eq!(delivery["status"], serde_json::json!("failed"));
    assert_eq!(delivery["responseStatus"], serde_json::json!(422));
    assert!(
        delivery["error"]
            .as_str()
            .is_some_and(|error| error.contains("422")),
        "the customer has to be able to see what their own server said: {delivery}"
    );
}

#[tokio::test]
async fn a_5xx_comes_back_and_the_second_attempt_succeeds() {
    // The delivery that eventually succeeded still records the 503, showing a flapping endpoint.
    let world = World::new();
    let (key, _endpoint, _secret) = subscribed(&world).await;
    world.webhook_sender.push_response(503, "upstream down");

    publish_and_deliver(&world).await;
    // The first attempt failed and re-queued itself for later; move to it.
    world.advance(chrono::TimeDelta::minutes(5));
    world
        .run_kind(looptake_worker::JobKind::WebhookDeliver, 4)
        .await;

    assert_eq!(world.webhook_sender.count(), 2, "the 503 was not retried");
    let listed = world.get(&key, "/api/v1/webhooks").await;
    let delivery = &listed.data()[0]["deliveries"][0];
    assert_eq!(delivery["status"], serde_json::json!("delivered"));
    assert_eq!(delivery["attempts"], serde_json::json!(2));
    let log = delivery["attemptLog"].as_array().expect("a log");
    assert_eq!(log.len(), 2, "{delivery}");
    assert_eq!(log[0]["status"], serde_json::json!(503));
    assert_eq!(log[1]["status"], serde_json::json!(200));
}

#[tokio::test]
async fn an_endpoint_we_disabled_can_be_switched_back_on_and_receives_again() {
    // A disabled endpoint gets no deliveries, so only `PATCH /webhooks/{id}` can re-enable it
    // without a new secret. Shows the worker disabling it and then delivering again after the
    // customer re-enables it.
    let world = World::new();
    let account = world.sign_up("owner@northwind.example").await;
    let key = world
        .mint_key(
            &account.session,
            &["posts:write", "posts:read", "webhooks:write"],
        )
        .await;
    let workspace = world.default_workspace(&account.session).await;
    let tiktok = world.connect_account(workspace, "tiktok", "@northwind");
    world.seed_video("https://cdn.looptake.test/final.mp4", 12, 1080, 1920);

    let subscription = world
        .post(
            &key,
            "/api/v1/webhooks",
            serde_json::json!({
                "url": "https://northwind.example/hooks/looptake",
                "events": ["post.published"],
            }),
        )
        .await;
    assert_eq!(subscription.status, 201, "{}", subscription.body());
    let endpoint = subscription.id();

    // One publish, one delivery, one refusal. A 4xx is terminal, so each round is exactly one
    // consecutive failure and the streak is the number of rounds.
    let publish_once = async |caption: &str| {
        let created = world
            .post(
                &key,
                "/api/v1/posts",
                serde_json::json!({
                    "videoUrl": "https://cdn.looptake.test/final.mp4",
                    "selectedAccounts": { "vicevox": [tiktok] },
                    "caption": caption,
                }),
            )
            .await;
        assert_eq!(created.status, 202, "{}", created.body());
        world
            .run_kind(looptake_worker::JobKind::MediaIngest, 2)
            .await;
        world.run_kind(looptake_worker::JobKind::Publish, 2).await;
        world
            .run_kind(looptake_worker::JobKind::WebhookDeliver, 6)
            .await;
    };

    for round in 0..looptake_db::webhooks::FAILURE_LIMIT {
        world
            .webhook_sender
            .push_response(422, "we do not accept this event shape");
        publish_once(&format!("Refused round {round}")).await;
    }

    let listed = world.get(&key, "/api/v1/webhooks").await;
    let before = &listed.data()[0];
    assert_eq!(
        before["status"],
        serde_json::json!("disabled"),
        "the worker did not give up, so there is nothing to switch back on: {}",
        listed.body()
    );
    assert_eq!(
        before["failureCount"],
        serde_json::json!(looptake_db::webhooks::FAILURE_LIMIT)
    );
    assert!(before["disabledReason"].is_string(), "{}", listed.body());

    // And it really is receiving nothing: another publish sends no delivery at all, which is why
    // the endpoint can never succeed its own way out.
    let sent_before = world.webhook_sender.count();
    publish_once("Into the void").await;
    assert_eq!(
        world.webhook_sender.count(),
        sent_before,
        "a disabled endpoint was delivered to"
    );

    // The customer fixes their server and switches the endpoint back on.
    let resumed = world
        .patch(
            &key,
            &format!("/api/v1/webhooks/{endpoint}"),
            serde_json::json!({ "active": true }),
        )
        .await;
    assert_eq!(resumed.status, 200, "{}", resumed.body());
    assert_eq!(resumed.data()["status"], serde_json::json!("active"));
    assert_eq!(resumed.data()["failureCount"], serde_json::json!(0));
    assert_eq!(resumed.data()["disabledReason"], serde_json::json!(null));

    // The assertion only this file can make: the *worker* now delivers to it again.
    publish_once("Back in service").await;
    assert_eq!(
        world.webhook_sender.count(),
        sent_before + 1,
        "the endpoint answered 200 to the API and is still receiving nothing"
    );
    let after = world.get(&key, "/api/v1/webhooks").await;
    assert_eq!(after.data()[0]["status"], serde_json::json!("active"));
    assert_eq!(
        after.data()[0]["deliveries"][0]["status"],
        serde_json::json!("delivered"),
        "{}",
        after.body()
    );
    // The subscription is the one that was created: same id, so the secret the customer holds is
    // still the key their deliveries are signed with and the history is still theirs to read.
    assert_eq!(after.data()[0]["id"].as_str(), Some(endpoint.as_str()));
}

#[tokio::test]
async fn a_team_with_no_subscription_queues_nothing_a_customer_pays_for() {
    // The overwhelmingly common case. Publishing must not become more expensive because a feature
    // nobody on this team uses exists — one indexed read, no delivery rows, no attempt jobs.
    let world = World::new();
    let account = world.sign_up("quiet@northwind.example").await;
    let key = world
        .mint_key(&account.session, &["posts:write", "webhooks:write"])
        .await;
    let workspace = world.default_workspace(&account.session).await;
    let tiktok = world.connect_account(workspace, "tiktok", "@quiet");
    world.seed_video("https://cdn.looptake.test/final.mp4", 12, 1080, 1920);
    world
        .post(
            &key,
            "/api/v1/posts",
            serde_json::json!({
                "videoUrl": "https://cdn.looptake.test/final.mp4",
                "selectedAccounts": { "vicevox": [tiktok] },
                "caption": "No endpoint is listening",
            }),
        )
        .await;
    world
        .run_kind(looptake_worker::JobKind::MediaIngest, 2)
        .await;

    publish_and_deliver(&world).await;

    assert_eq!(world.publisher.publish_count(), 1);
    assert_eq!(world.webhook_sender.count(), 0);
}
