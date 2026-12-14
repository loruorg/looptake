//! Generated suggestions: what the agent proposed, before a human has said yes.
//!
//! The listing excludes automation-owned suggestions: those are reviewed inside the automation, and
//! `0012`'s partial index on `automation_id is null` serves this query. Accepting writes the status
//! and the content id in one guarded UPDATE. A null `safety_review` means nothing generated the row
//! (see [`Generation::withholding`]). [`accept`] enforces the brand-safety gate itself. `caption`
//! (on-screen) and `post_caption` (platform body) are written separately and diverge.

use chrono::{DateTime, Utc};
use looptake_core::{
    AutomationId, ContentId, Deck, Format, GenerationId, GenerationStatus, InfluencerId,
    SafetyReview, WorkspaceId,
};

use crate::error::{DbError, Result};
use crate::page::{Page, Paginated};
use crate::pool::TeamScope;
use crate::row::RowExt as _;

/// The bounds `0012` puts on the hook score.
///
/// A score out of range is refused at the INSERT, not sorted to the top of the review UI.
pub const MIN_SCORE: i32 = 0;
/// The upper bound of the hook score.
pub const MAX_SCORE: i32 = 100;

/// A suggestion as stored.
#[derive(Debug, Clone, PartialEq)]
pub struct Generation {
    /// The suggestion's id.
    pub id: GenerationId,
    /// The workspace it was generated for.
    pub workspace_id: WorkspaceId,
    /// Which of the eighteen formats.
    pub format: Format,
    /// On-screen text.
    pub caption: String,
    /// The platform body. See the module docs for why this is separate.
    pub post_caption: String,
    /// Tags, in the order the generator ranked them.
    pub hashtags: Vec<String>,
    /// Why the generator proposed this, in its own words. Shown in review.
    pub why: Option<String>,
    /// Which brand angle it came from.
    pub angle: Option<String>,
    /// The render blueprint. `None` for Studio formats, which have no deck until the provider
    /// returns media.
    pub deck: Option<Deck>,
    /// Where the suggestion is.
    pub status: GenerationStatus,
    /// The automation that produced it, if any.
    pub automation_id: Option<AutomationId>,
    /// The influencer it features, if any.
    pub influencer_id: Option<InfluencerId>,
    /// The suggestion this was remixed from.
    pub remix_source_id: Option<GenerationId>,
    /// 0-100 hook score.
    pub score: Option<i32>,
    /// What the brand-safety gate found. `None` for a row nothing generated — see the module docs.
    pub review: Option<SafetyReview>,
    /// The content row accepting it produced.
    pub content_id: Option<ContentId>,
    /// When it was created.
    pub created_at: DateTime<Utc>,
    /// When it last changed.
    pub updated_at: DateTime<Utc>,
}

impl Generation {
    /// The finding that bars this suggestion from being accepted, if one did.
    ///
    /// The one accessor for this question. The predicate is
    /// [`looptake_core::SafetyReview::withholding`].
    ///
    /// Returns the finding, not a `bool`: [`accept`] puts the rule in the refusal, and `apps/api`'s
    /// `accepted_or_withheld` logs the rule and the origin.
    ///
    /// A row with no review is not withheld.
    #[must_use]
    pub fn withholding(&self) -> Option<&looptake_core::SafetyFinding> {
        self.review
            .as_ref()
            .and_then(looptake_core::SafetyReview::withholding)
    }
}

/// What a new suggestion needs.
#[derive(Debug, Clone)]
pub struct NewGeneration {
    /// The id the caller minted.
    pub id: GenerationId,
    /// The workspace.
    pub workspace_id: WorkspaceId,
    /// The format.
    pub format: Format,
    /// On-screen text.
    pub caption: String,
    /// Platform body.
    pub post_caption: String,
    /// Tags.
    pub hashtags: Vec<String>,
    /// The generator's reasoning.
    pub why: Option<String>,
    /// The brand angle.
    pub angle: Option<String>,
    /// The render blueprint, when the format has one.
    pub deck: Option<Deck>,
    /// The owning automation, when this came from a batch.
    pub automation_id: Option<AutomationId>,
    /// The influencer featured.
    pub influencer_id: Option<InfluencerId>,
    /// What this was remixed from.
    pub remix_source_id: Option<GenerationId>,
    /// Hook score.
    pub score: Option<i32>,
    /// The brand-safety review, for a row the generator produced.
    pub review: Option<SafetyReview>,
}

