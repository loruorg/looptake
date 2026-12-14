//! Consent to build a likeness of a real person: what was attested, what it permits, and what
//! stops a withdrawn likeness from being rendered again.
//!
//! This models **our customer's attestation** that they hold a release, not verification of the
//! subject: [`ConsentStatus::Attested`] never means "the subject agreed". An unstated subject is
//! [`SubjectKind::RealPerson`], so the consent check cannot be skipped by omission. Legacy rows
//! with no status are `None`; [`permits_new_render`] decides them.

use std::fmt;

/// A value that is not one of the wire spellings this module accepts.
///
/// Carries the field, not the value: the value is caller-chosen and this error reaches logs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("`{field}` is not one of the values this API accepts")]
pub struct UnknownConsentValue {
    /// The body field the bad value arrived in.
    pub field: &'static str,
}

/// What the image an influencer is built from actually is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SubjectKind {
    /// A wholly invented character. Nobody's likeness, so there is nobody to hold a release from.
    Synthetic,
    /// A real human being. Needs a release, and needs it before the likeness exists.
    RealPerson,
}

impl SubjectKind {
    /// Every kind, so tests walk them rather than listing them again.
    pub const ALL: [Self; 2] = [Self::Synthetic, Self::RealPerson];

    /// What a request that does not say is treated as.
    ///
    /// The strict branch, so the consent check is not opt-in.
    pub const UNSTATED: Self = Self::RealPerson;

    /// The wire spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Synthetic => "synthetic",
            Self::RealPerson => "real_person",
        }
    }

    /// Parse a wire spelling. Unknown values are refused, never defaulted.
    ///
    /// # Errors
    ///
    /// [`UnknownConsentValue`] naming the field.
    pub fn parse(value: &str) -> Result<Self, UnknownConsentValue> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.as_str() == value)
            .ok_or(UnknownConsentValue { field: "subject" })
    }

    /// Whether creating from this kind of image needs a stored artefact.
    #[must_use]
    pub const fn requires_artefact(self) -> bool {
        matches!(self, Self::RealPerson)
    }

    /// The consent status a freshly created influencer of this kind carries.
    ///
    /// Synthetic is [`ConsentStatus::NotRequired`]. A real person is [`ConsentStatus::Attested`];
    /// callers check [`Self::requires_artefact`] first, so an artefact is always present.
    #[must_use]
    pub const fn initial_status(self) -> ConsentStatus {
        match self {
            Self::Synthetic => ConsentStatus::NotRequired,
            Self::RealPerson => ConsentStatus::Attested,
        }
    }
}

impl fmt::Display for SubjectKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Where an influencer's consent currently stands.
///
/// The result of the most recent action in the append-only consent history. Render paths read
/// this.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ConsentStatus {
    /// A wholly synthetic character. Nothing to consent to, and nothing to withdraw.
    NotRequired,
    /// A real person, and the customer has attested to holding their release and lodged it.
    Attested,
    /// Consent was given and has since been taken back.
    Withdrawn,
    /// Consent was asked for and refused, or the attestation was found to be wrong.
    Refused,
}

impl ConsentStatus {
    /// Every status.
    pub const ALL: [Self; 4] = [
        Self::NotRequired,
        Self::Attested,
        Self::Withdrawn,
        Self::Refused,
    ];

    /// The wire spelling, which is also the value stored in the column.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotRequired => "not_required",
            Self::Attested => "attested",
            Self::Withdrawn => "withdrawn",
            Self::Refused => "refused",
        }
    }

    /// Parse a wire spelling.
    ///
    /// # Errors
    ///
    /// [`UnknownConsentValue`].
    pub fn parse(value: &str) -> Result<Self, UnknownConsentValue> {
        Self::ALL
            .into_iter()
            .find(|status| status.as_str() == value)
            .ok_or(UnknownConsentValue {
                field: "consentStatus",
            })
    }

    /// Whether **new** media may be rendered from this likeness.
    ///
    /// Published media is not affected; see [`permits_new_render`].
    #[must_use]
    pub const fn permits_new_render(self) -> bool {
        matches!(self, Self::NotRequired | Self::Attested)
    }
}

