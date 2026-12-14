//! `looptake pricing`: the Looptake Cloud plans, their unlimited models and the abuse limits, read
//! from the code that enforces them.
//!
//! `scripts/check-plans.mjs` generates `apps/web/src/data/plans.gen.ts` from this output, so the
//! site holds no second copy of the prices. Each plan carries its monthly credits and "about N" of
//! three reference jobs, computed here from the credits and the catalog. Copy stays out of
//! `crates/core`.

use looptake_core::limits::{LIMITS, Quota};
use looptake_core::plan::{Interval, PLANS, Plan, Pricing, REFERENCE_JOBS};
use serde_json::{Value, json};

/// The whole table, as the `--json` envelope's `data`.
#[must_use]
pub fn table() -> Value {
    json!({
        "creditMicros": looptake_core::MICROS_PER_CREDIT,
        "plans": PLANS.iter().map(plan_json).collect::<Vec<_>>(),
        "referenceJobs": REFERENCE_JOBS.iter().map(|job| json!({
            "label": job.label,
            "model": job.model,
            "tier": job.tier,
            "seconds": job.seconds,
            "credits": job.credits(),
        })).collect::<Vec<_>>(),
        "usagePrices": looptake_core::UsageKind::ALL
            .iter()
            .filter(|kind| kind.unit_micros() > 1)
            .map(|kind| json!({
                "kind": kind.as_str(),
                "unit": unit_of(*kind),
                "usd": looptake_core::usd_of(kind.unit_micros()),
                "credits": looptake_core::credits_for(kind.unit_micros()),
            }))
            .collect::<Vec<_>>(),
        "pastDueGraceDays": looptake_core::PAST_DUE_GRACE_DAYS,
        "relaxed": {
            "seatsPerSlot": looptake_core::usage::RELAXED_SEATS_PER_SLOT,
            "dailyImagesPerSeat": looptake_core::usage::RELAXED_DAILY_IMAGES_PER_SEAT,
            "dailyVideosPerSeat": looptake_core::usage::RELAXED_DAILY_VIDEOS_PER_SEAT,
            "spacingMinutes": looptake_core::usage::RELAXED_SPACING_MINUTES,
        },
        "limits": {
            "turboPostsPerMonth": quota_json(LIMITS.turbo_posts_per_month),
            "ugcCharacters": LIMITS.ugc_characters,
            "influencers": LIMITS.influencers,
            "automationsPerMonth": quota_json(LIMITS.automations_per_month),
            "contentPiecesPerMonth": quota_json(LIMITS.content_pieces_per_month),
            "accounts": quota_json(LIMITS.accounts),
            "workspaces": quota_json(LIMITS.workspaces),
            "maxResolution": LIMITS.max_resolution.as_str(),
        },
    })
}

/// One plan: prices, credits, seats, parallel jobs, unlimited models, features and "about N" of
/// each reference job per seat.
fn plan_json(plan: &Plan) -> Value {
    let (min_seats, max_seats) = plan.seat_range();
    let about: Vec<Value> = REFERENCE_JOBS
        .iter()
        // One seat's credits: a per-seat plan shows them per seat.
        .map(|job| {
            plan.budget_micros(1)
                .map_or(Value::Null, |budget| json!(job.how_many(budget)))
        })
        .collect();
    json!({
        "id": plan.id.as_str(),
        "name": plan.name,
        "monthlyCents": plan.invoice_cents(Interval::Monthly),
        "yearlyCents": plan.invoice_cents(Interval::Yearly).map(|cents| cents / 12),
        "perSeat": plan.is_per_seat(),
        // Per seat on a per-seat plan.
        "credits": plan.credits,
        "contactSales": matches!(plan.pricing, Pricing::Custom),
        "minSeats": min_seats,
        "maxSeats": max_seats,
        "parallelJobs": plan.parallel_jobs,
        "maxParallelJobs": plan.max_parallel_jobs,
        "popular": plan.popular,
        "features": plan.features,
        "unlimited": plan.unlimited,
        // Per seat on a per-seat plan.
        "about": about,
    })
}

