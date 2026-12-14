//! What an object is for, and how long it is allowed to live.
//!
//! Retention is the first key segment because S3 lifecycle rules match a literal prefix: an expiry
//! rule is `Prefix: "scratch/"` and cannot reach anything else. The class is derived from
//! [`ObjectKind::retention`], never passed in.

/// How long an object is allowed to live, and therefore which lifecycle rule owns it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RetentionClass {
    /// Intermediate output a later step consumes: frames, previews, crawls, export bundles.
    ///
    /// Reproducible, so expiry costs CPU, never data. The only class the bucket may delete on its own.
    Scratch,

    /// Anything a customer would notice the loss of: renders, thumbnails, uploads, voice-over,
    /// influencer stills, deck JSON. Never expires.
    Media,

    /// Evidence. Billing documents, and the consent artefacts an influencer's likeness rests on.
    ///
    /// Never expires, and may not be deleted through this crate (see [`Self::permits_delete`]). The name
    /// stays because existing objects and lifecycle rules use the `invoice/` prefix.
    Invoice,
}

impl RetentionClass {
    /// Every class, in the order a lifecycle configuration should list them.
    pub const ALL: [Self; 3] = [Self::Scratch, Self::Media, Self::Invoice];

    /// The leading path segment, and the stem of the lifecycle rule's prefix filter.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Scratch => "scratch",
            Self::Media => "media",
            Self::Invoice => "invoice",
        }
    }

    /// The exact `Filter.Prefix` a bucket lifecycle rule for this class must use.
    ///
    /// The trailing slash stops `media` from also matching `media-archive/`.
    #[must_use]
    pub fn lifecycle_prefix(self) -> String {
        format!("{}/", self.as_str())
    }

    /// The `Days` value for this class's expiry rule, or `None` if it must never expire.
    ///
    /// Durable classes return `None`, not a large number. No infrastructure in this repository reads
    /// this value yet.
    #[must_use]
    pub const fn expires_after_days(self) -> Option<u32> {
        match self {
            // Long enough for a retry or next-morning support; short enough that failed batches do not pile up.
            Self::Scratch => Some(7),
            // No expiry.
            Self::Media | Self::Invoice => None,
        }
    }

    /// Whether this crate will delete an object of this class on request.
    ///
    /// Invoices refuse, so a "delete workspace" or "close account" cascade cannot remove billing records.
    #[must_use]
    pub const fn permits_delete(self) -> bool {
        !matches!(self, Self::Invoice)
    }

    /// Whether an object of this class may be handed a plain, unauthenticated CDN URL.
    ///
    /// Only [`Self::Media`]. Invoices stay private because their URL is never published; scratch may be
    /// gone tomorrow, and a cached CDN 404 outlives it.
    #[must_use]
    pub const fn is_publicly_addressable(self) -> bool {
        matches!(self, Self::Media)
    }

    /// The `Cache-Control` an object of this class gets unless the caller overrides it.
    #[must_use]
    pub const fn default_cache_control(self) -> CacheControl {
        match self {
            // Scratch and invoices are fetched through presigned URLs (bearer credentials) and must not sit
            // in a shared cache.
            Self::Scratch | Self::Invoice => CacheControl::NoStore,
            Self::Media => CacheControl::Long,
        }
    }

    /// Recover a class from its path segment. Unknown segments are rejected, never defaulted.
    #[must_use]
    pub fn from_prefix(segment: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|class| class.as_str() == segment)
    }
}

impl std::fmt::Display for RetentionClass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What an object *is*. Becomes the fourth path segment, and picks the retention class.
///
/// A closed enum, so no customer input reaches this segment and every kind maps to a class.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ObjectKind {
    /// The finished video for a content piece.
    Render,
    /// Individual rasterised frames handed to the encoder.
    Frame,
    /// A low-resolution render used for in-app preview.
    Preview,
    /// A poster frame or platform thumbnail.
    Thumbnail,
    /// The deck JSON a render was produced from.
    ///
    /// Durable media: it is the editable source; without it a video can be played but not revised.
    Deck,
    /// A customer upload — footage, stills, music, a font.
    Asset,
    /// Influencer stills and generated talking-head video.
    Influencer,
    /// Generated voice-over audio.
    Voice,
    /// A cached crawl of the customer's website, used to derive brand context.
    Crawl,
    /// A bulk export bundle the customer asked for.
    ///
    /// Scratch on purpose: a full copy of an account is a theft risk, and it is regenerable.
    Export,
    /// A billing document. The only team-scoped kind.
    Invoice,
    /// The release or recorded statement a real person's likeness rests on.
    ///
    /// Filed under [`RetentionClass::Invoice`], not beside [`Self::Influencer`], so it is never deleted
    /// alongside the likeness it authorises. Workspace-scoped, in the influencer's tenant path.
    ConsentArtefact,
}

