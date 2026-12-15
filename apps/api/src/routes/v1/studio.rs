//! The content studio: fourteen render endpoints, one per Studio format.
//!
//! The fourteen differ only in required body fields, so the variation is data ([`Kind`]) and the
//! handler is one function: the scope, 202, flat reservation, idempotency and job cannot
//! differ between them. A test checks the table against every Studio format.

use axum::Router;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::post;
use looptake_core::{ContentId, Format, UsageKind};
use looptake_db::content::StudioKind;

use crate::envelope::accepted;
use crate::error::ApiError;
use crate::extract::{Auth, Body, Paid};
use crate::idempotency::{Claim, claim, enveloped};
use crate::routes::common;
use crate::state::AppState;
use crate::store::{Reservation, StudioReservation};

/// One studio endpoint's identity: its format, its storage kind and what it demands.
///
/// No `slug` field: the path segment is `StudioKind::as_str`, which is also the stored value.
#[derive(Debug, Clone, Copy)]
pub struct Kind {
    pub format: Format,
    pub studio: StudioKind,
    /// Body fields that must be present and non-empty. A missing one is named in the error.
    pub required: &'static [&'static str],
    /// Required fields that must additionally be absolute http(s) URLs.
    pub urls: &'static [&'static str],
}

impl Kind {
    /// The path segment under `/content`, read off the storage kind rather than restated.
    #[must_use]
    pub const fn slug(&self) -> &'static str {
        self.studio.as_str()
    }
}

/// The fourteen, in the order `api-spec.ts` declares them.
pub const KINDS: &[Kind] = &[
    Kind {
        format: Format::CharacterSwap,
        studio: StudioKind::CharacterSwap,
        required: &["videoUrl", "characterImageUrl"],
        urls: &["videoUrl", "characterImageUrl"],
    },
    Kind {
        format: Format::GreenScreenMobile,
        studio: StudioKind::GreenScreenMobile,
        required: &["appScreenshot", "presenterImage", "script"],
        urls: &["appScreenshot", "presenterImage"],
    },
    Kind {
        format: Format::CloneVideo,
        studio: StudioKind::CloneVideo,
        required: &["imageUrl", "videoUrl"],
        urls: &["imageUrl", "videoUrl"],
    },
    Kind {
        format: Format::TalkingHead,
        studio: StudioKind::TalkingHead,
        required: &["script"],
        urls: &[],
    },
    Kind {
        format: Format::GreenScreen,
        studio: StudioKind::TalkingHeadGreenScreen,
        required: &["script", "avatarImageUrl", "demoVideoUrl"],
        urls: &["avatarImageUrl", "demoVideoUrl"],
    },
    Kind {
        format: Format::Interview,
        studio: StudioKind::Interview,
        required: &["script"],
        urls: &[],
    },
    Kind {
        format: Format::ProductSpokesperson,
        studio: StudioKind::ProductSpokesperson,
        required: &["script"],
        urls: &[],
    },
    Kind {
        format: Format::Grid2x2,
        studio: StudioKind::GridVideo,
        required: &[],
        urls: &[],
    },
    Kind {
        format: Format::Listicle,
        studio: StudioKind::Listicle,
        required: &[],
        urls: &[],
    },
    Kind {
        format: Format::AskMeAnything,
        studio: StudioKind::AskMeAnything,
        required: &[],
        urls: &[],
    },
    Kind {
        format: Format::Ranking,
        studio: StudioKind::Ranking,
        required: &[],
        urls: &[],
    },
    Kind {
        format: Format::SplitScreen,
        studio: StudioKind::SplitScreen,
        required: &[],
        urls: &[],
    },
    Kind {
        format: Format::FadeIn,
        studio: StudioKind::FadeInVideo,
        required: &[],
        urls: &[],
    },
    Kind {
        format: Format::HookDemo,
        studio: StudioKind::HookDemo,
        required: &["hookVideoUrl", "demoVideoUrl"],
        urls: &["hookVideoUrl", "demoVideoUrl"],
    },
];

