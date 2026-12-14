//! Batch planning: a cadence in, a dated post for every slot out.
//!
//! Variety rules: no two consecutive slots share a format; no angle repeats within one local
//! day while enough angles exist; no hook repeats across the whole plan, not just one model call.
//! A plan is capped at [`MAX_PLANNED_POSTS`]; the remainder is reported in
//! [`AutomationBatch::unplanned_slots`] for `POST /automations/{id}/extend`.

use chrono::{DateTime, NaiveDate, Utc};
use looptake_core::{BrandContext, Cadence, Clock, ContentAngle, Format, Platform};

use crate::angles::{RankedAngle, UsedAngle};
use crate::error::AgentError;
use crate::suggest::{
    MAX_BATCH, Slot, Suggestion, SuggestionRequest, TREND_SLOT_INTERVAL, format_for_slot,
    generate_for_slots,
};
use crate::trends::{RankedTrend, remix};
use looptake_providers::ChatProvider;

/// The most posts one `generate` call plans: the Growth plan's monthly allowance, six model calls.
/// A cadence can expand to 8,760 slots, and the brand context goes stale in thirty days.
pub const MAX_PLANNED_POSTS: usize = 60;

/// What to plan.
#[derive(Debug, Clone)]
pub struct AutomationPlan<'a> {
    /// When to post.
    pub cadence: &'a Cadence,
    /// The brand every post is written against.
    pub brand: &'a BrandContext,
    /// The angles to rotate through, best first.
    pub angles: &'a [RankedAngle],
    /// Trends available to remix. May be empty.
    pub trends: &'a [RankedTrend],
    /// Force every post to one format, or `None` for the mix.
    pub format: Option<Format>,
    /// The automation's own instruction, if it has one.
    pub prompt: Option<&'a str>,
    /// The networks the copy is fitted to. Empty means all of [`Platform::NETWORKS`].
    pub platforms: &'a [Platform],
    /// How many posts to plan, capped at [`MAX_PLANNED_POSTS`].
    pub max_posts: usize,
}

impl<'a> AutomationPlan<'a> {
    /// A plan with the defaults: mixed formats, every platform, the full cap.
    #[must_use]
    pub fn new(cadence: &'a Cadence, brand: &'a BrandContext, angles: &'a [RankedAngle]) -> Self {
        Self {
            cadence,
            brand,
            angles,
            trends: &[],
            format: None,
            prompt: None,
            platforms: &[],
            max_posts: MAX_PLANNED_POSTS,
        }
    }

    /// Force one format.
    #[must_use]
    pub const fn format(mut self, format: Format) -> Self {
        self.format = Some(format);
        self
    }

    /// Offer trends to remix.
    #[must_use]
    pub const fn trends(mut self, trends: &'a [RankedTrend]) -> Self {
        self.trends = trends;
        self
    }

    /// Add the automation's instruction.
    #[must_use]
    pub const fn prompt(mut self, prompt: &'a str) -> Self {
        self.prompt = Some(prompt);
        self
    }

    /// Aim the plan at specific platforms.
    #[must_use]
    pub const fn platforms(mut self, platforms: &'a [Platform]) -> Self {
        self.platforms = platforms;
        self
    }

    /// Plan fewer than the cap, for `extend` and for previews.
    #[must_use]
    pub const fn max_posts(mut self, max_posts: usize) -> Self {
        self.max_posts = max_posts;
        self
    }
}

/// One slot, decided but not yet written.
#[derive(Debug, Clone, PartialEq)]
pub struct ScheduledSlot {
    /// When it publishes, in UTC.
    pub at: DateTime<Utc>,
    /// The date it lands on in the customer's own timezone, which is what "one day" means here.
    pub local_date: NaiveDate,
    /// What it renders as.
    pub format: Format,
    /// What it argues.
    pub angle: ContentAngle,
    /// The trend it remixes, if this slot drew one.
    pub remix: Option<crate::trends::RemixInstruction>,
}