/// The column list the statements below are checked against by a test.
#[cfg(test)]
const COLUMNS: &str = "\
id, workspace_id, format, caption, post_caption, hashtags, why, angle, deck, status,
automation_id, influencer_id, remix_source_id, score, safety_review, content_id, created_at,
updated_at";

const INSERT_GENERATION: &str = "\
insert into generations (id, team_id, workspace_id, format, caption, post_caption, hashtags, why,
                         angle, deck, automation_id, influencer_id, remix_source_id, score,
                         safety_review)
values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15)
returning id, workspace_id, format, caption, post_caption, hashtags, why, angle, deck, status,
          automation_id, influencer_id, remix_source_id, score, safety_review, content_id,
          created_at, updated_at";

// `automation_id is null` is not optional: it is the predicate of `generations_listing_idx`.
const SELECT_REVIEW_QUEUE: &str = "\
select id, workspace_id, format, caption, post_caption, hashtags, why, angle, deck, status,
       automation_id, influencer_id, remix_source_id, score, safety_review, content_id, created_at,
       updated_at
  from generations
 where workspace_id = $1
   and automation_id is null
   and ($2::text is null or status = $2)
   and ($3::text is null or format = $3)
 order by created_at desc, id desc
 limit $4 offset $5";

const COUNT_REVIEW_QUEUE: &str = "\
select count(*) from generations
 where workspace_id = $1
   and automation_id is null
   and ($2::text is null or status = $2)
   and ($3::text is null or format = $3)";

// Oldest first: the only reader, `AutomationStore::reviewed`, promises oldest first, and
// `apps/worker/src/jobs/launch.rs` zips it against ascending slots. The order decides which
// suggestions are scheduled when there are more than slots.
//
// `status = 'pending'` is in the statement because `$2` is a count of slots still to fill; filtering
// after the `limit` would spend the window on rows already scheduled. Not a parameter: this read has
// one meaning.
const SELECT_PENDING_FOR_AUTOMATION: &str = "\
select id, workspace_id, format, caption, post_caption, hashtags, why, angle, deck, status,
       automation_id, influencer_id, remix_source_id, score, safety_review, content_id, created_at,
       updated_at
  from generations
 where automation_id = $1
   and status = 'pending'
 order by created_at, id
 limit $2 offset $3";

// The same predicate, so `total` describes the same result set.
const COUNT_PENDING_FOR_AUTOMATION: &str = "\
select count(*) from generations where automation_id = $1 and status = 'pending'";

const SELECT_GENERATION: &str = "\
select id, workspace_id, format, caption, post_caption, hashtags, why, angle, deck, status,
       automation_id, influencer_id, remix_source_id, score, safety_review, content_id, created_at,
       updated_at
  from generations
 where id = $1";

const ACCEPT_GENERATION: &str = "\
update generations set status = 'accepted', content_id = $2
 where id = $1 and status = 'pending'
returning id, workspace_id, format, caption, post_caption, hashtags, why, angle, deck, status,
          automation_id, influencer_id, remix_source_id, score, safety_review, content_id,
          created_at, updated_at";

const SET_STATUS: &str = "\
update generations set status = $3
 where id = $1 and status = $2
returning id, workspace_id, format, caption, post_caption, hashtags, why, angle, deck, status,
          automation_id, influencer_id, remix_source_id, score, safety_review, content_id,
          created_at, updated_at";

const UPDATE_DECK: &str = "update generations set deck = $2 where id = $1 returning id";

