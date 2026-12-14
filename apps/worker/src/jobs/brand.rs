//! Read a website and turn it into the brand context everything else generates from.
//!
//! Billed at the model's receipt plus the markup; an empty balance skips the run. A crawl that
//! reads nothing is terminal (it fails the same way on every attempt); provider errors follow
//! `ProviderError::is_retriable`. The context is replaced, not merged: one row per workspace.

use looptake_core::WorkspaceId;
use looptake_db::jobs::Job;
use serde::Deserialize;

use crate::context::WorkerContext;
use crate::error::WorkerResult;
use crate::jobs::{payload, team};

/// What a brand-analysis job is told.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrandPayload {
    /// The workspace whose context this replaces.
    pub workspace_id: WorkspaceId,
    /// The site to read.
    pub url: String,
}

/// Derive one workspace's brand context from its website.
///
/// # Errors
///
/// [`WorkerError`](crate::error::WorkerError). A site that cannot be read or that has no readable
/// copy is terminal; a model that refused or throttled us follows the provider taxonomy.
pub async fn run(context: &WorkerContext, job: &Job) -> WorkerResult<serde_json::Value> {
    let team = team(job)?;
    let input: BrandPayload = payload(job)?;

    crate::jobs::require_usage(context, team, "analyze this brand").await?;
    let meter = looptake_providers::Metered::new(context.chat.as_ref());
    let analysis = looptake_agent::brand::analyze_site(
        &meter,
        context.site.as_ref(),
        input.workspace_id,
        &input.url,
        context.clock.as_ref(),
    )
    .await;
    crate::jobs::record_language_model(context, team, input.workspace_id, "brand.analyze", &meter)
        .await;
    let analysis = analysis?;

    if analysis.had_fabrications() {
        // Not a failure: ungrounded claims were already dropped by `analyze_crawl`. Logged so a
        // rising rate is visible.
        tracing::warn!(
            workspace_id = %input.workspace_id,
            dropped = analysis.dropped.len(),
            "the model cited sentences that are not on the site; they were discarded"
        );
    }

    let write = context
        .brand
        .save(team, input.workspace_id, context.uuid(), &analysis.context)
        .await?;

    // Below the save: a team with no stored context has nothing to refresh. It cannot fail this
    // job. See [`crate::jobs::brand_refresh::ensure_scheduled`].
    crate::jobs::brand_refresh::ensure_scheduled(context, job, team).await;

    Ok(serde_json::json!({
        "workspaceId": input.workspace_id,
        "pagesRead": analysis.pages_read,
        "valueProps": analysis.context.value_props.len(),
        "angles": analysis.context.content_angles.len(),
        "dropped": analysis.dropped.len(),
        "omitted": analysis.omitted,
        // Whether the site had actually moved. `true` for every workspace every month points to
        // an unstable crawl.
        "rewritten": matches!(write, crate::ports::BrandWrite::Rewritten),
    }))
}

#[cfg(test)]
mod tests {
    use looptake_core::ChatTask;
    use looptake_providers::{FakeSite, ProviderError};

    use super::*;
    use crate::harness::{Harness, job, team, workspace};
    use crate::jobs::JobKind;

    /// A page with enough copy that the crawl is readable and the claims below are grounded.
    const HOME: &str = r#"<!doctype html><html><head><title>Northwind</title>
        <meta name="description" content="Inventory forecasting for independent retailers."></head>
        <body><h1>Inventory forecasting for independent retailers</h1>
        <p>Northwind reorders before the shelf empties, so you stop losing the sale you already won.</p>
        <p>Owner-operators running one to five shops use Northwind to cut dead stock by a third.</p>
        </body></html>"#;