/// What one unit of a flat-priced kind is, in words. The Lab and the language model are billed
/// at their receipt and have no unit price.
const fn unit_of(kind: looptake_core::UsageKind) -> &'static str {
    use looptake_core::UsageKind as K;
    match kind {
        K::Image => "image",
        K::PremiumVideo => "generation",
        K::InfluencerVideoPerSecond => "second of video",
        K::InfluencerPreview => "preview",
        K::StudioRender => "render",
        K::TtsPer15s => "15 seconds of speech",
        K::ClipMinute => "minute of source video",
        K::Music => "music track",
        K::Broll => "cutaway",
        K::Lab | K::LanguageModel => "receipt",
    }
}

/// `null` for unlimited, a number otherwise.
fn quota_json(quota: Quota) -> Value {
    match quota {
        Quota::Limited(limit) => json!(limit),
        Quota::Unlimited => Value::Null,
    }
}

/// The human rendering: the plans and what each runs unlimited.
#[must_use]
pub fn human() -> String {
    use std::fmt::Write as _;

    let mut out = String::new();
    let _ = writeln!(
        out,
        "Looptake Cloud plans. Yearly is the price a month, billed yearly. Self-hosted has no plans."
    );
    for plan in &PLANS {
        let price = match (
            plan.invoice_cents(Interval::Monthly),
            plan.invoice_cents(Interval::Yearly),
        ) {
            (Some(monthly), Some(yearly)) => format!(
                "{} a month, or {} a month billed yearly{}, {} credits a month",
                usd(monthly),
                usd(yearly / 12),
                if plan.is_per_seat() { ", per seat" } else { "" },
                plan.credits.unwrap_or(0)
            ),
            _ if matches!(plan.pricing, Pricing::Custom) => "contact sales".to_owned(),
            _ => format!("free, {} credits a month", plan.credits.unwrap_or(0)),
        };
        let unlimited: Vec<&str> = plan.unlimited.iter().map(|offer| offer.model).collect();
        let _ = writeln!(
            out,
            "  {:<10} {price}. Unlimited: {}.",
            plan.name,
            if unlimited.is_empty() {
                "none".to_owned()
            } else {
                unlimited.join(", ")
            }
        );
    }
    out
}

/// `$15`, or `$4.50` when there are cents.
fn usd(cents: i64) -> String {
    if cents % 100 == 0 {
        format!("${}", cents / 100)
    } else {
        format!("${}.{:02}", cents / 100, cents % 100)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_has_every_plan_with_its_credits() {
        let table = table();
        let plans = table["plans"].as_array().expect("plans");
        assert_eq!(plans.len(), PLANS.len());
        assert_eq!(plans[2]["id"], "plus");
        assert_eq!(plans[2]["monthlyCents"], 3_500);
        assert_eq!(plans[2]["yearlyCents"], 2_100);
        assert_eq!(plans[2]["popular"], true);
        assert_eq!(plans[2]["credits"], 2_200);
        assert_eq!(plans[2]["about"][0], 14, "10 s videos in Plus's month");
        assert_eq!(table["referenceJobs"][0]["credits"], 152);
        assert!(
            plans[6]["about"][0].is_null(),
            "Enterprise is agreed with sales"
        );
        let text = table.to_string();
        assert!(
            !text.contains("budget"),
            "budgets are never published: {text}"
        );
    }

    #[test]
    fn unlimited_is_null_and_not_a_sentinel() {
        assert_eq!(quota_json(Quota::Unlimited), Value::Null);
        assert_eq!(quota_json(Quota::Limited(7)), json!(7));
    }

    #[test]
    fn the_human_rendering_names_every_plan() {
        let text = human();
        for plan in &PLANS {
            assert!(text.contains(plan.name), "{}", plan.name);
        }
        assert!(text.contains("$15 a month, or $9 a month billed yearly, 900 credits a month"));
    }

    #[test]
    fn usd_drops_whole_dollars_and_keeps_cents() {
        assert_eq!(usd(1_500), "$15");
        assert_eq!(usd(450), "$4.50");
    }
}