fn map(row: &sqlx::postgres::PgRow) -> Result<Generation> {
    Ok(Generation {
        id: row.id("id")?,
        workspace_id: row.id("workspace_id")?,
        format: row.wire("format")?,
        caption: row.col("caption")?,
        post_caption: row.col("post_caption")?,
        hashtags: row.col("hashtags")?,
        why: row.col("why")?,
        angle: row.col("angle")?,
        deck: row.opt_json("deck")?,
        status: row.wire("status")?,
        automation_id: row.opt_id("automation_id")?,
        influencer_id: row.opt_id("influencer_id")?,
        remix_source_id: row.opt_id("remix_source_id")?,
        score: row.col("score")?,
        review: row.opt_json("safety_review")?,
        content_id: row.opt_id("content_id")?,
        created_at: row.col("created_at")?,
        updated_at: row.col("updated_at")?,
    })
}

/// Encode a deck for its column, validating it first.
///
/// Validated here so an impossible timeline is refused before usage is held, not at render
/// time.
fn encode_deck(deck: Option<&Deck>) -> Result<Option<serde_json::Value>> {
    let Some(deck) = deck else { return Ok(None) };
    deck.validate()?;
    serde_json::to_value(deck)
        .map(Some)
        .map_err(|err| DbError::decode("deck", err))
}

/// Encode a review for its column.
///
/// No validation: `SafetyReview` cannot hold an invalid state, and it recomputes its verdict on
/// read.
fn encode_review(review: Option<&SafetyReview>) -> Result<Option<serde_json::Value>> {
    let Some(review) = review else {
        return Ok(None);
    };
    serde_json::to_value(review)
        .map(Some)
        .map_err(|err| DbError::decode("safety_review", err))
}

fn check_score(score: Option<i32>) -> Result<()> {
    if let Some(score) = score
        && !(MIN_SCORE..=MAX_SCORE).contains(&score)
    {
        return Err(DbError::InvalidRow {
            detail: format!("a hook score must be {MIN_SCORE}..={MAX_SCORE}, got {score}"),
        });
    }
    Ok(())
}

/// Record one suggestion.
pub async fn create(scope: &mut TeamScope<'_>, new: &NewGeneration) -> Result<Generation> {
    check_score(new.score)?;
    let deck = encode_deck(new.deck.as_ref())?;
    let review = encode_review(new.review.as_ref())?;

    let row = sqlx::query(INSERT_GENERATION)
        .bind(new.id.as_uuid())
        .bind(scope.team().as_uuid())
        .bind(new.workspace_id.as_uuid())
        .bind(new.format.as_str())
        .bind(&new.caption)
        .bind(&new.post_caption)
        .bind(&new.hashtags)
        .bind(new.why.as_deref())
        .bind(new.angle.as_deref())
        .bind(deck)
        .bind(new.automation_id.map(AutomationId::as_uuid))
        .bind(new.influencer_id.map(InfluencerId::as_uuid))
        .bind(new.remix_source_id.map(GenerationId::as_uuid))
        .bind(new.score)
        .bind(review)
        .fetch_one(scope.conn())
        .await?;
    map(&row)
}

/// Record a batch, in the caller's transaction.
///
/// One statement per row rather than `unnest` arrays: a batch is tens of rows on an open
/// transaction, and per-row binds keep column order checkable.
///
/// All-or-nothing: the caller's transaction rolls back on the first failure.
pub async fn create_many(
    scope: &mut TeamScope<'_>,
    batch: &[NewGeneration],
) -> Result<Vec<Generation>> {
    let mut created = Vec::with_capacity(batch.len());
    for new in batch {
        created.push(create(scope, new).await?);
    }
    Ok(created)
}

/// The review queue: a page of suggestions that belong to no automation.
pub async fn list(
    scope: &mut TeamScope<'_>,
    workspace_id: WorkspaceId,
    status: Option<GenerationStatus>,
    format: Option<Format>,
    page: Page,
) -> Result<Paginated<Generation>> {
    let total: i64 = sqlx::query(COUNT_REVIEW_QUEUE)
        .bind(workspace_id.as_uuid())
        .bind(status.map(GenerationStatus::as_str))
        .bind(format.map(Format::as_str))
        .fetch_one(scope.conn())
        .await?
        .col("count")?;

    let query = sqlx::query(SELECT_REVIEW_QUEUE)
        .bind(workspace_id.as_uuid())
        .bind(status.map(GenerationStatus::as_str))
        .bind(format.map(Format::as_str));
    let rows = page.bind(query).fetch_all(scope.conn()).await?;

    Ok(Paginated::new(
        rows.iter().map(map).collect::<Result<Vec<_>>>()?,
        total,
        page,
    ))
}