/// The fourteen routes.
pub fn router() -> Router<AppState> {
    let mut router = Router::new();
    for kind in KINDS {
        // The kind travels with the handler, so a wrong slug is a compile error, not a 500.
        let kind = *kind;
        router = router.route(
            &format!("/content/{}", kind.slug()),
            post(
                move |state: State<AppState>,
                      auth: Paid<crate::extract::ContentWrite>,
                      headers: HeaderMap,
                      body: Body<serde_json::Value>| async move {
                    start(state, auth, headers, body, kind).await
                },
            ),
        );
    }
    router
}

/// The one handler.
async fn start(
    State(state): State<AppState>,
    auth: Paid<crate::extract::ContentWrite>,
    headers: HeaderMap,
    Body(raw): Body<serde_json::Value>,
    kind: Kind,
) -> Result<Response, ApiError> {
    // The slug is part of the fingerprint: one key on two endpoints is a mismatch.
    let fingerprint = serde_json::json!({ "kind": kind.slug(), "body": raw });
    let receipt = match claim(&state, &auth, &headers, "POST /content/*", &fingerprint).await? {
        Claim::Replay(response) => return Ok(response),
        Claim::Claimed(receipt) => Some(receipt),
        Claim::Absent => None,
    };

    let outcome = start_inner(&state, &auth, raw, kind).await;
    match (&outcome, &receipt) {
        (Err(_), Some(receipt)) => receipt.release(&state, &auth).await,
        (Ok(value), Some(receipt)) => receipt.settle(&state, &auth, 202, &enveloped(value)).await,
        _ => {}
    }
    Ok(accepted(outcome?))
}

async fn start_inner(
    state: &AppState,
    auth: &Auth,
    body: serde_json::Value,
    kind: Kind,
) -> Result<serde_json::Value, ApiError> {
    let object = body
        .as_object()
        .ok_or(ApiError::Invalid("The request body must be a JSON object."))?;

    for field in kind.required {
        let present = object
            .get(*field)
            .and_then(serde_json::Value::as_str)
            .is_some_and(|value| !value.trim().is_empty());
        if !present {
            return Err(missing(field));
        }
    }
    for field in kind.urls {
        if let Some(value) = object.get(*field).and_then(serde_json::Value::as_str) {
            common::web_url(value, field)?;
        }
    }

    // A language tag this product does not generate must cost nothing.
    if let Some(raw) = object.get("language").and_then(serde_json::Value::as_str) {
        common::language(Some(raw))?;
    }

    let workspace_id = object
        .get("workspaceId")
        .and_then(serde_json::Value::as_str)
        .map(|raw| {
            raw.parse::<looptake_core::WorkspaceId>()
                .map_err(|_| ApiError::Invalid("`workspaceId` is not a valid id."))
        })
        .transpose()?;
    let workspace = common::workspace(state, auth, workspace_id).await?;
    // Before the consent gate, quota and reservation: a render into an archived brand must not
    // reserve usage. See `common::accepts_new_work`.
    common::accepts_new_work(&workspace)?;

    let influencer_id = object
        .get("influencerId")
        .and_then(serde_json::Value::as_str)
        .map(|raw| {
            raw.parse::<looptake_core::InfluencerId>()
                .map_err(|_| ApiError::Invalid("`influencerId` is not a valid id."))
        })
        .transpose()?;
    let name = object
        .get("name")
        .and_then(serde_json::Value::as_str)
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());

    // The consent gate, before the quota and the usage: seven formats put a named presenter on
    // screen.
    common::consent_permits_render(state, auth, influencer_id).await?;

    // The quota is taken before the usage: a piece the plan does not allow must use nothing.
    let ticket = common::consume(
        state,
        auth.team,
        looptake_db::quotas::QuotaMetric::ContentPieces,
        1,
        looptake_db::quotas::QuotaMetric::ContentPieces.ceiling(&looptake_core::LIMITS),
        "The team's monthly content limit has been reached.",
    )
    .await?;

    let content_id = ContentId::generate(state.entropy.as_ref());
    let studio_id = looptake_core::uuid_v4(state.entropy.as_ref());
    let cost = UsageKind::StudioRender.cost(1);
    let (_, terms) = common::terms(state, auth.team).await?;

    // The reservation is the debit. The quota is settled against its result, so a 402 says truly
    // that nothing was charged.
    let content = common::settle(
        ticket,
        state,
        auth.team,
        state
            .store
            .start_studio(
                auth.team,
                StudioReservation {
                    workspace_id: workspace.id,
                    content_id,
                    format: kind.format,
                    studio_id,
                    kind: kind.studio,
                    // Stored verbatim so the worker renders what was asked for.
                    request: body.clone(),
                    influencer_id,
                    name,
                    reservation: Reservation {
                        entry_id: looptake_core::uuid_v4(state.entropy.as_ref()),
                        kind: UsageKind::StudioRender,
                        lane: looptake_core::Lane::Metered,
                        micros: cost,
                        terms,
                        ref_id: content_id.as_uuid(),
                        ref_kind: "content",
                    },
                    job: crate::jobs::studio_render(
                        looptake_core::JobId::generate(state.entropy.as_ref()),
                        workspace.id,
                        content_id,
                        studio_id,
                    ),
                },
            )
            .await
            .map_err(ApiError::from),
    )
    .await?;

    // Every request here has just debited the customer; the threshold crossing is computed from
    // `cost`.
    common::notify_usage(state, auth.team, workspace.id).await;

    Ok(serde_json::json!({
        "contentId": content.id,
        "renderStatus": content.render_status.as_str(),
        "statusUrl": state.api_url(&format!("/content/{}", content.id)),
    }))
}

