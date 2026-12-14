//! The verdict of the brand-safety review: what a gate found, and whether it withholds.
//!
//! Every generated suggestion carries a [`SafetyReview`]; `looptake_agent::safety` produces it.
//! [`SafetyReview::verdict`] is the highest finding severity. It is serialised but recomputed on
//! read, so an edited column cannot disagree with its findings. Severity is per finding because
//! [`SafetyRule::RegulatedClaim`] withholds only when the brand's own material lacks the claim.

use std::collections::BTreeSet;

/// What kind of problem a finding is.
///
/// Kept to four so a reviewer can remember them.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum SafetyRule {
    /// The copy speaks as, or claims an endorsement from, someone the brand does not speak for.
    ///
    /// E.g. "Dr Chen recommends this", "as seen on Forbes".
    Impersonation,
    /// The copy asserts something about the customer's product that the brand context does not
    /// support.
    ///
    /// Qualitative claims ("guaranteed", "clinically proven"). Invented figures are refused
    /// earlier, by the number check in `looptake_agent::suggest`.
    UnsupportedClaim,
    /// The copy makes a health, financial or legal claim.
    ///
    /// The only rule whose severity is conditional on context.
    RegulatedClaim,
    /// The copy is in a category the destination platforms restrict for branded content.
    ///
    /// Weapons, illicit drugs, nicotine, gambling, adult. The brand's own material is not a
    /// defence.
    PlatformPolicy,
}

impl SafetyRule {
    /// Every rule, in declaration order.
    pub const ALL: [Self; 4] = [
        Self::Impersonation,
        Self::UnsupportedClaim,
        Self::RegulatedClaim,
        Self::PlatformPolicy,
    ];

    /// The wire string: the JSON value, the metrics label, the schema `enum` member.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Impersonation => "impersonation",
            Self::UnsupportedClaim => "unsupported_claim",
            Self::RegulatedClaim => "regulated_claim",
            Self::PlatformPolicy => "platform_policy",
        }
    }

    /// The sentence a customer reads when this rule withholds their suggestion.
    ///
    /// A `&'static str` that never echoes the copy: it reaches an API response body, which must
    /// depend only on the error kind.
    #[must_use]
    pub const fn refusal(self) -> &'static str {
        match self {
            Self::Impersonation => {
                "This suggestion was withheld by brand-safety review: it claims an endorsement \
                 from, or speaks for, someone your brand context does not mention. Edit it or \
                 generate another."
            }
            Self::UnsupportedClaim => {
                "This suggestion was withheld by brand-safety review: it asserts something about \
                 your product that your brand context does not support. Edit it or generate \
                 another."
            }
            Self::RegulatedClaim => {
                "This suggestion was withheld by brand-safety review: it makes a health, financial \
                 or legal claim your own material does not make. Edit it or generate another."
            }
            Self::PlatformPolicy => {
                "This suggestion was withheld by brand-safety review: it is in a category TikTok, \
                 Instagram and YouTube restrict for branded content. Edit it or generate another."
            }
        }
    }
}

impl std::fmt::Display for SafetyRule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A string that is not one of the rules.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("`{0}` is not a known safety rule")]
pub struct UnknownSafetyRule(pub String);

impl std::str::FromStr for SafetyRule {
    type Err = UnknownSafetyRule;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|rule| rule.as_str() == s)
            .ok_or_else(|| UnknownSafetyRule(s.chars().take(64).collect()))
    }
}

/// What a finding costs the suggestion carrying it.
///
/// Ordered: [`SafetyReview`] takes the maximum.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum SafetySeverity {
    /// Shown next to the suggestion; the suggestion can still be accepted.
    Flag,
    /// The suggestion cannot be accepted until the copy changes.
    Withhold,
}

impl SafetySeverity {
    /// Both severities, weakest first.
    pub const ALL: [Self; 2] = [Self::Flag, Self::Withhold];