/// The suggestions in one automation's batch that nobody has scheduled yet, oldest first.
///
/// The filter decides what `page` means: its caller asks how many suggestions it can still
/// place. See [`SELECT_PENDING_FOR_AUTOMATION`].
pub async fn list_pending_for_automation(
    scope: &mut TeamScope<'_>,
    automation_id: AutomationId,
    page: Page,
) -> Result<Paginated<Generation>> {
    let total: i64 = sqlx::query(COUNT_PENDING_FOR_AUTOMATION)
        .bind(automation_id.as_uuid())
        .fetch_one(scope.conn())
        .await?
        .col("count")?;

    let query = sqlx::query(SELECT_PENDING_FOR_AUTOMATION).bind(automation_id.as_uuid());
    let rows = page.bind(query).fetch_all(scope.conn()).await?;

    Ok(Paginated::new(
        rows.iter().map(map).collect::<Result<Vec<_>>>()?,
        total,
        page,
    ))
}

/// One suggestion.
pub async fn fetch(scope: &mut TeamScope<'_>, id: GenerationId) -> Result<Generation> {
    let row = sqlx::query(SELECT_GENERATION)
        .bind(id.as_uuid())
        .fetch_one(scope.conn())
        .await?;
    map(&row)
}

/// Accept a suggestion and attach the content it produced.
///
/// Returns [`DbError::NotFound`] when the suggestion does not exist *or* is no longer `pending`;
/// the caller's next move is the same. The content row must already exist (`generations_content_fk`).
///
/// The brand-safety gate is enforced here, because every path that turns a suggestion into content
/// runs this function.
///
/// The check is Rust, not a `where` clause: [`looptake_core::SafetyReview::withholding`] folds the
/// findings, and `0029` does not trust the stored `verdict`. A withheld suggestion gets its own error
/// with the rule, not [`DbError::NotFound`].
///
/// # Errors
///
/// [`DbError::Withheld`] when the review withheld it, [`DbError::NotFound`] when there is no
/// `pending` row to accept.
pub async fn accept(
    scope: &mut TeamScope<'_>,
    id: GenerationId,
    content_id: ContentId,
) -> Result<Generation> {
    let subject = sqlx::query(SELECT_GENERATION)
        .bind(id.as_uuid())
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    let subject = map(&subject)?;
    if let Some(finding) = subject.withholding() {
        return Err(DbError::Withheld { rule: finding.rule });
    }

    let row = sqlx::query(ACCEPT_GENERATION)
        .bind(id.as_uuid())
        .bind(content_id.as_uuid())
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    map(&row)
}

/// Move a suggestion between states.
///
/// Guarded twice: the machine refuses forbidden moves, and `where status = $2` refuses a move
/// somebody else already made. `scheduled` is terminal, so a suggestion cannot be scheduled twice.
pub async fn set_status(
    scope: &mut TeamScope<'_>,
    id: GenerationId,
    from: GenerationStatus,
    to: GenerationStatus,
) -> Result<Generation> {
    from.transition_to(to)?;
    let row = sqlx::query(SET_STATUS)
        .bind(id.as_uuid())
        .bind(from.as_str())
        .bind(to.as_str())
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    map(&row)
}

/// Attach or replace the render blueprint. The deck is validated first, for the reason
/// [`encode_deck`] gives.
///
/// Has no caller on purpose. A Studio suggestion has no deck; attaching one would make accept queue a
/// local render over the video the provider made (see [`crate::content::set_deck`]). An edited deck
/// is a new row.
pub async fn set_deck(
    scope: &mut TeamScope<'_>,
    id: GenerationId,
    deck: Option<&Deck>,
) -> Result<bool> {
    let encoded = encode_deck(deck)?;
    let row = sqlx::query(UPDATE_DECK)
        .bind(id.as_uuid())
        .bind(encoded)
        .fetch_optional(scope.conn())
        .await?;
    Ok(row.is_some())
}

#[cfg(test)]
mod tests {
    use super::*;
    use looptake_core::Ratio;