impl ObjectKind {
    /// Every kind, so round-trip and coverage tests walk them rather than list them again.
    pub const ALL: [Self; 12] = [
        Self::Render,
        Self::Frame,
        Self::Preview,
        Self::Thumbnail,
        Self::Deck,
        Self::Asset,
        Self::Influencer,
        Self::Voice,
        Self::Crawl,
        Self::Export,
        Self::Invoice,
        Self::ConsentArtefact,
    ];

    /// The path segment.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Render => "render",
            Self::Frame => "frame",
            Self::Preview => "preview",
            Self::Thumbnail => "thumb",
            Self::Deck => "deck",
            Self::Asset => "asset",
            Self::Influencer => "influencer",
            Self::Voice => "voice",
            Self::Crawl => "crawl",
            Self::Export => "export",
            Self::Invoice => "invoice",
            Self::ConsentArtefact => "consent",
        }
    }

    /// The retention class this kind lives under. The single place the mapping is written down.
    #[must_use]
    pub const fn retention(self) -> RetentionClass {
        match self {
            Self::Frame | Self::Preview | Self::Crawl | Self::Export => RetentionClass::Scratch,
            Self::Render
            | Self::Thumbnail
            | Self::Deck
            | Self::Asset
            | Self::Influencer
            | Self::Voice => RetentionClass::Media,
            Self::Invoice | Self::ConsentArtefact => RetentionClass::Invoice,
        }
    }

    /// Whether this kind hangs off a team rather than a workspace.
    ///
    /// Only invoices: a team is the billing entity, and a borrowed workspace would take the record with
    /// it when deleted.
    #[must_use]
    pub const fn is_team_scoped(self) -> bool {
        matches!(self, Self::Invoice)
    }

    /// Recover a kind from its path segment. Unknown segments are rejected, never defaulted.
    #[must_use]
    pub fn from_segment(segment: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == segment)
    }
}

impl std::fmt::Display for ObjectKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The `Cache-Control` values this crate is willing to write.
///
/// A closed set: a typo in `max-age` is obeyed by a CDN and only shows weeks later.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CacheControl {
    /// Never stored by any cache, shared or private.
    NoStore,
    /// A minute. For things that are about to change — a render in progress, a status document.
    Short,
    /// A day. The default for media, because a re-render rewrites the same key with new bytes.
    Long,
    /// A year, immutable.
    ///
    /// Correct **only** when the filename contains a content hash. On a rewritable key it pins the old
    /// bytes in every edge cache for a year, with no purge available here.
    Immutable,
}

impl CacheControl {
    /// Every value, for exhaustive tests.
    pub const ALL: [Self; 4] = [Self::NoStore, Self::Short, Self::Long, Self::Immutable];

    /// The header value.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NoStore => "private, no-store",
            Self::Short => "public, max-age=60",
            Self::Long => "public, max-age=86400",
            Self::Immutable => "public, max-age=31536000, immutable",
        }
    }
}