/// The message for a missing required field.
///
/// A `match` because [`ApiError::Invalid`] takes a `&'static str`, so caller text is never
/// reflected.
fn missing(field: &str) -> ApiError {
    ApiError::Invalid(match field.as_bytes() {
        b"videoUrl" => "`videoUrl` is required.",
        b"characterImageUrl" => "`characterImageUrl` is required.",
        b"appScreenshot" => "`appScreenshot` is required.",
        b"presenterImage" => "`presenterImage` is required.",
        b"script" => "`script` is required.",
        b"imageUrl" => "`imageUrl` is required.",
        b"avatarImageUrl" => "`avatarImageUrl` is required.",
        b"demoVideoUrl" => "`demoVideoUrl` is required.",
        b"hookVideoUrl" => "`hookVideoUrl` is required.",
        _ => "A required field is missing.",
    })
}

#[cfg(test)]
mod tests {
    use super::{KINDS, Kind};
    use crate::testing::Harness;

    #[test]
    fn every_studio_endpoint_has_a_distinct_slug_and_kind() {
        assert_eq!(KINDS.len(), 14, "the contract publishes fourteen");
        let slugs: std::collections::BTreeSet<&str> = KINDS.iter().map(Kind::slug).collect();
        assert_eq!(slugs.len(), KINDS.len(), "a duplicate slug");
        // Two endpoints sharing a `StudioKind` would be two paths the worker cannot tell apart.
        let kinds: std::collections::BTreeSet<&str> =
            KINDS.iter().map(|k| k.studio.as_str()).collect();
        assert_eq!(kinds.len(), KINDS.len(), "a duplicate studio kind");
    }

    #[test]
    fn every_declared_url_field_is_also_required() {
        // A field checked as a URL but not as present would accept an absent one silently.
        for kind in KINDS {
            for url in kind.urls {
                assert!(
                    kind.required.contains(url),
                    "{} declares `{url}` as a URL but not as required",
                    kind.slug()
                );
            }
        }
    }