    #[test]
    fn the_review_queue_matches_the_partial_index_it_was_built_for() {
        // `0012` indexes the review queue `where automation_id is null`.
        let migration = include_str!("../migrations/0012_generations.sql");
        assert!(migration.contains("where automation_id is null"));
        assert!(
            SELECT_REVIEW_QUEUE.contains("automation_id is null"),
            "{SELECT_REVIEW_QUEUE}"
        );
        assert!(
            COUNT_REVIEW_QUEUE.contains("automation_id is null"),
            "{COUNT_REVIEW_QUEUE}"
        );
    }

    #[test]
    fn accepting_writes_the_status_and_the_content_id_together() {
        // An `accepted` row with no `content_id` renders nothing and looks fine.
        assert!(
            ACCEPT_GENERATION.contains("status = 'accepted'"),
            "{ACCEPT_GENERATION}"
        );
        assert!(
            ACCEPT_GENERATION.contains("content_id = $2"),
            "{ACCEPT_GENERATION}"
        );
        assert!(
            ACCEPT_GENERATION.contains("and status = 'pending'"),
            "{ACCEPT_GENERATION}"
        );
    }

    #[test]
    fn a_scheduled_suggestion_cannot_be_scheduled_again() {
        // `scheduled` is terminal in the domain machine.
        assert!(GenerationStatus::Scheduled.is_terminal());
        assert!(GenerationStatus::Pending.can_transition_to(GenerationStatus::Accepted));
        assert!(GenerationStatus::Accepted.can_transition_to(GenerationStatus::Scheduled));
        assert!(!GenerationStatus::Accepted.can_transition_to(GenerationStatus::Pending));
    }

    #[test]
    fn a_score_outside_the_range_never_reaches_the_column() {
        // The constraint error would not say which value the model returned.
        assert!(check_score(None).is_ok());
        assert!(check_score(Some(0)).is_ok());
        assert!(check_score(Some(100)).is_ok());
        let err = check_score(Some(101)).expect_err("must reject");
        assert!(err.to_string().contains("101"), "{err}");
        assert!(check_score(Some(-1)).is_err());

        let migration = include_str!("../migrations/0012_generations.sql");
        assert!(migration.contains("score >= 0 and score <= 100"));
    }

    #[test]
    fn an_invalid_deck_is_refused_before_it_is_stored() {
        // A deck the renderer refuses must not be stored and charged for.
        let good = Deck::new(Ratio::R9x16, 8_000, 30);
        assert!(
            encode_deck(Some(&good))
                .expect("valid deck encodes")
                .is_some()
        );
        assert!(encode_deck(None).expect("no deck is fine").is_none());

        let mut broken = good.clone();
        broken.duration_ms = 0;
        broken.slides.clear();
        let err = encode_deck(Some(&broken)).expect_err("must refuse");
        assert_eq!(
            err.api_error_type(),
            looptake_core::ApiErrorType::InvalidInput
        );
    }

    #[test]
    fn a_stored_deck_round_trips_through_its_column() {
        // The render pipeline is keyed on the deck's content hash.
        let deck = Deck::new(Ratio::R9x16, 6_000, 30);
        let encoded = encode_deck(Some(&deck)).expect("encodes").expect("is some");
        let back: Deck = serde_json::from_value(encoded).expect("decodes");
        assert_eq!(back.content_hash(), deck.content_hash());
    }

    #[test]
    fn the_listing_and_the_count_share_their_filters() {
        for filter in [
            "workspace_id = $1",
            "automation_id is null",
            "($2::text is null or status = $2)",
            "($3::text is null or format = $3)",
        ] {
            assert!(
                SELECT_REVIEW_QUEUE.contains(filter),
                "{filter} missing from the listing"
            );
            assert!(
                COUNT_REVIEW_QUEUE.contains(filter),
                "{filter} missing from the count"
            );
        }
    }