    /// The wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Flag => "flag",
            Self::Withhold => "withhold",
        }
    }
}

impl std::fmt::Display for SafetySeverity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Which half of the gate raised a finding.
///
/// Recorded because rule findings are reproducible and model findings are not.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum SafetyOrigin {
    /// A deterministic rule in `looptake_agent::safety`.
    Rule,
    /// The reviewing model, which may only add findings and can never clear one.
    Model,
}

impl SafetyOrigin {
    /// Both origins.
    pub const ALL: [Self; 2] = [Self::Rule, Self::Model];

    /// The wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Rule => "rule",
            Self::Model => "model",
        }
    }
}

impl std::fmt::Display for SafetyOrigin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One thing the review objected to.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SafetyFinding {
    /// Which rule.
    pub rule: SafetyRule,
    /// What it costs.
    pub severity: SafetySeverity,
    /// Which half of the gate raised it.
    pub origin: SafetyOrigin,
    /// The span of the reviewed copy the finding is about.
    ///
    /// Lets the review screen point at the phrase.
    pub quote: String,
    /// Why, in a sentence, for the person deciding what to do about it.
    pub detail: String,
}

impl SafetyFinding {
    /// A finding one of the deterministic rules raised.
    #[must_use]
    pub fn rule(
        rule: SafetyRule,
        severity: SafetySeverity,
        quote: impl Into<String>,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            rule,
            severity,
            origin: SafetyOrigin::Rule,
            quote: quote.into(),
            detail: detail.into(),
        }
    }

    /// A finding the reviewing model raised.
    #[must_use]
    pub fn model(
        rule: SafetyRule,
        severity: SafetySeverity,
        quote: impl Into<String>,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            rule,
            severity,
            origin: SafetyOrigin::Model,
            quote: quote.into(),
            detail: detail.into(),
        }
    }

    /// Whether this finding on its own stops the suggestion being accepted.
    #[must_use]
    pub const fn withholds(&self) -> bool {
        matches!(self.severity, SafetySeverity::Withhold)
    }
}

/// What the review concluded.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum SafetyVerdict {
    /// Nothing found.
    Pass,
    /// Something worth showing the customer, which does not stop them publishing it.
    Flagged,
    /// The suggestion cannot be accepted.
    Withheld,
}

impl SafetyVerdict {
    /// Every verdict, weakest first.
    pub const ALL: [Self; 3] = [Self::Pass, Self::Flagged, Self::Withheld];

    /// The wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pass => "pass",
            Self::Flagged => "flagged",
            Self::Withheld => "withheld",
        }
    }
}

impl std::fmt::Display for SafetyVerdict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A string that is not one of the verdicts.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("`{0}` is not a known safety verdict")]
pub struct UnknownSafetyVerdict(pub String);

impl std::str::FromStr for SafetyVerdict {
    type Err = UnknownSafetyVerdict;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|verdict| verdict.as_str() == s)
            .ok_or_else(|| UnknownSafetyVerdict(s.chars().take(64).collect()))
    }
}

/// The brand-safety review of one piece of generated copy.
///
/// Constructed and deserialised only through [`SafetyReview::new`], so the verdict and the
/// findings cannot disagree.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", from = "ReviewWire")]
pub struct SafetyReview {
    /// The fold of the findings. Serialised for readers and for `jsonb` predicates; recomputed on
    /// the way in.
    verdict: SafetyVerdict,
    /// Everything found, deterministic rules first.
    findings: Vec<SafetyFinding>,
}

/// The stored shape, minus the derived field.
///
/// Only `findings` is read back; a stored `verdict` is ignored and recomputed.
#[derive(Debug, serde::Deserialize)]
struct ReviewWire {
    findings: Vec<SafetyFinding>,
}

impl From<ReviewWire> for SafetyReview {
    fn from(wire: ReviewWire) -> Self {
        Self::new(wire.findings)
    }
}