impl fmt::Display for ConsentStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Whether an influencer in this consent state may be used for a **new** render.
///
/// The one check for every endpoint that would generate a likeness. `None` (a legacy row)
/// is "unrecorded" and permits; only a recorded withdrawal or refusal stops a render.
///
/// Published posts are left alone; deleting them is the customer's decision.
/// `GET /posts?influencerId=` lists them. `DELETE /influencers/{id}` nulls that link on every post
/// and reports `postsUnlinked` in its audit entry, so list first, delete second.
#[must_use]
pub const fn permits_new_render(status: Option<ConsentStatus>) -> bool {
    match status {
        Some(status) => status.permits_new_render(),
        None => true,
    }
}

/// What kind of evidence an artefact is.
///
/// **The kind names the medium, not the legal effect.** The effect comes from the
/// [`ConsentAction`] it was lodged under: a revocation email is a [`Self::WrittenRelease`] under
/// `withdraw`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ArtefactKind {
    /// A written document: a signed release, a licensing agreement, a model release form, or the
    /// letter or email in which the subject took their consent back.
    WrittenRelease,
    /// A recording of the subject speaking — giving their consent, or withdrawing it.
    RecordedStatement,
}

impl ArtefactKind {
    /// Every kind.
    pub const ALL: [Self; 2] = [Self::WrittenRelease, Self::RecordedStatement];

    /// The wire spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::WrittenRelease => "written_release",
            Self::RecordedStatement => "recorded_statement",
        }
    }

    /// Parse a wire spelling.
    ///
    /// # Errors
    ///
    /// [`UnknownConsentValue`].
    pub fn parse(value: &str) -> Result<Self, UnknownConsentValue> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.as_str() == value)
            .ok_or(UnknownConsentValue {
                field: "artefactKind",
            })
    }

    /// The file extensions this kind of artefact may be stored as.
    ///
    /// Narrower than `looptake_storage`'s allowlist on purpose, so the undeletable evidence prefix
    /// cannot become free storage.
    #[must_use]
    pub const fn permitted_extensions(self) -> &'static [&'static str] {
        match self {
            Self::WrittenRelease => &["pdf", "png", "jpg", "jpeg", "webp"],
            Self::RecordedStatement => &["mp4", "webm", "mov", "m4a", "mp3", "wav"],
        }
    }

    /// Whether a filename's extension is one this kind may be stored as.
    #[must_use]
    pub fn permits_extension(self, extension: &str) -> bool {
        self.permitted_extensions().contains(&extension)
    }
}

impl fmt::Display for ArtefactKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One thing a customer can record about consent, after the influencer exists.
///
/// An event, separate from [`ConsentStatus`] (the current answer), so `not_required` cannot be
/// claimed as an action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ConsentAction {
    /// A release is held and lodged. Also re-gives consent after a withdrawal, with a fresh
    /// artefact.
    Attest,
    /// The subject has taken their consent back.
    Withdraw,
    /// Consent was sought and refused, or an earlier attestation was wrong.
    Refuse,
}

impl ConsentAction {
    /// Every action.
    pub const ALL: [Self; 3] = [Self::Attest, Self::Withdraw, Self::Refuse];

    /// The wire spelling of the action, as a request body names it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Attest => "attest",
            Self::Withdraw => "withdraw",
            Self::Refuse => "refuse",
        }
    }

    /// Parse a wire spelling.
    ///
    /// # Errors
    ///
    /// [`UnknownConsentValue`].
    pub fn parse(value: &str) -> Result<Self, UnknownConsentValue> {
        Self::ALL
            .into_iter()
            .find(|action| action.as_str() == value)
            .ok_or(UnknownConsentValue { field: "action" })
    }

    /// The status this action leaves the influencer in.
    #[must_use]
    pub const fn resulting_status(self) -> ConsentStatus {
        match self {
            Self::Attest => ConsentStatus::Attested,
            Self::Withdraw => ConsentStatus::Withdrawn,
            Self::Refuse => ConsentStatus::Refused,
        }
    }

    /// Whether this action must carry a stored artefact.
    ///
    /// Only attesting. Stopping must never wait on paperwork.
    #[must_use]
    pub const fn requires_artefact(self) -> bool {
        matches!(self, Self::Attest)
    }

    /// The dotted name this action is written into the audit log under.
    ///
    /// Same vocabulary as webhooks and other audit entries. Defined here so it has one spelling.
    #[must_use]
    pub const fn audit_action(self) -> &'static str {
        match self {
            Self::Attest => "influencer.consent.attested",
            Self::Withdraw => "influencer.consent.withdrawn",
            Self::Refuse => "influencer.consent.refused",
        }
    }
}

