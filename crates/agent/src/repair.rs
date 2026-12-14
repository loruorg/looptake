//! One repair pass for copy that comes back a fixed number of items at a time.
//!
//! A suggestion batch answers every slot once, and a variant call returns exactly the arms the
//! customer asked for. An item that fails [`check_copy`](crate::scripts::lint::check_copy) cannot
//! be dropped: a short batch leaves a slot empty and a short test splits traffic the customer did
//! not ask for. So every item with a hard finding goes back in one call ([`crate::suggest`] and
//! [`crate::variants`] own their prompts), and each rewrite is tried in its item's place through the
//! same assembly as the first reply. A failed call or an unusable reply keeps the originals.

use std::cmp::Reverse;

use looptake_core::SafetyVerdict;

use crate::error::AgentError;
use crate::scripts::lint::Lint;

/// How the repair pass judges one assembled item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Grade {
    /// What the copy check found.
    pub(crate) lint: Lint,
    /// What the deterministic safety screen concluded.
    pub(crate) verdict: SafetyVerdict,
}

impl Grade {
    /// Whether this item should replace `other`: a safety verdict no worse, then fewer hard
    /// findings, then a higher score. A tie keeps `other`, since a rewrite that fixes nothing is
    /// not worth the words it changed.
    fn beats(&self, other: &Self) -> bool {
        let rank = |grade: &Self| (grade.lint.hard_count(), Reverse(grade.lint.score()));
        self.verdict <= other.verdict && rank(self) < rank(other)
    }
}

/// The positions of the items worth a repair call: those with a hard finding.
pub(crate) fn failing(lints: &[Lint]) -> Vec<usize> {
    lints
        .iter()
        .enumerate()
        .filter(|(_, lint)| lint.hard_count() > 0)
        .map(|(position, _)| position)
        .collect()
}

/// Pair each rewrite with the position of the item it rewrites. `asked` maps each id the prompt
/// showed (a slot number, an arm number) to its item's position.
///
/// `None` when the reply names an item that was not sent or names one twice. Such a reply cannot be
/// matched to its items, and a rewrite paired with the wrong item replaces copy nobody asked to
/// change. A reply that leaves an item out is matched without it; that item keeps its original.
pub(crate) fn matched<D>(
    rewrites: impl IntoIterator<Item = (i64, D)>,
    asked: &[(i64, usize)],
) -> Option<Vec<(usize, D)>> {
    let mut out: Vec<(usize, D)> = Vec::new();
    for (id, draft) in rewrites {
        let &(_, position) = asked.iter().find(|(asked_id, _)| *asked_id == id)?;
        if out.iter().any(|(taken, _)| *taken == position) {
            return None;
        }
        out.push((position, draft));
    }
    Some(out)
}