    #[test]
    fn a_review_round_trips_and_a_row_nothing_generated_is_not_withheld() {
        use looptake_core::{SafetyFinding, SafetyRule, SafetySeverity};

        // `0029` is nullable: a deck the customer posted directly was never reviewed and must not be
        // blocked.
        assert!(encode_review(None).expect("no review is fine").is_none());

        let review = SafetyReview::new(vec![SafetyFinding::rule(
            SafetyRule::Impersonation,
            SafetySeverity::Withhold,
            "Dr Chen recommends it",
            "names somebody the brand context never mentions",
        )]);
        let encoded = encode_review(Some(&review))
            .expect("encodes")
            .expect("is some");
        assert_eq!(encoded["verdict"], serde_json::json!("withheld"));
        let back: SafetyReview = serde_json::from_value(encoded).expect("decodes");
        assert_eq!(back, review);
        assert!(back.is_withheld());
    }

    /// A suggestion with the review under test and defaults everywhere else.
    fn reviewed(review: Option<SafetyReview>) -> Generation {
        Generation {
            id: GenerationId::from_uuid(uuid::Uuid::from_u128(0x9e1)),
            workspace_id: WorkspaceId::from_uuid(uuid::Uuid::from_u128(0x9e2)),
            format: Format::WallOfText,
            caption: "A hook".to_owned(),
            post_caption: "A body".to_owned(),
            hashtags: Vec::new(),
            why: None,
            angle: None,
            deck: None,
            status: GenerationStatus::Pending,
            automation_id: None,
            influencer_id: None,
            remix_source_id: None,
            score: None,
            review,
            content_id: None,
            created_at: DateTime::UNIX_EPOCH,
            updated_at: DateTime::UNIX_EPOCH,
        }
    }

    #[test]
    fn the_predicate_the_accept_refuses_on_blocks_a_withholding_finding_and_nothing_else() {
        use looptake_core::{SafetyFinding, SafetyRule, SafetySeverity};

        // The decision [`accept`] makes before its `update`. A row with no review and a review with
        // only a flag must not block.
        //
        // No test runs `accept` against Postgres; this asserts the predicate only.
        assert!(reviewed(None).withholding().is_none());

        let flagged = SafetyReview::new(vec![SafetyFinding::rule(
            SafetyRule::RegulatedClaim,
            SafetySeverity::Flag,
            "cleans up your backlog",
            "a metaphor from a project tool, not a health claim",
        )]);
        assert!(
            reviewed(Some(flagged)).withholding().is_none(),
            "a flag is not a block; a gate that fired on ordinary copy would be switched off"
        );

        let withheld = SafetyReview::new(vec![SafetyFinding::rule(
            SafetyRule::Impersonation,
            SafetySeverity::Withhold,
            "Dr Chen recommends it",
            "names somebody the brand context never mentions",
        )]);
        let subject = reviewed(Some(withheld));
        let finding = subject.withholding().expect("the block");
        assert_eq!(finding.rule, SafetyRule::Impersonation);

        // The refusal is a 409 carrying the rule.
        let error = DbError::Withheld { rule: finding.rule };
        assert_eq!(
            error.api_error_type(),
            looptake_core::ApiErrorType::Conflict,
            "not a 404: telling a customer their suggestion does not exist while they are looking \
             at it is the defect the `extend` handler was fixed for"
        );
        assert!(!error.is_retriable(), "the same copy is refused every time");
    }

    #[test]
    fn the_accept_statement_does_not_second_guess_the_gate_in_sql() {
        // `0029` recomputes the verdict from the findings; SQL must not gate on the stored `verdict`.
        //
        // Asserted on the predicate only: `safety_review` belongs in the `returning` list.
        let predicate = ACCEPT_GENERATION
            .split("where")
            .nth(1)
            .and_then(|tail| tail.split("returning").next())
            .expect("the accept has a where clause and a returning list");
        assert!(
            !predicate.contains("safety_review"),
            "the gate moved into SQL: {predicate}"
        );
        assert_eq!(
            predicate.split_whitespace().collect::<Vec<_>>().join(" "),
            "id = $1 and status = 'pending'"
        );
        let migration = include_str!("../migrations/0029_generation_safety_review.sql");
        assert!(
            migration.contains("recomputes the verdict from the findings"),
            "the argument this test rests on has left the migration"
        );
    }