    #[tokio::test]
    async fn a_render_reserves_the_studio_price_and_queues_the_job() {
        let harness = Harness::new().await;
        let response = harness
            .post(
                "/api/v1/content/talking-head",
                serde_json::json!({ "script": "Three numbers decide your reorder point." }),
            )
            .await;
        assert_eq!(response.status, 202);

        let data = response.data();
        assert_eq!(data["renderStatus"], serde_json::json!("pending"));
        assert!(
            data["statusUrl"]
                .as_str()
                .is_some_and(|url| url.contains("/content/"))
        );

        assert_eq!(
            harness.store.usage_rows().last().map(|row| row.micros),
            Some(looptake_core::charge_micros(1_134_000))
        );
        assert!(
            harness
                .store
                .queued_jobs()
                .iter()
                .any(|(_, job)| job.kind == crate::jobs::STUDIO_RENDER)
        );
    }

    #[tokio::test]
    async fn the_reservation_that_crosses_eighty_percent_emits_exactly_one_event() {
        // `usage.threshold` is sent here because the request that reserved is the one that knows.
        let harness = Harness::new().await;
        let allowance = harness.allowance().await;
        let budget = allowance.budget().expect("a plan");
        let render = looptake_core::UsageKind::StudioRender.unit_micros();
        // Just under 80%, so one render crosses it.
        harness.store.set_used(
            harness.team,
            &looptake_db::usage::Terms::of(&allowance),
            budget * 8 / 10 - render / 2,
        );

        let crossing = harness
            .post(
                "/api/v1/content/talking-head",
                serde_json::json!({ "script": "Three numbers decide your reorder point." }),
            )
            .await;
        assert_eq!(crossing.status, 202, "{}", crossing.text());

        let queued: Vec<_> = harness
            .store
            .queued_jobs()
            .into_iter()
            .filter(|(_, job)| job.kind == crate::jobs::WEBHOOK_DELIVER)
            .collect();
        assert_eq!(queued.len(), 1, "the crossing emits one event: {queued:?}");
        assert_eq!(
            queued[0].1.payload["event"],
            serde_json::json!("usage.threshold")
        );
        assert_eq!(
            queued[0].1.payload["data"]["threshold"],
            serde_json::json!(80)
        );

        // And the *next* reservation, still under 100%, emits nothing.
        harness
            .post(
                "/api/v1/content/talking-head",
                serde_json::json!({ "script": "A second render, still below the line." }),
            )
            .await;
        assert_eq!(
            harness
                .store
                .queued_jobs()
                .iter()
                .filter(|(_, job)| job.kind == crate::jobs::WEBHOOK_DELIVER)
                .count(),
            1,
            "a team is told once per threshold per period"
        );
    }

    #[tokio::test]
    async fn a_missing_required_field_names_it() {
        let harness = Harness::new().await;
        let response = harness
            .post("/api/v1/content/character-swap", serde_json::json!({}))
            .await;
        assert_eq!(response.status, 400);
        assert!(
            response.message().contains("videoUrl"),
            "the message has to name the field: {}",
            response.message()
        );
    }