/// Try each rewrite in its item's place, in order, and keep it where the item [`Grade::beats`] the
/// one it replaces. Returns how many were kept.
///
/// `drafts[i]` is what `built[i]` was assembled from. The whole batch is assembled again with the
/// rewrite in place, not just the item, so a rewrite meets every rule the first reply met: the
/// number check, the duplicate check against every other item (including a rewrite kept earlier
/// in this loop), the layout, and any floor on the batch as a whole. One that fails assembly is
/// dropped and its item keeps the copy it had.
pub(crate) fn keep_better<D: Clone, T>(
    drafts: &mut [D],
    built: &mut Vec<T>,
    rewrites: Vec<(usize, D)>,
    assemble: impl Fn(Vec<D>) -> Result<Vec<T>, AgentError>,
    grade: impl Fn(&T) -> Grade,
) -> usize {
    let mut kept = 0;
    for (position, rewrite) in rewrites {
        let mut trial = drafts.to_vec();
        let Some(slot) = trial.get_mut(position) else {
            continue;
        };
        *slot = rewrite;
        let candidate = match assemble(trial.clone()) {
            Ok(candidate) => candidate,
            Err(error) => {
                tracing::debug!(%error, position, "dropping a copy rewrite that failed assembly");
                continue;
            }
        };
        let better = match (candidate.get(position), built.get(position)) {
            (Some(new), Some(old)) => grade(new).beats(&grade(old)),
            _ => false,
        };
        if better {
            drafts.clone_from_slice(&trial);
            *built = candidate;
            kept += 1;
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scripts::lint::{LintFinding, LintKind};

    fn lint(kinds: &[LintKind]) -> Lint {
        Lint::new(
            kinds
                .iter()
                .map(|kind| LintFinding {
                    kind: *kind,
                    message: String::new(),
                    quote: String::new(),
                })
                .collect(),
        )
    }

    fn grade(kinds: &[LintKind], verdict: SafetyVerdict) -> Grade {
        Grade {
            lint: lint(kinds),
            verdict,
        }
    }

    #[test]
    fn fewer_hard_findings_win_then_a_higher_score_and_a_tie_keeps_the_original() {
        let one_hard = grade(&[LintKind::EmDash], SafetyVerdict::Pass);
        let two_hard = grade(
            &[LintKind::EmDash, LintKind::Semicolon],
            SafetyVerdict::Pass,
        );
        let clean = grade(&[], SafetyVerdict::Pass);
        let one_hard_one_soft = grade(&[LintKind::EmDash, LintKind::Length], SafetyVerdict::Pass);

        assert!(one_hard.beats(&two_hard));
        assert!(clean.beats(&one_hard));
        assert!(!two_hard.beats(&one_hard));
        assert!(
            one_hard.beats(&one_hard_one_soft),
            "same hard count, higher score"
        );
        assert!(!one_hard.beats(&one_hard.clone()), "a tie is not progress");
    }

    #[test]
    fn a_rewrite_the_safety_screen_likes_less_never_wins() {
        // The repair fixes style. A clean line that the screen now flags or withholds traded a
        // style problem for a brand-safety one.
        let original = grade(&[LintKind::EmDash], SafetyVerdict::Pass);
        assert!(!grade(&[], SafetyVerdict::Flagged).beats(&original));
        assert!(!grade(&[], SafetyVerdict::Withheld).beats(&original));
        let withheld = grade(&[LintKind::EmDash], SafetyVerdict::Withheld);
        assert!(grade(&[], SafetyVerdict::Pass).beats(&withheld));
    }

    #[test]
    fn only_items_with_a_hard_finding_are_sent_back() {
        let lints = [
            lint(&[]),
            lint(&[LintKind::Length]),
            lint(&[LintKind::BannedWord]),
            lint(&[LintKind::Filler, LintKind::Length]),
        ];
        assert_eq!(failing(&lints), vec![2, 3]);
    }

    #[test]
    fn a_reply_is_matched_by_id_and_refused_whole_when_an_id_is_unknown_or_repeated() {
        let asked = [(4, 1), (7, 3)];
        assert_eq!(
            matched([(7, "b"), (4, "a")], &asked),
            Some(vec![(3, "b"), (1, "a")])
        );
        assert_eq!(
            matched([(7, "b")], &asked),
            Some(vec![(3, "b")]),
            "a missing item keeps its original"
        );
        assert_eq!(matched([(4, "a"), (5, "x")], &asked), None);
        assert_eq!(matched([(4, "a"), (4, "again")], &asked), None);
    }

    /// Items are words; an item fails the check when it says "seamless", and a batch with two equal
    /// items does not assemble.
    fn assemble(drafts: Vec<&'static str>) -> Result<Vec<&'static str>, AgentError> {
        let mut seen: Vec<&str> = Vec::new();
        for draft in &drafts {
            if seen.contains(draft) {
                return Err(AgentError::DuplicateHook {
                    hook: (*draft).to_owned(),
                });
            }
            seen.push(draft);
        }
        Ok(drafts)
    }

    fn graded(item: &&str) -> Grade {
        let kinds: &[LintKind] = if item.contains("seamless") {
            &[LintKind::BannedWord]
        } else {
            &[]
        };
        grade(kinds, SafetyVerdict::Pass)
    }

    #[test]
    fn a_rewrite_is_kept_only_where_the_whole_batch_still_assembles_and_the_item_improves() {
        let mut drafts = vec!["seamless one", "two", "seamless three", "seamless four"];
        let mut built = drafts.clone();
        let kept = keep_better(
            &mut drafts,
            &mut built,
            vec![
                // Fixed: kept.
                (0, "one"),
                // Collides with an item that stays: the batch does not assemble.
                (2, "two"),
                // Still fails: a tie keeps the original.
                (3, "seamless 4"),
            ],
            assemble,
            graded,
        );
        assert_eq!(kept, 1);
        assert_eq!(built, vec!["one", "two", "seamless three", "seamless four"]);
        assert_eq!(drafts, built);
    }

    #[test]
    fn a_rewrite_kept_earlier_is_part_of_the_batch_the_next_one_must_assemble_with() {
        let mut drafts = vec!["seamless a", "seamless b"];
        let mut built = drafts.clone();
        let kept = keep_better(
            &mut drafts,
            &mut built,
            vec![(0, "same"), (1, "same")],
            assemble,
            graded,
        );
        assert_eq!(kept, 1);
        assert_eq!(built, vec!["same", "seamless b"]);
    }
}