    #[test]
    fn the_accept_consults_the_gate_before_it_writes() {
        // Structural check that `accept` consults the gate before its `update`. No test runs it
        // against Postgres.
        let source = include_str!("generations.rs");
        let body = source
            .split("pub async fn accept(")
            .nth(1)
            .and_then(|tail| tail.split("\n}\n").next())
            .expect("`accept` is still a function in this file");

        let guard = body
            .find("withholding()")
            .expect("`accept` no longer consults the brand-safety gate");
        assert!(
            body.contains("DbError::Withheld"),
            "`accept` consults the gate and does not refuse on it"
        );
        let update = body
            .find("ACCEPT_GENERATION")
            .expect("`accept` no longer runs its update");
        assert!(
            guard < update,
            "the gate must be consulted before the row is accepted, not after"
        );
    }

    #[test]
    fn the_column_list_and_the_mapper_agree() {
        for column in COLUMNS.split(',').map(str::trim) {
            assert!(
                SELECT_GENERATION.contains(column),
                "`{column}` missing from the read"
            );
            assert!(
                INSERT_GENERATION.contains(column),
                "`{column}` missing from the insert"
            );
        }
    }

    #[test]
    fn the_review_queue_takes_an_offset_so_its_order_has_to_be_total() {
        // A batch shares one `created_at` (transaction time), so `id` must break the tie for paging.
        assert!(
            SELECT_REVIEW_QUEUE.contains("order by created_at desc, id desc"),
            "{SELECT_REVIEW_QUEUE}"
        );
        assert!(
            SELECT_REVIEW_QUEUE.contains("limit $4 offset $5"),
            "{SELECT_REVIEW_QUEUE}"
        );
    }

    #[test]
    fn the_automation_batch_is_read_oldest_first_because_that_is_what_its_reader_promises() {
        // The port contract promises oldest first; `launch.rs` zips this list against ascending
        // slots. The contract is read off disk so an edit to either half fails here.
        const CONTRACT: &str = include_str!("../../../apps/worker/src/ports.rs");
        assert!(
            CONTRACT.contains("The suggestions this automation is still holding, oldest first."),
            "`AutomationStore::reviewed` no longer promises oldest first, and this statement was \
             written to implement that sentence: one of the two has to move, deliberately"
        );
        assert!(
            SELECT_PENDING_FOR_AUTOMATION.contains("order by created_at, id"),
            "oldest first, and with a tiebreak because a batch shares one `created_at` exactly: \
             {SELECT_PENDING_FOR_AUTOMATION}"
        );
        assert!(
            !SELECT_PENDING_FOR_AUTOMATION.contains("created_at desc"),
            "the listing convention is not this statement's contract: \
             {SELECT_PENDING_FOR_AUTOMATION}"
        );
    }

    #[test]
    fn the_automation_window_counts_the_suggestions_that_can_still_be_placed() {
        // `$2` is the number of free slots, so the `limit` must apply after the pending filter.
        // The contract is read off disk so an edit to either half fails here.
        const CONTRACT: &str = include_str!("../../../apps/worker/src/ports.rs");
        assert!(
            CONTRACT.contains("This filter is the launcher's idempotency"),
            "`AutomationStore::reviewed` no longer calls the pending filter its idempotency, and \
             this statement owns that filter on its behalf: one of the two has to move, \
             deliberately"
        );
        for sql in [SELECT_PENDING_FOR_AUTOMATION, COUNT_PENDING_FOR_AUTOMATION] {
            assert!(
                sql.contains("status = 'pending'"),
                "the window has to be over the placeable rows, not over the batch: {sql}"
            );
        }
        // The count carries the same filter as the page.
        assert!(
            SELECT_PENDING_FOR_AUTOMATION.contains("limit $2 offset $3"),
            "{SELECT_PENDING_FOR_AUTOMATION}"
        );
    }

    #[test]
    fn no_statement_repeats_the_tenant_predicate() {
        for sql in [
            SELECT_REVIEW_QUEUE,
            SELECT_GENERATION,
            ACCEPT_GENERATION,
            SET_STATUS,
        ] {
            assert!(
                !sql.contains("team_id"),
                "the policy filters, not the statement: {sql}"
            );
        }
        assert!(
            INSERT_GENERATION.contains("team_id"),
            "the insert must stamp it"
        );
    }
}