impl std::fmt::Display for CacheControl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_retention_prefix_is_a_prefix_of_another() {
        // If one class's prefix began another's, the short-lived class's expiry rule would also
        // sweep the long-lived one.
        for a in RetentionClass::ALL {
            for b in RetentionClass::ALL {
                if a == b {
                    continue;
                }
                assert!(
                    !b.lifecycle_prefix().starts_with(&a.lifecycle_prefix()),
                    "{a}'s lifecycle prefix would also match {b}'s objects"
                );
            }
        }
    }

    #[test]
    fn every_lifecycle_prefix_ends_with_a_separator() {
        // Without the slash, `media` matches a future `media-archive/` too.
        for class in RetentionClass::ALL {
            assert!(class.lifecycle_prefix().ends_with('/'), "{class}");
        }
    }

    #[test]
    fn only_scratch_ever_expires() {
        // "No expiry", not "long expiry": a large `Days` value still fires eventually.
        assert_eq!(RetentionClass::Scratch.expires_after_days(), Some(7));
        assert_eq!(RetentionClass::Media.expires_after_days(), None);
        assert_eq!(RetentionClass::Invoice.expires_after_days(), None);
    }

    #[test]
    fn nothing_a_customer_paid_for_lands_in_an_expiring_class() {
        // Pins against a new kind copied from `Frame` and filing a finished render under `scratch/`.
        for kind in [
            ObjectKind::Render,
            ObjectKind::Thumbnail,
            ObjectKind::Deck,
            ObjectKind::Asset,
            ObjectKind::Influencer,
            ObjectKind::Voice,
            ObjectKind::Invoice,
            ObjectKind::ConsentArtefact,
        ] {
            assert_eq!(
                kind.retention().expires_after_days(),
                None,
                "{kind} would be deleted by the bucket after \
                 {:?} days and cannot be regenerated",
                kind.retention().expires_after_days()
            );
        }
    }

    #[test]
    fn everything_reproducible_does_expire() {
        // The other direction: a cheap-to-rebuild kind that never expires grows the bucket without bound.
        for kind in [
            ObjectKind::Frame,
            ObjectKind::Preview,
            ObjectKind::Crawl,
            ObjectKind::Export,
        ] {
            assert_eq!(kind.retention(), RetentionClass::Scratch, "{kind}");
        }
    }

    #[test]
    fn invoices_cannot_be_deleted_and_everything_else_can() {
        assert!(!RetentionClass::Invoice.permits_delete());
        assert!(RetentionClass::Media.permits_delete());
        assert!(RetentionClass::Scratch.permits_delete());
    }

    #[test]
    fn a_consent_artefact_outlives_the_likeness_it_authorises() {
        // Asserted together: in the media class the artefact would be deletable, swept by a cascade
        // and given a public CDN URL.
        let kind = ObjectKind::ConsentArtefact;
        assert_eq!(kind.retention(), RetentionClass::Invoice);
        assert_eq!(kind.retention().expires_after_days(), None);
        assert!(!kind.retention().permits_delete());
        assert!(!kind.retention().is_publicly_addressable());
        assert_eq!(
            kind.retention().default_cache_control(),
            CacheControl::NoStore
        );
        // Workspace-scoped: the likeness belongs to a brand, so the artefact sits in the same
        // tenant path as the influencer it was lodged for.
        assert!(!kind.is_team_scoped());
    }

    #[test]
    fn only_media_is_publicly_addressable() {
        // An invoice or export behind a CDN URL is a breach once the URL escapes.
        assert!(RetentionClass::Media.is_publicly_addressable());
        assert!(!RetentionClass::Invoice.is_publicly_addressable());
        assert!(!RetentionClass::Scratch.is_publicly_addressable());
    }

    #[test]
    fn private_classes_are_never_cached_by_default() {
        for class in RetentionClass::ALL {
            if class.is_publicly_addressable() {
                continue;
            }
            assert_eq!(
                class.default_cache_control(),
                CacheControl::NoStore,
                "{class} responses come from presigned URLs and must not enter a shared cache"
            );
        }
    }

    #[test]
    fn media_is_not_immutable_by_default() {
        // A re-render rewrites the same key; `immutable` would pin the old video in edge caches.
        assert_ne!(
            RetentionClass::Media.default_cache_control(),
            CacheControl::Immutable
        );
    }

    #[test]
    fn path_segments_are_distinct_and_round_trip() {
        let mut segments: Vec<&str> = ObjectKind::ALL.iter().map(|k| k.as_str()).collect();
        segments.sort_unstable();
        let before = segments.len();
        segments.dedup();
        assert_eq!(
            before,
            segments.len(),
            "two kinds share a segment: {segments:?}"
        );

        for kind in ObjectKind::ALL {
            assert_eq!(ObjectKind::from_segment(kind.as_str()), Some(kind));
        }
        for class in RetentionClass::ALL {
            assert_eq!(RetentionClass::from_prefix(class.as_str()), Some(class));
        }
        assert_eq!(ObjectKind::from_segment("render/../.."), None);
        assert_eq!(RetentionClass::from_prefix(""), None);
    }

    #[test]
    fn no_enum_segment_can_introduce_a_path_component() {
        // Two key segments come from these enums. Plain lowercase ASCII means no `/` or `..` can
        // reach the key outside the filename validator.
        for segment in ObjectKind::ALL
            .iter()
            .map(|kind| kind.as_str())
            .chain(RetentionClass::ALL.iter().map(|class| class.as_str()))
        {
            assert!(!segment.is_empty(), "an empty segment would collapse a key");
            assert!(
                segment.bytes().all(|byte| byte.is_ascii_lowercase()),
                "{segment:?} is not plain lowercase ASCII, so it can move a path component"
            );
        }
    }

    #[test]
    fn only_invoices_are_team_scoped() {
        for kind in ObjectKind::ALL {
            assert_eq!(
                kind.is_team_scoped(),
                kind == ObjectKind::Invoice,
                "{kind}: workspace scoping and team scoping are not interchangeable, because a \
                 team-scoped object survives the deletion of every workspace"
            );
        }
    }

    #[test]
    fn cache_control_values_are_well_formed_header_values() {
        for value in CacheControl::ALL {
            let rendered = value.as_str();
            assert!(!rendered.is_empty());
            assert!(rendered.is_ascii(), "{rendered}");
            // A stray newline in a header value is response splitting.
            assert!(!rendered.contains(['\r', '\n']), "{rendered:?}");
        }
        assert!(CacheControl::NoStore.as_str().contains("no-store"));
        assert!(CacheControl::Immutable.as_str().contains("immutable"));
    }
}