    /// The draft a model returns, as raw JSON: the wire shape, not the Rust struct, so a drift
    /// between the two cannot pass this test.
    fn draft() -> serde_json::Value {
        serde_json::json!({
            "identity": "Inventory forecasting for independent retailers",
            "audience": "Owner-operators running one to five shops",
            "tone": "Direct, numerate, no jargon",
            "valueProps": [
                {
                    "text": "Reorders before the shelf empties",
                    "source": "Northwind reorders before the shelf empties, so you stop losing the sale you already won."
                },
                {
                    "text": "Cuts dead stock by a third",
                    "source": "Owner-operators running one to five shops use Northwind to cut dead stock by a third."
                }
            ],
            "contentAngles": [
                {
                    "title": "The cost of one stockout",
                    "premise": "One stockout costs more than a year of forecasting",
                    "proof": "Northwind reorders before the shelf empties, so you stop losing the sale you already won.",
                "proofSource": "Northwind reorders before the shelf empties, so you stop losing the sale you already won.",
                    "audiencePain": "Shelves empty before the reorder lands"
                }
            ],
            "keywords": ["inventory forecasting"],
            "competitors": ["Inventory Planner"],
            "palette": { "bg": "#0a0a0c", "fg": "#f4f1ea", "accent": "#0b3d2e" }
        })
    }

    fn analyze_job(url: &str) -> Job {
        job(
            JobKind::Brand,
            Some(team()),
            serde_json::json!({ "workspaceId": workspace(), "url": url }),
        )
    }

    fn with_site(site: FakeSite) -> Harness {
        let mut h = Harness::new();
        h.context.site = std::sync::Arc::new(site);
        h
    }

    #[tokio::test]
    async fn a_readable_site_becomes_a_context_the_generator_can_use() {
        let h = with_site(
            FakeSite::new()
                .page("https://northwind.example/", HOME)
                .without_links(),
        );
        h.chat.push_json(ChatTask::BrandExtraction, draft());

        let result = run(&h.context, &analyze_job("https://northwind.example/"))
            .await
            .expect("the analysis runs");
        assert_eq!(result["workspaceId"], serde_json::json!(workspace()));

        let stored =
            crate::ports::AutomationStore::brand_context(h.store.as_ref(), team(), workspace())
                .await
                .expect("the context reached the store");
        assert!(
            stored.validate().is_ok(),
            "an unusable context is worse than none"
        );
        assert_eq!(stored.source_url, "https://northwind.example/");
        assert!(!stored.value_props.is_empty());
        assert!(!stored.content_angles.is_empty());
    }

    #[tokio::test]
    async fn an_analysis_is_billed_at_its_receipt_plus_the_markup() {
        let h = with_site(
            FakeSite::new()
                .page("https://northwind.example/", HOME)
                .without_links(),
        );
        h.chat.push_json(ChatTask::BrandExtraction, draft());
        run(&h.context, &analyze_job("https://northwind.example/"))
            .await
            .expect("the analysis runs");
        // One call with a $0.002 receipt.
        assert_eq!(
            h.store.records(),
            vec![(team(), "brand.analyze".to_owned(), 2_000)]
        );
    }

    #[tokio::test]
    async fn a_used_up_month_skips_the_analysis_before_any_model_call() {
        let h = with_site(
            FakeSite::new()
                .page("https://northwind.example/", HOME)
                .without_links(),
        );
        h.store.seed_team(team(), h.now());
        h.store.set_used(team(), 750_000, h.now());
        let error = run(&h.context, &analyze_job("https://northwind.example/"))
            .await
            .expect_err("nothing left this month");
        assert!(
            matches!(&error, crate::error::WorkerError::Skipped { reason } if reason.contains("used up")),
            "{error:?}"
        );
        assert_eq!(h.chat.call_count(), 0, "no model was asked");
        assert!(h.store.records().is_empty());
    }

    #[tokio::test]
    async fn a_site_the_crawler_cannot_reach_fails_terminally_without_calling_a_model() {
        // A URL that 404s fails identically on every attempt, so retrying only delays the error.
        let h = with_site(FakeSite::new());
        let error = run(&h.context, &analyze_job("https://northwind.example/"))
            .await
            .expect_err("nothing to read");
        assert!(!error.is_retriable(), "{error:?}");
        assert_eq!(
            h.chat.call_count(),
            0,
            "a model was called for a page that 404s"
        );
    }