    #[tokio::test]
    async fn every_endpoint_answers_and_charges_the_same() {
        let harness = Harness::new().await.with_billing_off();

        for kind in KINDS {
            let body = match kind.slug() {
                "character-swap" => serde_json::json!({
                    "videoUrl": "https://cdn.example.com/hook.mp4",
                    "characterImageUrl": "https://cdn.example.com/mara.jpg",
                }),
                "green-screen-mobile" => serde_json::json!({
                    "appScreenshot": "https://cdn.example.com/screen.png",
                    "presenterImage": "https://cdn.example.com/mara.jpg",
                    "script": "This is the reorder screen.",
                }),
                "clone-video" => serde_json::json!({
                    "imageUrl": "https://cdn.example.com/mara.jpg",
                    "videoUrl": "https://cdn.example.com/trend.mp4",
                }),
                "talking-head" | "interview" | "product-spokesperson" => {
                    serde_json::json!({ "script": "A line to read." })
                }
                "talking-head-green-screen" => serde_json::json!({
                    "script": "Watch the stock drop.",
                    "avatarImageUrl": "https://cdn.example.com/mara.jpg",
                    "demoVideoUrl": "https://cdn.example.com/demo.mp4",
                }),
                "hook-demo" => serde_json::json!({
                    "hookVideoUrl": "https://cdn.example.com/hook.mp4",
                    "demoVideoUrl": "https://cdn.example.com/demo.mp4",
                }),
                _ => serde_json::json!({ "prompt": "Four ways a shelf goes empty" }),
            };
            let response = harness
                .post(&format!("/api/v1/content/{}", kind.slug()), body)
                .await;
            assert_eq!(response.status, 202, "{} answered wrong", kind.slug());
            assert_eq!(
                harness.store.usage_rows().last().map(|row| row.micros),
                Some(1_134_000),
                "{} reserved the wrong amount",
                kind.slug()
            );
        }
    }

    #[tokio::test]
    async fn an_unaffordable_render_is_a_402_that_writes_nothing() {
        let harness = Harness::new().await;
        harness.drain().await;
        let before = harness.store.usage_rows().len();

        let response = harness
            .post(
                "/api/v1/content/ranking",
                serde_json::json!({ "prompt": "Stock-control methods, worst to best" }),
            )
            .await;
        assert_eq!(response.status, 402);
        assert_eq!(harness.store.usage_rows().len(), before);
    }

    #[tokio::test]
    async fn a_402_does_not_burn_the_content_piece_it_says_it_did_not_charge_for() {
        // A refused render (402) must not consume a unit of the month's content-piece quota.
        use crate::store::UsageStore as _;

        let harness = Harness::new().await;
        harness.drain().await;

        let refused = harness
            .post(
                "/api/v1/content/ranking",
                serde_json::json!({ "prompt": "Stock-control methods, worst to best" }),
            )
            .await;
        assert_eq!(refused.status, 402);
        assert!(refused.message().contains("Nothing was reserved"));

        // Asked against a limit of one, which only a counter at zero satisfies.
        let taken = harness
            .store
            .consume_quota(
                harness.team,
                crate::routes::common::period_start(harness.state.clock.as_ref()),
                looptake_db::quotas::QuotaMetric::ContentPieces,
                1,
                looptake_core::Quota::Limited(1),
            )
            .await;
        assert!(
            taken.is_ok(),
            "the 402 kept a content piece the customer never received: {taken:?}"
        );
    }

    #[tokio::test]
    async fn one_key_against_two_endpoints_is_a_conflict() {
        let harness = Harness::new().await;
        let key = "studio-key-1";
        let first = harness
            .post_with_key(
                "/api/v1/content/talking-head",
                serde_json::json!({ "script": "One." }),
                key,
            )
            .await;
        assert_eq!(first.status, 202);

        // The same key against a different endpoint must not replay the first one's content id.
        let second = harness
            .post_with_key(
                "/api/v1/content/interview",
                serde_json::json!({ "script": "One." }),
                key,
            )
            .await;
        assert_eq!(second.status, 409);
    }

    #[tokio::test]
    async fn the_studio_group_has_its_own_window() {
        let harness = Harness::new().await.with_billing_off();
        for _ in 0..30 {
            let response = harness
                .post(
                    "/api/v1/content/ask-me-anything",
                    serde_json::json!({ "prompt": "Why not a spreadsheet?" }),
                )
                .await;
            assert_eq!(response.status, 202);
        }
        let refused = harness
            .post(
                "/api/v1/content/ask-me-anything",
                serde_json::json!({ "prompt": "Why not a spreadsheet?" }),
            )
            .await;
        assert_eq!(refused.status, 429);
        assert_eq!(refused.header("x-ratelimit-limit").as_deref(), Some("30"));
    }
}