impl SafetyReview {
    /// A review of `findings`, with the verdict folded from them.
    ///
    /// Findings are sorted by origin then rule, and deduplicated, so two reviews of the same copy
    /// serialise identically.
    #[must_use]
    pub fn new(findings: Vec<SafetyFinding>) -> Self {
        let mut findings = findings;
        findings.sort_by(|a, b| {
            (a.origin, a.rule, &a.quote, &a.detail).cmp(&(b.origin, b.rule, &b.quote, &b.detail))
        });
        findings.dedup();
        let verdict = findings
            .iter()
            .map(|finding| finding.severity)
            .max()
            .map_or(SafetyVerdict::Pass, |severity| match severity {
                SafetySeverity::Flag => SafetyVerdict::Flagged,
                SafetySeverity::Withhold => SafetyVerdict::Withheld,
            });
        Self { verdict, findings }
    }

    /// A review that found nothing.
    #[must_use]
    pub fn passed() -> Self {
        Self::new(Vec::new())
    }

    /// What the review concluded.
    #[must_use]
    pub const fn verdict(&self) -> SafetyVerdict {
        self.verdict
    }

    /// Everything found, in a stable order.
    #[must_use]
    pub fn findings(&self) -> &[SafetyFinding] {
        &self.findings
    }

    /// Whether this copy is barred from being accepted.
    #[must_use]
    pub const fn is_withheld(&self) -> bool {
        matches!(self.verdict, SafetyVerdict::Withheld)
    }

    /// The first finding that withholds, for the message the caller is given.
    #[must_use]
    pub fn withholding(&self) -> Option<&SafetyFinding> {
        self.findings.iter().find(|finding| finding.withholds())
    }

    /// Every rule that fired, deduplicated — the shape a metrics label wants.
    #[must_use]
    pub fn rules(&self) -> BTreeSet<SafetyRule> {
        self.findings.iter().map(|finding| finding.rule).collect()
    }

    /// Fold another review's findings into this one.
    ///
    /// Only ever adds: nothing on this type removes a finding or lowers a verdict, so the model
    /// half cannot overturn the deterministic half.
    #[must_use]
    pub fn merged(self, other: Self) -> Self {
        let mut findings = self.findings;
        findings.extend(other.findings);
        Self::new(findings)
    }
}