/// One planned post.
#[derive(Debug, Clone, PartialEq)]
pub struct PlannedPost {
    /// When it publishes, in UTC.
    pub scheduled_for: DateTime<Utc>,
    /// The date it lands on in the customer's own timezone.
    pub local_date: NaiveDate,
    /// The suggestion, with a valid deck already on it.
    pub suggestion: Suggestion,
}

/// A generated automation batch.
#[derive(Debug, Clone, PartialEq)]
pub struct AutomationBatch {
    /// The posts, in publishing order.
    pub posts: Vec<PlannedPost>,
    /// Cadence slots this call did not plan, because of [`MAX_PLANNED_POSTS`].
    pub unplanned_slots: usize,
}

impl AutomationBatch {
    /// The angles this batch used, in order, for the reuse history. Fed back into
    /// [`crate::angles::select_angles`] so the next batch does not restart on the same angle.
    #[must_use]
    pub fn history(&self) -> Vec<UsedAngle> {
        self.posts
            .iter()
            .map(|post| UsedAngle::new(post.suggestion.angle.clone(), post.scheduled_for))
            .collect()
    }

    /// How many posts were planned.
    #[must_use]
    pub fn len(&self) -> usize {
        self.posts.len()
    }

    /// Whether nothing was planned.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.posts.is_empty()
    }
}

/// Expand a cadence and decide what every slot is.
///
/// Also the calendar preview, so the preview and the generated batch must come from this one
/// function.
///
/// # Errors
///
/// [`AgentError::Cadence`] if the cadence cannot be expanded, [`AgentError::Brand`] if the context
/// is unusable, [`AgentError::NoAngles`] if there is nothing to write about, or
/// [`AgentError::Invalid`] if every slot is in the past or `max_posts` is zero.
pub fn expand(
    plan: &AutomationPlan<'_>,
    clock: &dyn Clock,
) -> Result<(Vec<ScheduledSlot>, usize), AgentError> {
    plan.brand.validate()?;
    if plan.angles.is_empty() {
        return Err(AgentError::NoAngles);
    }
    if plan.max_posts == 0 {
        return Err(AgentError::Invalid(
            "an automation must plan at least one post",
        ));
    }

    let instants = plan.cadence.upcoming_slots(clock)?;
    if instants.is_empty() {
        return Err(AgentError::Invalid(
            "every slot in this cadence has already passed",
        ));
    }

    let capacity = plan.max_posts.min(MAX_PLANNED_POSTS);
    let unplanned = instants.len().saturating_sub(capacity);

    let mut slots = Vec::with_capacity(capacity);
    let mut angle_cursor = 0_usize;
    let mut current_day: Option<NaiveDate> = None;
    let mut used_today: Vec<&str> = Vec::new();
    let mut trend_cursor = 0_usize;

    for (index, at) in instants.into_iter().take(capacity).enumerate() {
        // The customer's own day, not UTC. A Sydney workspace posting at 09:00 and 20:00 local
        // straddles two UTC dates, and a UTC-based check would let both carry the same angle.
        let local_date = at.with_timezone(&plan.cadence.timezone).date_naive();
        if current_day != Some(local_date) {
            current_day = Some(local_date);
            used_today.clear();
        }

        let angle = pick_angle(plan.angles, &mut angle_cursor, &used_today);
        used_today.push(&plan.angles[angle].angle.title);

        let instruction = if index % TREND_SLOT_INTERVAL == 0 && !plan.trends.is_empty() {
            let ranked = &plan.trends[trend_cursor % plan.trends.len()];
            trend_cursor += 1;
            Some(remix(&ranked.trend, &plan.angles[angle].angle))
        } else {
            None
        };

        slots.push(ScheduledSlot {
            at,
            local_date,
            format: plan.format.unwrap_or_else(|| format_for_slot(index)),
            angle: plan.angles[angle].angle.clone(),
            remix: instruction,
        });
    }

    Ok((slots, unplanned))
}