    #[tokio::test]
    async fn a_throttled_model_is_retried_rather_than_failing_the_analysis() {
        // The same request works in ninety seconds, so it must be retried.
        let h = with_site(
            FakeSite::new()
                .page("https://northwind.example/", HOME)
                .without_links(),
        );
        h.chat.push_json_error(
            ChatTask::BrandExtraction,
            ProviderError::RateLimited {
                provider: "anthropic",
                retry_after: None,
                message: "slow down".to_owned(),
            },
        );

        let error = run(&h.context, &analyze_job("https://northwind.example/"))
            .await
            .expect_err("the model refused");
        assert!(error.is_retriable(), "{error:?}");
    }

    #[tokio::test]
    async fn a_first_crawl_starts_this_teams_brand_refresh() {
        // The bootstrap, driven through `run` rather than `ensure_scheduled`, to prove it is on
        // the path that runs.
        let h = with_site(
            FakeSite::new()
                .page("https://northwind.example/", HOME)
                .without_links(),
        );
        h.chat.push_json(ChatTask::BrandExtraction, draft());
        assert!(
            h.store
                .enqueued_of(JobKind::BrandRefresh.as_str())
                .is_empty(),
            "the harness must not start with one, or this test proves nothing"
        );

        run(&h.context, &analyze_job("https://northwind.example/"))
            .await
            .expect("the analysis runs");

        let queued = h.store.enqueued_of(JobKind::BrandRefresh.as_str());
        assert_eq!(
            queued.len(),
            1,
            "the first crawl left no refresh behind it, so this workspace is never re-read"
        );
        assert_eq!(queued[0].team_id, Some(team()));
        assert_eq!(
            queued[0].payload["reschedule"],
            serde_json::json!(true),
            "a bootstrap that queued a run which does not reschedule is a chain of length one"
        );
    }

    #[tokio::test]
    async fn a_second_crawl_of_an_unchanged_site_moves_the_date_and_not_the_context() {
        // The same site and model answer a month later must leave the content columns alone and
        // move only `refreshed_at`.
        let h = with_site(
            FakeSite::new()
                .page("https://northwind.example/", HOME)
                .without_links(),
        );
        h.chat.push_json(ChatTask::BrandExtraction, draft());
        let first = run(&h.context, &analyze_job("https://northwind.example/"))
            .await
            .expect("the first analysis runs");
        assert_eq!(
            first["rewritten"],
            serde_json::json!(true),
            "the first crawl of a workspace with no context is always a write"
        );

        let before =
            crate::ports::AutomationStore::brand_context(h.store.as_ref(), team(), workspace())
                .await
                .expect("the context reached the store");

        // A month later, the site says the same thing.
        h.clock.advance(chrono::TimeDelta::days(31));
        h.chat.push_json(ChatTask::BrandExtraction, draft());
        let second = run(&h.context, &analyze_job("https://northwind.example/"))
            .await
            .expect("the second analysis runs");
        assert_eq!(
            second["rewritten"],
            serde_json::json!(false),
            "an identical crawl was recorded as a rewrite, so `mark_refreshed` has no caller and \
             every re-read looks like the customer edited their brand"
        );

        let after =
            crate::ports::AutomationStore::brand_context(h.store.as_ref(), team(), workspace())
                .await
                .expect("the context is still there");
        assert!(
            after.refreshed_at > before.refreshed_at,
            "the date did not move, so the sweep finds this workspace stale for ever"
        );
        // Everything else, by value, through the same normalisation the store uses.
        assert!(
            crate::postgres::unchanged(&before, &after),
            "a crawl that found nothing changed rewrote the context"
        );
    }

    #[test]
    fn a_payload_names_both_the_workspace_and_the_url() {
        // The URL is on the payload because a re-analysis can target a new address before the
        // row is updated.
        let parsed: BrandPayload = serde_json::from_value(serde_json::json!({
            "workspaceId": "0192f5a7-c114-4d2e-9b3a-5f6011223344",
            "url": "https://example.com"
        }))
        .expect("a payload");
        assert_eq!(parsed.url, "https://example.com");
    }
}