impl Default for SafetyReview {
    fn default() -> Self {
        Self::passed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn withhold(rule: SafetyRule) -> SafetyFinding {
        SafetyFinding::rule(rule, SafetySeverity::Withhold, "a quote", "a reason")
    }

    fn flag(rule: SafetyRule) -> SafetyFinding {
        SafetyFinding::rule(rule, SafetySeverity::Flag, "a quote", "a reason")
    }

    #[test]
    fn wire_strings_are_unique_and_round_trip() {
        // Stored JSON values and members of the model's schema `enum`.
        let mut seen = BTreeSet::new();
        for rule in SafetyRule::ALL {
            assert!(
                seen.insert(rule.as_str()),
                "{rule} duplicates a wire string"
            );
            assert_eq!(rule.as_str().parse::<SafetyRule>(), Ok(rule));
            assert_eq!(
                serde_json::to_value(rule).expect("json"),
                serde_json::Value::from(rule.as_str())
            );
        }
        assert_eq!(seen.len(), 4);
        for verdict in SafetyVerdict::ALL {
            assert_eq!(verdict.as_str().parse::<SafetyVerdict>(), Ok(verdict));
        }
    }

    #[test]
    fn the_verdict_is_the_worst_finding_and_no_findings_is_a_pass() {
        assert_eq!(SafetyReview::passed().verdict(), SafetyVerdict::Pass);
        assert_eq!(
            SafetyReview::new(vec![flag(SafetyRule::RegulatedClaim)]).verdict(),
            SafetyVerdict::Flagged
        );
        // The fold is a maximum, not a vote.
        let mixed = SafetyReview::new(vec![
            flag(SafetyRule::RegulatedClaim),
            flag(SafetyRule::UnsupportedClaim),
            withhold(SafetyRule::Impersonation),
        ]);
        assert_eq!(mixed.verdict(), SafetyVerdict::Withheld);
        assert!(mixed.is_withheld());
        assert_eq!(
            mixed.withholding().map(|finding| finding.rule),
            Some(SafetyRule::Impersonation)
        );
    }

    #[test]
    fn a_stored_verdict_that_disagrees_with_its_findings_is_ignored() {
        // The verdict is recomputed on read.
        let forged = serde_json::json!({
            "verdict": "pass",
            "findings": [{
                "rule": "impersonation",
                "severity": "withhold",
                "origin": "rule",
                "quote": "Dr Chen recommends it",
                "detail": "names someone the brand context does not mention",
            }],
        });
        let review: SafetyReview = serde_json::from_value(forged).expect("decodes");
        assert_eq!(review.verdict(), SafetyVerdict::Withheld);
        assert!(review.is_withheld());
    }

    #[test]
    fn a_review_round_trips_through_its_column() {
        let review = SafetyReview::new(vec![
            withhold(SafetyRule::PlatformPolicy),
            flag(SafetyRule::RegulatedClaim),
        ]);
        let encoded = serde_json::to_value(&review).expect("encodes");
        assert_eq!(encoded["verdict"], serde_json::json!("withheld"));
        let back: SafetyReview = serde_json::from_value(encoded).expect("decodes");
        assert_eq!(back, review);
    }

    #[test]
    fn merging_only_ever_adds() {
        // The model runs second and cannot overturn what ran first.
        let deterministic = SafetyReview::new(vec![withhold(SafetyRule::UnsupportedClaim)]);
        let model = SafetyReview::new(vec![SafetyFinding::model(
            SafetyRule::Impersonation,
            SafetySeverity::Flag,
            "a quote",
            "a reason",
        )]);
        let merged = deterministic.clone().merged(model.clone());
        assert!(merged.is_withheld());
        assert_eq!(merged.findings().len(), 2);
        // Order-independent.
        assert_eq!(model.merged(deterministic), merged);
    }

    #[test]
    fn findings_are_ordered_and_deduplicated_so_two_reviews_of_one_caption_are_one_value() {
        let a = SafetyReview::new(vec![
            withhold(SafetyRule::PlatformPolicy),
            withhold(SafetyRule::Impersonation),
            withhold(SafetyRule::Impersonation),
        ]);
        let b = SafetyReview::new(vec![
            withhold(SafetyRule::Impersonation),
            withhold(SafetyRule::PlatformPolicy),
        ]);
        assert_eq!(a, b);
        assert_eq!(a.findings().len(), 2);
        assert_eq!(a.findings()[0].rule, SafetyRule::Impersonation);
        assert_eq!(
            a.rules(),
            [SafetyRule::Impersonation, SafetyRule::PlatformPolicy]
                .into_iter()
                .collect()
        );
        // Rule findings sort before model findings.
        assert!(SafetyOrigin::Rule < SafetyOrigin::Model);
    }

    #[test]
    fn every_rule_has_a_refusal_that_names_it_and_echoes_nothing() {
        // This reaches an API response body, which must depend only on the error kind.
        for rule in SafetyRule::ALL {
            let refusal = rule.refusal();
            assert!(
                refusal.starts_with("This suggestion was withheld"),
                "{rule}"
            );
            assert!(refusal.len() > 80, "{rule} has no explanation in it");
        }
    }

    #[test]
    fn an_unknown_rule_is_not_echoed_whole() {
        // The value comes from a column or a model reply; logs must stay bounded.
        let huge = "x".repeat(500);
        assert_eq!(
            huge.parse::<SafetyRule>().expect_err("must reject").0.len(),
            64
        );
        assert_eq!(
            huge.parse::<SafetyVerdict>()
                .expect_err("must reject")
                .0
                .len(),
            64
        );
    }
}