impl fmt::Display for ConsentAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl ConsentAction {
    /// The dotted name this action is written into the audit log under, for a character
    /// element's likeness.
    #[must_use]
    pub const fn element_audit_action(self) -> &'static str {
        match self {
            Self::Attest => "element.consent.attested",
            Self::Withdraw => "element.consent.withdrawn",
            Self::Refuse => "element.consent.refused",
        }
    }
}

/// The audit action recorded when a character or voice element comes into existence, with the
/// subject it was declared to be.
pub const ELEMENT_CREATED_ACTION: &str = "element.created";

/// The four `FromStr` impls, each delegating to the `parse` that owns the spelling.
///
/// For `looptake_db`'s `RowExt::wire`. A macro so no impl can accept what `parse` refuses.
macro_rules! from_str_via_parse {
    ($($type:ty),+ $(,)?) => {
        $(
            impl std::str::FromStr for $type {
                type Err = UnknownConsentValue;

                fn from_str(value: &str) -> Result<Self, Self::Err> {
                    Self::parse(value)
                }
            }
        )+
    };
}

from_str_via_parse!(SubjectKind, ConsentStatus, ArtefactKind, ConsentAction);

/// The audit action recorded when an influencer is created carrying its first attestation.
///
/// Distinct from [`ConsentAction::Attest`]'s name: this records that a likeness came into
/// existence.
pub const INFLUENCER_CREATED_ACTION: &str = "influencer.created";