/// The next angle in the rotation that has not been used today. When all are used, falls back
/// to the rotation's next entry instead of refusing to post.
fn pick_angle(angles: &[RankedAngle], cursor: &mut usize, used_today: &[&str]) -> usize {
    let len = angles.len();
    for offset in 0..len {
        let candidate = (*cursor + offset) % len;
        if !used_today.contains(&angles[candidate].angle.title.as_str()) {
            *cursor = (candidate + 1) % len;
            return candidate;
        }
    }
    let candidate = *cursor % len;
    *cursor = (candidate + 1) % len;
    candidate
}

/// Plan a batch: expand the cadence, then write a suggestion for every slot.
///
/// Generation runs in chunks of [`MAX_BATCH`]; each chunk gets the hooks earlier chunks used.
///
/// # Errors
///
/// Everything [`expand`] returns, plus everything [`crate::suggest::generate_for_slots`] returns for
/// any chunk. A failure part-way through discards earlier chunks, so a plan never has holes.
pub async fn plan(
    chat: &dyn ChatProvider,
    plan: &AutomationPlan<'_>,
    clock: &dyn Clock,
) -> Result<AutomationBatch, AgentError> {
    let (scheduled, unplanned_slots) = expand(plan, clock)?;

    let mut posts: Vec<PlannedPost> = Vec::with_capacity(scheduled.len());
    let mut avoid: Vec<String> = Vec::new();

    for chunk in scheduled.chunks(MAX_BATCH) {
        let slots: Vec<Slot> = chunk
            .iter()
            .enumerate()
            .map(|(index, scheduled)| Slot {
                index,
                format: scheduled.format,
                angle: scheduled.angle.clone(),
                remix: scheduled.remix.clone(),
            })
            .collect();

        let suggestions = {
            let mut request = SuggestionRequest::new(slots.len(), plan.brand, plan.angles)
                .trends(plan.trends)
                .platforms(plan.platforms)
                .avoid_hooks(&avoid);
            if let Some(instruction) = plan.prompt {
                request = request.prompt(instruction);
            }
            generate_for_slots(chat, &request, &slots).await?
        };

        for (scheduled, suggestion) in chunk.iter().zip(suggestions) {
            avoid.push(suggestion.caption.clone());
            posts.push(PlannedPost {
                scheduled_for: scheduled.at,
                local_date: scheduled.local_date,
                suggestion,
            });
        }
    }

    Ok(AutomationBatch {
        posts,
        unplanned_slots,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::angles::select_angles;
    use crate::error::AgentError;
    use crate::fixtures::{at, brand, chat_returning, hooks_batch};
    use chrono::NaiveTime;
    use looptake_core::ChatTask;
    use looptake_core::FixedClock;
    use std::collections::{BTreeMap, BTreeSet};

    fn cadence(posts_per_day: u32, days: u32, times: &[&str], tz: chrono_tz::Tz) -> Cadence {
        Cadence {
            posts_per_day,
            days,
            start_date: "2026-08-13".parse().expect("date"),
            times: times
                .iter()
                .map(|text| NaiveTime::parse_from_str(text, "%H:%M").expect("time"))
                .collect(),
            timezone: tz,
        }
    }

    fn clock() -> FixedClock {
        FixedClock::new(at("2026-08-12T09:00:00Z"))
    }

    /// Four angles from the shared fixture, so the one-angle-per-day rule has something to rotate.
    fn four_angles() -> Vec<RankedAngle> {
        select_angles(
            &crate::fixtures::rich_brand(),
            &[],
            &[],
            at("2026-08-12T09:00:00Z"),
            8,
        )
        .expect("angles")
    }

    #[test]
    fn no_two_consecutive_posts_share_a_format() {
        // A daily automation that posts the same format every day reads as a spam account, and its
        // owner finds out from an engagement graph a fortnight later.
        let brand = brand();
        let angles = four_angles();
        let cadence = cadence(1, 12, &["09:00"], chrono_tz::UTC);
        let plan = AutomationPlan::new(&cadence, &brand, &angles);
        let (slots, _) = expand(&plan, &clock()).expect("expand");

        assert_eq!(slots.len(), 12);
        assert!(
            slots
                .windows(2)
                .all(|pair| pair[0].format != pair[1].format),
            "{:?}",
            slots.iter().map(|slot| slot.format).collect::<Vec<_>>()
        );
        let distinct: BTreeSet<Format> = slots.iter().map(|slot| slot.format).collect();
        assert_eq!(distinct.len(), 3);
    }

    #[test]
    fn no_angle_is_used_twice_in_one_local_day() {
        // Local, not UTC. A Sydney workspace posting at 09:00 and 20:00 straddles two UTC dates, and
        // a UTC check would let both of a customer's daily posts argue the same thing.
        let brand = brand();
        let angles = four_angles();
        let cadence = cadence(
            3,
            4,
            &["09:00", "13:00", "20:00"],
            chrono_tz::Australia::Sydney,
        );
        let plan = AutomationPlan::new(&cadence, &brand, &angles);
        let (slots, _) = expand(&plan, &clock()).expect("expand");

        assert_eq!(slots.len(), 12);
        let mut by_day: std::collections::BTreeMap<NaiveDate, Vec<&str>> = BTreeMap::default();
        for slot in &slots {
            by_day
                .entry(slot.local_date)
                .or_default()
                .push(slot.angle.title.as_str());
        }
        assert_eq!(by_day.len(), 4, "four local days: {by_day:?}");
        for (day, titles) in &by_day {
            let distinct: BTreeSet<&&str> = titles.iter().collect();
            assert_eq!(
                distinct.len(),
                titles.len(),
                "{day} repeats an angle: {titles:?}"
            );
        }
    }

    #[test]
    fn more_posts_per_day_than_angles_still_plans_rather_than_refusing() {
        // A shortage to surface in the dashboard, not a reason to stop posting.
        let brand = brand();
        let angles =
            select_angles(&brand, &[], &[], at("2026-08-12T09:00:00Z"), 8).expect("angles");
        assert_eq!(angles.len(), 2);
        let cadence = cadence(3, 2, &["09:00", "13:00", "20:00"], chrono_tz::UTC);
        let plan = AutomationPlan::new(&cadence, &brand, &angles);
        let (slots, _) = expand(&plan, &clock()).expect("expand");
        assert_eq!(slots.len(), 6);
    }

    #[test]
    fn a_cadence_longer_than_one_batch_reports_what_it_did_not_plan() {
        // A customer whose three-month automation quietly received a fortnight of content sees a
        // full calendar and finds out in March.
        let brand = brand();
        let angles = four_angles();
        let cadence = cadence(2, 60, &["09:00", "18:00"], chrono_tz::UTC);
        let plan = AutomationPlan::new(&cadence, &brand, &angles);
        let (slots, unplanned) = expand(&plan, &clock()).expect("expand");
        assert_eq!(slots.len(), MAX_PLANNED_POSTS);
        assert_eq!(unplanned, 120 - MAX_PLANNED_POSTS);
    }

    #[test]
    fn slots_come_out_in_publishing_order() {
        let brand = brand();
        let angles = four_angles();
        let cadence = cadence(2, 3, &["18:00", "09:00"], chrono_tz::Europe::Berlin);
        let plan = AutomationPlan::new(&cadence, &brand, &angles);
        let (slots, _) = expand(&plan, &clock()).expect("expand");
        assert!(
            slots.windows(2).all(|pair| pair[0].at < pair[1].at),
            "{slots:?}"
        );
    }

    #[test]
    fn a_cadence_that_has_entirely_passed_is_a_cadence_error_not_an_empty_plan() {
        let brand = brand();
        let angles = four_angles();
        let cadence = cadence(1, 2, &["09:00"], chrono_tz::UTC);
        let plan = AutomationPlan::new(&cadence, &brand, &angles);
        let late = FixedClock::new(at("2026-09-30T09:00:00Z"));
        let error = expand(&plan, &late).expect_err("must refuse");
        assert!(matches!(error, AgentError::Cadence(_)), "{error:?}");
    }

    #[test]
    fn a_workspace_with_nothing_to_say_is_reported_before_the_cadence_is_expanded() {
        let brand = brand();
        let cadence = cadence(1, 3, &["09:00"], chrono_tz::UTC);
        let plan = AutomationPlan::new(&cadence, &brand, &[]);
        assert_eq!(expand(&plan, &clock()), Err(AgentError::NoAngles));
    }

    #[test]
    fn one_slot_in_three_remixes_a_trend_and_the_list_cycles() {
        let brand = brand();
        let angles = four_angles();
        let trends = crate::fixtures::two_trends();
        let cadence = cadence(1, 9, &["09:00"], chrono_tz::UTC);
        let plan = AutomationPlan::new(&cadence, &brand, &angles).trends(&trends);
        let (slots, _) = expand(&plan, &clock()).expect("expand");

        let remixed: Vec<usize> = slots
            .iter()
            .enumerate()
            .filter(|(_, slot)| slot.remix.is_some())
            .map(|(index, _)| index)
            .collect();
        assert_eq!(remixed, vec![0, 3, 6]);
        let titles: Vec<&str> = remixed
            .iter()
            .filter_map(|index| slots[*index].remix.as_ref())
            .map(|remix| remix.trend_title.as_str())
            .collect();
        assert_eq!(
            titles,
            vec![
                "a quiet piano loop",
                "text-first cold open",
                "a quiet piano loop"
            ]
        );
    }

    #[tokio::test]
    async fn a_plan_longer_than_one_batch_never_repeats_a_hook_across_the_chunk_boundary() {
        // Where "it started repeating itself in week two" comes from: each model call is correct on
        // its own and slot 11 opens exactly like slot 4.
        let brand = brand();
        let angles = four_angles();
        let cadence = cadence(1, 14, &["09:00"], chrono_tz::UTC);
        let request = AutomationPlan::new(&cadence, &brand, &angles);

        let chat = crate::fixtures::chat();
        chat.push_json_from(ChatTask::CaptionBatch, &hooks_batch(0..10));
        chat.push_json_from(ChatTask::CaptionBatch, &hooks_batch(10..14));
        let batch = plan(&chat, &request, &clock()).await.expect("plan");

        assert_eq!(batch.len(), 14);
        assert_eq!(
            crate::fixtures::calls_for(&chat, ChatTask::CaptionBatch),
            2,
            "fourteen posts is two calls, not fourteen"
        );
        assert_eq!(
            crate::fixtures::calls_for(&chat, ChatTask::SafetyReview),
            2,
            "and one brand-safety review per batch, not one per post"
        );
        let hooks: BTreeSet<&str> = batch
            .posts
            .iter()
            .map(|post| post.suggestion.caption.as_str())
            .collect();
        assert_eq!(
            hooks.len(),
            14,
            "a hook was reused across the chunk boundary"
        );

        // The second *batch* call was told what the first one used. Selected by task rather than by
        // position, because the safety gate interleaves a review call between the two.
        let second = chat
            .calls()
            .into_iter()
            .filter(|call| call.task == ChatTask::CaptionBatch)
            .nth(1)
            .expect("a second request");
        assert!(
            second.messages[0]
                .content
                .contains("ALREADY USED IN THIS PLAN")
        );
        assert!(
            second.messages[0]
                .content
                .contains("Your homepage already wrote 30 days of video without you")
        );
    }

    #[tokio::test]
    async fn every_planned_post_carries_its_instant_its_local_date_and_a_valid_deck() {
        let brand = brand();
        let angles = four_angles();
        let cadence = cadence(2, 2, &["09:00", "21:00"], chrono_tz::America::New_York);
        let request = AutomationPlan::new(&cadence, &brand, &angles);
        let chat = chat_returning(4);

        let batch = plan(&chat, &request, &clock()).await.expect("plan");
        assert_eq!(batch.len(), 4);
        assert!(!batch.is_empty());
        assert_eq!(batch.unplanned_slots, 0);
        for post in &batch.posts {
            post.suggestion.deck.validate().expect("renderable");
            assert_eq!(
                post.local_date,
                post.scheduled_for
                    .with_timezone(&chrono_tz::America::New_York)
                    .date_naive()
            );
        }
        assert!(
            batch
                .posts
                .windows(2)
                .all(|pair| pair[0].scheduled_for < pair[1].scheduled_for),
            "posts must come back in publishing order"
        );
    }

    #[tokio::test]
    async fn the_history_a_batch_produces_is_what_stops_the_next_batch_starting_over() {
        // Each batch being internally varied is not enough: without feeding this back, tomorrow's
        // generation opens with the same best angle as today's.
        let brand = brand();
        let angles = four_angles();
        // Four days for the four angles, so the assertion depends on the feedback, not on the
        // ranking order.
        let cadence = cadence(1, 4, &["09:00"], chrono_tz::UTC);
        let request = AutomationPlan::new(&cadence, &brand, &angles);
        let batch = plan(&chat_returning(4), &request, &clock())
            .await
            .expect("plan");

        let history = batch.history();
        assert_eq!(history.len(), 4);
        let next = select_angles(&brand, &[], &history, at("2026-08-16T09:00:00Z"), 8);
        assert_eq!(
            next,
            Err(AgentError::NoAngles),
            "everything it used is now on cooldown"
        );
    }

    #[tokio::test]
    async fn a_failure_part_way_through_does_not_leave_half_a_calendar() {
        // A half-planned automation with holes in its calendar is harder to reason about than one
        // that failed, and the suggestions are free to regenerate.
        let brand = brand();
        let angles = four_angles();
        let cadence = cadence(1, 14, &["09:00"], chrono_tz::UTC);
        let request = AutomationPlan::new(&cadence, &brand, &angles);
        let chat = crate::fixtures::chat();
        chat.push_json_from(ChatTask::CaptionBatch, &hooks_batch(0..10));
        chat.push_json_error(ChatTask::CaptionBatch, crate::fixtures::overloaded());

        let error = plan(&chat, &request, &clock())
            .await
            .expect_err("must fail");
        assert_eq!(error, AgentError::Provider(crate::fixtures::overloaded()));
        assert!(error.is_retriable());
    }

    #[test]
    fn a_forced_format_overrides_the_mix_for_every_slot() {
        let brand = brand();
        let angles = four_angles();
        let cadence = cadence(1, 5, &["09:00"], chrono_tz::UTC);
        let plan = AutomationPlan::new(&cadence, &brand, &angles).format(Format::WallOfText);
        let (slots, _) = expand(&plan, &clock()).expect("expand");
        assert!(slots.iter().all(|slot| slot.format == Format::WallOfText));
    }

    #[test]
    fn the_preview_and_the_batch_come_from_the_same_expansion() {
        // The calendar a customer approves has to be the one that gets generated, which only holds
        // while both read the same function.
        let brand = brand();
        let angles = four_angles();
        let cadence = cadence(2, 3, &["09:00", "18:00"], chrono_tz::UTC);
        let plan = AutomationPlan::new(&cadence, &brand, &angles);
        let first = expand(&plan, &clock()).expect("expand");
        for _ in 0..4 {
            assert_eq!(expand(&plan, &clock()).expect("expand"), first);
        }
    }

    #[test]
    fn planning_zero_posts_is_refused_rather_than_returning_an_empty_calendar() {
        let brand = brand();
        let angles = four_angles();
        let cadence = cadence(1, 3, &["09:00"], chrono_tz::UTC);
        let plan = AutomationPlan::new(&cadence, &brand, &angles).max_posts(0);
        assert_eq!(
            expand(&plan, &clock()),
            Err(AgentError::Invalid(
                "an automation must plan at least one post"
            ))
        );
    }
}