/// The audit action recorded when an influencer is deleted.
///
/// Deletion cascades away `influencer_consents`, so this `audit_log` entry (insert and select
/// only) is the sole remaining record. Not under `influencer.consent.`: a deletion is not a
/// consent decision.
pub const INFLUENCER_DELETED_ACTION: &str = "influencer.deleted";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_that_says_nothing_lands_on_the_branch_that_needs_a_release() {
        // Flipping this would make the consent check opt-in.
        assert_eq!(SubjectKind::UNSTATED, SubjectKind::RealPerson);
        assert!(SubjectKind::UNSTATED.requires_artefact());
    }

    #[test]
    fn only_a_real_person_needs_an_artefact() {
        assert!(!SubjectKind::Synthetic.requires_artefact());
        assert!(SubjectKind::RealPerson.requires_artefact());
    }

    #[test]
    fn a_withdrawn_or_refused_likeness_renders_nothing_new() {
        assert!(ConsentStatus::NotRequired.permits_new_render());
        assert!(ConsentStatus::Attested.permits_new_render());
        assert!(!ConsentStatus::Withdrawn.permits_new_render());
        assert!(!ConsentStatus::Refused.permits_new_render());
    }

    #[test]
    fn a_row_from_before_this_control_is_unrecorded_rather_than_refused() {
        // `None` is "we never asked", not "they said no".
        assert!(permits_new_render(None));
        assert!(!permits_new_render(Some(ConsentStatus::Withdrawn)));
        assert!(permits_new_render(Some(ConsentStatus::Attested)));
    }

    #[test]
    fn withdrawing_needs_no_paperwork_and_attesting_does() {
        // The stricter direction must be the easier one to take.
        assert!(ConsentAction::Attest.requires_artefact());
        assert!(!ConsentAction::Withdraw.requires_artefact());
        assert!(!ConsentAction::Refuse.requires_artefact());
    }

    #[test]
    fn every_action_lands_on_a_status_that_agrees_with_it() {
        assert_eq!(
            ConsentAction::Attest.resulting_status(),
            ConsentStatus::Attested
        );
        for action in [ConsentAction::Withdraw, ConsentAction::Refuse] {
            assert!(
                !action.resulting_status().permits_new_render(),
                "{action} left the likeness renderable"
            );
        }
        // `not_required` is a status and not an action: nobody can claim to have taken it.
        assert!(
            !ConsentAction::ALL
                .iter()
                .any(|action| action.resulting_status() == ConsentStatus::NotRequired)
        );
    }

    #[test]
    fn every_wire_spelling_round_trips_and_a_near_miss_does_not() {
        for kind in SubjectKind::ALL {
            assert_eq!(SubjectKind::parse(kind.as_str()), Ok(kind));
        }
        for status in ConsentStatus::ALL {
            assert_eq!(ConsentStatus::parse(status.as_str()), Ok(status));
        }
        for kind in ArtefactKind::ALL {
            assert_eq!(ArtefactKind::parse(kind.as_str()), Ok(kind));
        }
        for action in ConsentAction::ALL {
            assert_eq!(ConsentAction::parse(action.as_str()), Ok(action));
        }

        // A near miss is refused, not folded into the permissive branch.
        for hostile in ["realperson", "real person", "REAL_PERSON", "", "human"] {
            assert!(SubjectKind::parse(hostile).is_err(), "{hostile:?}");
        }
    }

    #[test]
    fn the_column_parser_and_the_body_parser_accept_the_same_set() {
        // `RowExt::wire` uses `FromStr`; it must accept exactly what `parse` accepts.
        for candidate in [
            "synthetic",
            "real_person",
            "attest",
            "withdraw",
            "refuse",
            "not_required",
            "attested",
            "withdrawn",
            "refused",
            "written_release",
            "recorded_statement",
            "realperson",
            "",
            "attested ",
        ] {
            assert_eq!(
                candidate.parse::<ConsentStatus>().is_ok(),
                ConsentStatus::parse(candidate).is_ok(),
                "ConsentStatus disagreed about {candidate:?}"
            );
            assert_eq!(
                candidate.parse::<SubjectKind>().is_ok(),
                SubjectKind::parse(candidate).is_ok(),
                "SubjectKind disagreed about {candidate:?}"
            );
            assert_eq!(
                candidate.parse::<ArtefactKind>().is_ok(),
                ArtefactKind::parse(candidate).is_ok(),
                "ArtefactKind disagreed about {candidate:?}"
            );
            assert_eq!(
                candidate.parse::<ConsentAction>().is_ok(),
                ConsentAction::parse(candidate).is_ok(),
                "ConsentAction disagreed about {candidate:?}"
            );
        }
    }

    #[test]
    fn an_error_never_carries_the_value_that_caused_it() {
        // The value came out of a request body and this message ends up in a log line.
        let rendered = SubjectKind::parse("<script>alert(1)</script>")
            .expect_err("must refuse")
            .to_string();
        assert!(!rendered.contains("script"), "{rendered}");
        assert!(rendered.contains("subject"), "{rendered}");
    }

    #[test]
    fn an_artefact_extension_has_to_be_something_that_document_could_be() {
        assert!(ArtefactKind::WrittenRelease.permits_extension("pdf"));
        assert!(ArtefactKind::RecordedStatement.permits_extension("mp4"));
        // The evidence prefix must not accept arbitrary file types.
        assert!(!ArtefactKind::WrittenRelease.permits_extension("mp4"));
        assert!(!ArtefactKind::RecordedStatement.permits_extension("pdf"));
        for kind in ArtefactKind::ALL {
            for hostile in ["json", "zip", "txt", "html", "bin", ""] {
                assert!(
                    !kind.permits_extension(hostile),
                    "{kind} accepted {hostile}"
                );
            }
        }
    }

    #[test]
    fn every_audit_action_is_distinct_and_namespaced() {
        // A filter on `influencer.consent.` must reach exactly these three.
        let mut names: Vec<&str> = ConsentAction::ALL
            .iter()
            .map(|action| action.audit_action())
            .collect();
        names.sort_unstable();
        let before = names.len();
        names.dedup();
        assert_eq!(before, names.len(), "two actions share an audit name");
        for action in ConsentAction::ALL {
            assert!(
                action.audit_action().starts_with("influencer.consent."),
                "{action}"
            );
        }
        assert!(INFLUENCER_CREATED_ACTION.starts_with("influencer."));
        assert!(!INFLUENCER_CREATED_ACTION.starts_with("influencer.consent."));

        // A deletion is not a consent decision.
        assert!(INFLUENCER_DELETED_ACTION.starts_with("influencer."));
        assert!(!INFLUENCER_DELETED_ACTION.starts_with("influencer.consent."));
        assert_ne!(INFLUENCER_DELETED_ACTION, INFLUENCER_CREATED_ACTION);
    }
}
