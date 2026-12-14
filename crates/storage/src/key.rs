//! Keys, and the filename validation that is the security boundary of this crate.
//!
//! ```text
//! {retention}/{team}/{workspace}/{kind}/{id}/{filename}
//! ```
//!
//! Six segments, always; team-scoped objects write [`WORKSPACE_SENTINEL`]. The filename is the only
//! customer input, and [`FileName`] rejects rather than sanitises: an allowlist of bytes and of
//! extensions.

use std::fmt;

use looptake_core::{IdParseError, TeamId, WorkspaceId};
use uuid::Uuid;

use crate::retention::{ObjectKind, RetentionClass};

/// The workspace segment used by team-scoped objects. Starts with `_`, which a UUID cannot.
pub const WORKSPACE_SENTINEL: &str = "_team";

/// The number of `/`-separated segments in every key. Fixed, so parsing is unambiguous.
pub const KEY_SEGMENTS: usize = 6;

/// The longest attacker-controlled fragment any error in this module will repeat back.
const MAX_ECHOED_INPUT: usize = 48;

/// Extensions this crate will store, and the `Content-Type` each implies. Sorted for binary search.
///
/// Active content (`html`, `svg`, `xml`, `js`, `css`, ...) is absent on purpose: the CDN host shares
/// the app's domain, so stored active content would be XSS.
const EXTENSIONS: &[(&str, &str)] = &[
    ("avif", "image/avif"),
    ("bin", "application/octet-stream"),
    ("csv", "text/csv"),
    ("gif", "image/gif"),
    ("jpeg", "image/jpeg"),
    ("jpg", "image/jpeg"),
    ("json", "application/json"),
    ("m4a", "audio/mp4"),
    ("mov", "video/quicktime"),
    ("mp3", "audio/mpeg"),
    ("mp4", "video/mp4"),
    ("opus", "audio/ogg"),
    ("otf", "font/otf"),
    ("pdf", "application/pdf"),
    ("png", "image/png"),
    ("srt", "application/x-subrip"),
    ("ttf", "font/ttf"),
    ("txt", "text/plain"),
    ("vtt", "text/vtt"),
    ("wav", "audio/wav"),
    ("webm", "video/webm"),
    ("webp", "image/webp"),
    ("woff2", "font/woff2"),
    ("zip", "application/zip"),
];

/// Everything that can be wrong with a key or one of its components.
///
/// Variants carry positions, bytes and lengths, never the offending string: an error is a log line.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum KeyError {
    #[error("a filename may not be empty")]
    EmptyFileName,

    #[error("filename is {len} bytes, over the {max} byte limit")]
    FileNameTooLong { len: usize, max: usize },

    /// A byte outside `[A-Za-z0-9._-]`. The charset is an allowlist, so one variant covers all.
    #[error("byte 0x{byte:02x} at position {position} is not allowed in a filename")]
    IllegalCharacter { position: usize, byte: u8 },

    /// A leading `.`, which covers `.`, `..` and `.hidden` in one check.
    #[error("a filename may not begin with a dot")]
    LeadingDot,

    /// `..` anywhere in the name, not only as a whole segment. Stricter than needed, because
    /// intermediaries we cannot audit may normalise it.
    #[error("a filename may not contain `..`")]
    ParentSegment,

    #[error("a filename must have an extension")]
    MissingExtension,

    #[error("`{extension}` is not an extension this store will write")]
    UnsupportedExtension { extension: String },

    #[error("a key has exactly {KEY_SEGMENTS} segments; found {found}")]
    WrongSegmentCount { found: usize },

    #[error("`{value}` is not a retention class")]
    UnknownRetention { value: String },

    #[error("`{value}` is not an object kind")]
    UnknownKind { value: String },

    /// A UUID segment that parsed but does not render back byte-identically.
    ///
    /// Accepting non-canonical forms would let two key strings resolve to one [`StorageKey`].
    #[error("`{value}` is not a canonical lowercase hyphenated UUID")]
    NonCanonicalId { value: String },

    #[error(transparent)]
    Id(#[from] IdParseError),

    /// [`ObjectKind::is_team_scoped`] and the constructor used disagree.
    #[error("{kind} objects are {expected}-scoped")]
    WrongScope {
        kind: ObjectKind,
        expected: &'static str,
    },

    /// The retention segment does not match what the kind segment implies.
    ///
    /// Only reachable from [`StorageKey::parse`] for a key this crate did not write. Refused, not
    /// repaired: the two readings differ in which lifecycle rule owns the object.
    #[error("key claims retention `{found}` but {kind} objects live under `{expected}`")]
    RetentionMismatch {
        kind: ObjectKind,
        found: RetentionClass,
        expected: RetentionClass,
    },
}

fn truncate(value: &str) -> String {
    value.chars().take(MAX_ECHOED_INPUT).collect()
}

/// A validated final path segment.
///
/// The only constructor is [`FileName::new`], and it rejects rather than repairs: a sanitiser that
/// strips `../` turns `....//` into `../`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileName(String);

impl FileName {
    /// Long enough for `<uuid>-<index>-<hash>.png`, and keeps a key inside S3's 1024-byte limit.
    pub const MAX_LEN: usize = 128;

    /// Validate a candidate filename.
    ///
    /// The charset check runs first, so later error messages only quote printable ASCII.
    pub fn new(raw: &str) -> Result<Self, KeyError> {
        if raw.is_empty() {
            return Err(KeyError::EmptyFileName);
        }
        if raw.len() > Self::MAX_LEN {
            return Err(KeyError::FileNameTooLong {
                len: raw.len(),
                max: Self::MAX_LEN,
            });
        }

        for (position, byte) in raw.bytes().enumerate() {
            let allowed = byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-');
            if !allowed {
                return Err(KeyError::IllegalCharacter { position, byte });
            }
        }

        // Covers `.`, `..` and dotfiles in one check.
        if raw.starts_with('.') {
            return Err(KeyError::LeadingDot);
        }
        if raw.contains("..") {
            return Err(KeyError::ParentSegment);
        }

        let (stem, extension) = raw.rsplit_once('.').ok_or(KeyError::MissingExtension)?;
        if stem.is_empty() || extension.is_empty() {
            return Err(KeyError::MissingExtension);
        }
        // Case-sensitive: `PNG` and `png` would otherwise be two keys for one object.
        if content_type_for(extension).is_none() {
            return Err(KeyError::UnsupportedExtension {
                extension: truncate(extension),
            });
        }

        Ok(Self(raw.to_owned()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The extension, without the dot. Always present and always in [`EXTENSIONS`].
    #[must_use]
    pub fn extension(&self) -> &str {
        // Unreachable after `new`; a fallback because this crate has no `unwrap` outside tests.
        self.0.rsplit_once('.').map_or("bin", |(_, ext)| ext)
    }

    /// The `Content-Type` this crate writes, chosen from the extension, never taken from the upload.
    #[must_use]
    pub fn content_type(&self) -> &'static str {
        content_type_for(self.extension()).unwrap_or("application/octet-stream")
    }

    /// The `Content-Disposition` this crate writes.
    ///
    /// `inline` only for media a browser renders without executing anything. PDF is `attachment`:
    /// the browser's PDF viewer runs embedded JavaScript.
    #[must_use]
    pub fn content_disposition(&self) -> &'static str {
        let inline = matches!(
            self.content_type().split('/').next(),
            Some("image" | "video" | "audio")
        );
        if inline { "inline" } else { "attachment" }
    }
}

impl fmt::Display for FileName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

fn content_type_for(extension: &str) -> Option<&'static str> {
    EXTENSIONS
        .binary_search_by(|(candidate, _)| candidate.cmp(&extension))
        .ok()
        .map(|index| EXTENSIONS[index].1)
}

/// Parse one UUID segment, insisting on the canonical rendering.
fn canonical_uuid(segment: &str) -> Result<Uuid, KeyError> {
    let parsed = Uuid::try_parse(segment).map_err(|_| KeyError::NonCanonicalId {
        value: truncate(segment),
    })?;
    if parsed.hyphenated().to_string() == segment {
        Ok(parsed)
    } else {
        Err(KeyError::NonCanonicalId {
            value: truncate(segment),
        })
    }
}

/// A fully-qualified object key.
///
/// Constructed from typed components, never from a path a caller assembled. The only string input
/// is the filename, and it goes through [`FileName::new`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StorageKey {
    team: TeamId,
    /// `None` for team-scoped kinds. See [`WORKSPACE_SENTINEL`].
    workspace: Option<WorkspaceId>,
    kind: ObjectKind,
    id: Uuid,
    filename: FileName,
}

impl StorageKey {
    /// Build a key for a workspace-scoped object. `id` is the owning entity's UUID.
    pub fn new(
        team: TeamId,
        workspace: WorkspaceId,
        kind: ObjectKind,
        id: Uuid,
        filename: &str,
    ) -> Result<Self, KeyError> {
        if kind.is_team_scoped() {
            return Err(KeyError::WrongScope {
                kind,
                expected: "team",
            });
        }
        Ok(Self {
            team,
            workspace: Some(workspace),
            kind,
            id,
            filename: FileName::new(filename)?,
        })
    }

    /// Build a key for a team-scoped object (an invoice).
    ///
    /// A separate constructor rather than an `Option` on [`Self::new`], because the shape decides
    /// whether the object survives a workspace deletion.
    pub fn team_scoped(
        team: TeamId,
        kind: ObjectKind,
        id: Uuid,
        filename: &str,
    ) -> Result<Self, KeyError> {
        if !kind.is_team_scoped() {
            return Err(KeyError::WrongScope {
                kind,
                expected: "workspace",
            });
        }
        Ok(Self {
            team,
            workspace: None,
            kind,
            id,
            filename: FileName::new(filename)?,
        })
    }

    #[must_use]
    pub const fn team(&self) -> TeamId {
        self.team
    }

    #[must_use]
    pub const fn workspace(&self) -> Option<WorkspaceId> {
        self.workspace
    }

    #[must_use]
    pub const fn kind(&self) -> ObjectKind {
        self.kind
    }

    #[must_use]
    pub const fn id(&self) -> Uuid {
        self.id
    }

    #[must_use]
    pub const fn filename(&self) -> &FileName {
        &self.filename
    }

    /// The retention class, derived from the kind. There is no setter.
    #[must_use]
    pub const fn retention(&self) -> RetentionClass {
        self.kind.retention()
    }

    /// The object key as the bucket sees it. No leading slash: S3 keys are not paths.
    #[must_use]
    pub fn to_path(&self) -> String {
        let workspace = self
            .workspace
            .map_or_else(|| WORKSPACE_SENTINEL.to_owned(), |id| id.to_string());
        format!(
            "{}/{}/{}/{}/{}/{}",
            self.retention(),
            self.team,
            workspace,
            self.kind,
            self.id.hyphenated(),
            self.filename
        )
    }

    /// Rebuild a key from a path (a listing result, or a database column).
    ///
    /// Every component is re-validated, including the filename. A key this crate did not write is
    /// refused rather than trusted.
    pub fn parse(path: &str) -> Result<Self, KeyError> {
        let segments: Vec<&str> = path.split('/').collect();
        let Ok(parts) = <[&str; KEY_SEGMENTS]>::try_from(segments.as_slice()) else {
            return Err(KeyError::WrongSegmentCount {
                found: segments.len(),
            });
        };
        let [retention, team, workspace, kind, id, filename] = parts;

        let retention =
            RetentionClass::from_prefix(retention).ok_or_else(|| KeyError::UnknownRetention {
                value: truncate(retention),
            })?;
        let kind = ObjectKind::from_segment(kind).ok_or_else(|| KeyError::UnknownKind {
            value: truncate(kind),
        })?;
        if kind.retention() != retention {
            return Err(KeyError::RetentionMismatch {
                kind,
                found: retention,
                expected: kind.retention(),
            });
        }

        let team = TeamId::from_uuid(canonical_uuid(team)?);
        let workspace = if workspace == WORKSPACE_SENTINEL {
            None
        } else {
            Some(WorkspaceId::from_uuid(canonical_uuid(workspace)?))
        };
        if kind.is_team_scoped() != workspace.is_none() {
            return Err(KeyError::WrongScope {
                kind,
                expected: if kind.is_team_scoped() {
                    "team"
                } else {
                    "workspace"
                },
            });
        }

        Ok(Self {
            team,
            workspace,
            kind,
            id: canonical_uuid(id)?,
            filename: FileName::new(filename)?,
        })
    }
}

impl fmt::Display for StorageKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_path())
    }
}

/// A listing scope.
///
/// Every constructor takes a [`TeamId`], so an unscoped listing cannot be expressed.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct KeyPrefix {
    prefix: String,
    retention: RetentionClass,
}

impl KeyPrefix {
    /// Everything one team holds in one retention class.
    #[must_use]
    pub fn team(retention: RetentionClass, team: TeamId) -> Self {
        Self {
            prefix: format!("{retention}/{team}/"),
            retention,
        }
    }

    /// Everything one workspace holds in one retention class.
    #[must_use]
    pub fn workspace(retention: RetentionClass, team: TeamId, workspace: WorkspaceId) -> Self {
        Self {
            prefix: format!("{retention}/{team}/{workspace}/"),
            retention,
        }
    }

    /// One kind within one workspace. The retention class comes from the kind.
    pub fn kind(team: TeamId, workspace: WorkspaceId, kind: ObjectKind) -> Result<Self, KeyError> {
        if kind.is_team_scoped() {
            return Err(KeyError::WrongScope {
                kind,
                expected: "team",
            });
        }
        let retention = kind.retention();
        Ok(Self {
            prefix: format!("{retention}/{team}/{workspace}/{kind}/"),
            retention,
        })
    }

    /// One entity's objects of one kind, addressed without holding a key for any of them.
    ///
    /// For teardown: it deletes by the row being removed, not by tenancy, so a tenant's uploads
    /// ([`ObjectKind::Asset`]) beside our renders are not swept. Team-scoped kinds are refused.
    ///
    /// # Errors
    ///
    /// [`KeyError::WrongScope`] for a team-scoped kind.
    pub fn entity(
        team: TeamId,
        workspace: WorkspaceId,
        kind: ObjectKind,
        entity: Uuid,
    ) -> Result<Self, KeyError> {
        if kind.is_team_scoped() {
            return Err(KeyError::WrongScope {
                kind,
                expected: "team",
            });
        }
        let retention = kind.retention();
        Ok(Self {
            prefix: format!(
                "{retention}/{team}/{workspace}/{kind}/{}/",
                entity.hyphenated()
            ),
            retention,
        })
    }

    /// Every file belonging to one entity — all the frames of one render, all the assets of one
    /// upload group.
    #[must_use]
    pub fn object(key: &StorageKey) -> Self {
        let workspace = key
            .workspace()
            .map_or_else(|| WORKSPACE_SENTINEL.to_owned(), |id| id.to_string());
        Self {
            prefix: format!(
                "{}/{}/{}/{}/{}/",
                key.retention(),
                key.team(),
                workspace,
                key.kind(),
                key.id().hyphenated()
            ),
            retention: key.retention(),
        }
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.prefix
    }

    #[must_use]
    pub const fn retention(&self) -> RetentionClass {
        self.retention
    }

    /// Whether a key string falls inside this prefix. Every prefix ends with `/`, so a sibling id
    /// with the same leading characters cannot match.
    #[must_use]
    pub fn contains(&self, path: &str) -> bool {
        path.starts_with(&self.prefix)
    }
}

impl fmt::Display for KeyPrefix {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.prefix)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use looptake_core::SeededEntropy;

    fn ids() -> (TeamId, WorkspaceId, Uuid) {
        let entropy = SeededEntropy::for_tests(7);
        (
            TeamId::generate(&entropy),
            WorkspaceId::generate(&entropy),
            looptake_core::uuid_v4(&entropy),
        )
    }

    fn key(filename: &str) -> Result<StorageKey, KeyError> {
        let (team, workspace, id) = ids();
        StorageKey::new(team, workspace, ObjectKind::Render, id, filename)
    }

    #[test]
    fn traversal_never_reaches_a_key() {
        // Real payload shapes: traversal, encoded forms, and the `....//` stripper trick.
        for hostile in [
            "..",
            "../../invoice.pdf",
            "..%2f..%2fsecret.mp4",
            "%2e%2e/x.mp4",
            "....//x.mp4",
            "a/../b.mp4",
        ] {
            assert!(
                key(hostile).is_err(),
                "{hostile:?} was accepted as a filename"
            );
        }
    }

    #[test]
    fn the_filename_charset_is_an_allowlist_over_every_byte_and_every_position() {
        // Exhaustive over all 256 bytes: which bytes get through is the security boundary.
        for byte in 0..=u8::MAX {
            let ch = char::from(byte);
            let allowed = byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-');
            // Three positions, because a scanner with an off-by-one is correct at two of them.
            for candidate in [
                format!("{ch}ab.mp4"),
                format!("a{ch}b.mp4"),
                format!("ab{ch}.mp4"),
            ] {
                let verdict = FileName::new(&candidate);
                if allowed {
                    // `.` is allowed, but leading and doubled dots are refused below, so only the interior
                    // position is asserted.
                    if byte != b'.' {
                        assert!(verdict.is_ok(), "{candidate:?} was refused: {verdict:?}");
                    }
                    continue;
                }
                let err = verdict.expect_err(&format!("0x{byte:02x} accepted in {candidate:?}"));
                assert!(
                    matches!(err, KeyError::IllegalCharacter { .. }),
                    "0x{byte:02x}: {err:?}"
                );
                if byte.is_ascii() {
                    // A byte above 0x7f arrives as two UTF-8 bytes, so only the ASCII half asserts the byte.
                    assert!(
                        matches!(err, KeyError::IllegalCharacter { byte: found, .. } if found == byte),
                        "0x{byte:02x} was reported as {err:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn every_encoded_spelling_of_a_traversal_dies_at_the_percent_sign() {
        // `%` is not in the allowlist, so every encoded form is one rejection with one reason.
        for hostile in [
            "..%2f..%2fsecret.mp4", // single-encoded separator
            "..%2F..%2Fsecret.mp4", // uppercase hex, which a case-sensitive stripper misses
            "%2e%2e%2fx.mp4",       // the dots encoded as well
            "%2E%2E%2Fx.mp4",
            "%252e%252e%252fx.mp4", // double-encoded, for a stack that decodes twice
            "..%c0%afx.mp4",        // overlong UTF-8 for `/`
            "%00.mp4",              // NUL
            "x%00.mp4",
            "x%0d%0ax-amz-acl.mp4", // CRLF, for header injection downstream
            "%2fetc%2fpasswd",
            "..%5c..%5cx.mp4", // backslash, for a Windows-flavoured resolver
            "%u002e%u002e%u2215x.mp4", // the `%u` form some parsers still accept
        ] {
            let err = key(hostile).expect_err("must reject");
            assert!(
                matches!(err, KeyError::IllegalCharacter { byte: b'%', .. }),
                "{hostile:?} was refused as {err:?}; the percent sign must be what stops it, \
                 because that is what proves no decode ever runs"
            );
        }
    }

    #[test]
    fn no_segment_of_a_parsed_key_may_carry_traversal() {
        // `parse` is the wider door: a parsed key is six strings, so every segment is attacked.
        let canonical = [
            "media",
            "11111111-1111-4111-8111-111111111111",
            "22222222-2222-4222-8222-222222222222",
            "render",
            "33333333-3333-4333-8333-333333333333",
            "final.mp4",
        ];
        assert!(
            StorageKey::parse(&canonical.join("/")).is_ok(),
            "the fixture must be valid"
        );

        for index in 0..KEY_SEGMENTS {
            for hostile in [
                "..",
                ".",
                "",
                " ",
                "%2e%2e",
                "..%2f..",
                "a/../b",
                "\0",
                "../../etc",
            ] {
                let mut segments = canonical;
                segments[index] = hostile;
                let path = segments.join("/");
                assert!(
                    StorageKey::parse(&path).is_err(),
                    "segment {index} accepted {hostile:?}: {path}"
                );
            }
        }
    }

    #[test]
    fn separators_and_absolute_paths_are_refused() {
        for hostile in [
            "/etc/passwd",
            "/x.mp4",
            "a/b.mp4",
            "a\\b.mp4",
            "\\\\host\\share.mp4",
        ] {
            let err = key(hostile).expect_err("must reject");
            assert!(
                matches!(err, KeyError::IllegalCharacter { .. }),
                "{hostile:?} -> {err:?}"
            );
        }
    }

    #[test]
    fn nul_and_control_characters_are_refused() {
        // A NUL truncates in whatever C-implemented component eventually sees the key; CR/LF turn
        // an echoed key into header or log injection.
        for hostile in [
            "a\0.mp4",
            "a\u{7f}.mp4",
            "a\r\n.mp4",
            "a\tb.mp4",
            "a\u{1}.mp4",
        ] {
            let err = key(hostile).expect_err("must reject");
            assert!(
                matches!(err, KeyError::IllegalCharacter { .. }),
                "{hostile:?} -> {err:?}"
            );
        }
    }

    #[test]
    fn an_error_never_carries_the_offending_bytes_back_out() {
        // The refusal is logged, so the error must not carry the CRLF the filename could not.
        let err = key("a\r\nx-amz-acl:public-read.mp4").expect_err("must reject");
        let rendered = err.to_string();
        assert!(!rendered.contains('\r'), "{rendered:?}");
        assert!(!rendered.contains('\n'), "{rendered:?}");
        assert!(!rendered.contains("x-amz-acl"), "{rendered:?}");
    }

    #[test]
    fn non_ascii_filenames_are_refused() {
        // A key is not a display name. Non-ASCII would make keys depend on Unicode normalisation and
        // admit RTL override characters.
        for hostile in ["café.mp4", "видео.mp4", "a\u{202e}gpj.mp4", "a\u{200b}.mp4"] {
            assert!(key(hostile).is_err(), "{hostile:?} was accepted");
        }
    }

    #[test]
    fn active_content_extensions_are_refused() {
        // A stored `.html` or `.svg` served from a CDN host under the app's registrable domain is
        // stored XSS with access to the app's cookies.
        for hostile in [
            "x.html", "x.htm", "x.svg", "x.xml", "x.js", "x.mjs", "x.css", "x.xhtml", "x.php",
        ] {
            let err = key(hostile).expect_err("must reject");
            assert!(
                matches!(err, KeyError::UnsupportedExtension { .. }),
                "{hostile:?} -> {err:?}"
            );
        }
        // The double-extension trick, which relies on a server picking the *first* extension.
        assert!(key("invoice.pdf.html").is_err());
        // ...and its inverse, which is fine: the last extension is the one we honour.
        assert!(key("invoice.html.pdf").is_ok());
    }

    #[test]
    fn extensions_are_case_sensitive_so_one_object_has_one_key() {
        assert!(key("clip.mp4").is_ok());
        assert!(
            key("clip.MP4").is_err(),
            "two spellings would be two keys for one object"
        );
    }

    #[test]
    fn a_filename_needs_a_stem_and_an_extension() {
        assert!(matches!(
            key("noextension"),
            Err(KeyError::MissingExtension)
        ));
        assert!(matches!(key(".mp4"), Err(KeyError::LeadingDot)));
        assert!(matches!(key("x."), Err(KeyError::MissingExtension)));
        assert!(matches!(key(""), Err(KeyError::EmptyFileName)));
    }

    #[test]
    fn filenames_are_length_capped() {
        // An S3 key is capped at 1024 bytes and the five preceding segments already spend ~130.
        let long = format!("{}.mp4", "a".repeat(FileName::MAX_LEN));
        assert!(matches!(key(&long), Err(KeyError::FileNameTooLong { .. })));
        let ok = format!("{}.mp4", "a".repeat(FileName::MAX_LEN - 4));
        assert!(key(&ok).is_ok());
    }

    #[test]
    fn ordinary_generated_filenames_are_accepted() {
        // The validator must admit what this product produces, or callers will route around it.
        for good in [
            "final.mp4",
            "frame-000123.png",
            "deck.json",
            "voice-over_en-US.m4a",
            "thumb.webp",
            "2026-08-invoice.pdf",
            "captions.vtt",
            "Inter-Bold.woff2",
        ] {
            assert!(key(good).is_ok(), "{good:?} was refused");
        }
    }

    #[test]
    fn the_extension_table_is_sorted_and_free_of_duplicates() {
        // `content_type_for` binary searches the table; a duplicate row is unreachable.
        let mut sorted = EXTENSIONS.to_vec();
        sorted.sort_by(|a, b| a.0.cmp(b.0));
        assert_eq!(
            sorted,
            EXTENSIONS.to_vec(),
            "EXTENSIONS must stay sorted by extension"
        );
        let mut names: Vec<&str> = EXTENSIONS.iter().map(|(ext, _)| *ext).collect();
        names.dedup();
        assert_eq!(
            names.len(),
            EXTENSIONS.len(),
            "duplicate extension in the table"
        );
        for (ext, _) in EXTENSIONS {
            assert!(
                ext.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()),
                "{ext} would never match, because filenames are matched case-sensitively"
            );
        }
    }

    #[test]
    fn only_passive_media_is_served_inline() {
        // PDF renders in the browser's viewer, which runs embedded JavaScript.
        let name = |n: &str| FileName::new(n).expect("valid");
        assert_eq!(name("a.mp4").content_disposition(), "inline");
        assert_eq!(name("a.png").content_disposition(), "inline");
        assert_eq!(name("a.m4a").content_disposition(), "inline");
        assert_eq!(name("a.pdf").content_disposition(), "attachment");
        assert_eq!(name("a.json").content_disposition(), "attachment");
        assert_eq!(name("a.zip").content_disposition(), "attachment");
        assert_eq!(name("a.txt").content_disposition(), "attachment");
    }

    #[test]
    fn content_type_comes_from_the_extension_we_chose() {
        let name = |n: &str| FileName::new(n).expect("valid");
        assert_eq!(name("a.mp4").content_type(), "video/mp4");
        assert_eq!(name("a.jpg").content_type(), "image/jpeg");
        assert_eq!(name("a.jpeg").content_type(), "image/jpeg");
        assert_eq!(name("a.woff2").content_type(), "font/woff2");
    }

    #[test]
    fn the_layout_is_the_one_the_lifecycle_rules_assume() {
        let team = TeamId::from_uuid(
            Uuid::try_parse("11111111-1111-4111-8111-111111111111").expect("uuid"),
        );
        let workspace = WorkspaceId::from_uuid(
            Uuid::try_parse("22222222-2222-4222-8222-222222222222").expect("uuid"),
        );
        let id = Uuid::try_parse("33333333-3333-4333-8333-333333333333").expect("uuid");

        let render = StorageKey::new(team, workspace, ObjectKind::Render, id, "final.mp4")
            .expect("valid key");
        assert_eq!(
            render.to_path(),
            "media/11111111-1111-4111-8111-111111111111/\
             22222222-2222-4222-8222-222222222222/render/\
             33333333-3333-4333-8333-333333333333/final.mp4"
        );

        // The scratch sibling of the same content piece sits under a different leading segment, so
        // the expiry rule that owns one cannot reach the other.
        let frame = StorageKey::new(team, workspace, ObjectKind::Frame, id, "frame-000001.png")
            .expect("valid key");
        assert!(
            frame
                .to_path()
                .starts_with(&RetentionClass::Scratch.lifecycle_prefix())
        );
        assert!(
            !render
                .to_path()
                .starts_with(&RetentionClass::Scratch.lifecycle_prefix())
        );
    }

    #[test]
    fn team_scoped_objects_use_the_sentinel_and_survive_workspace_deletion() {
        let (team, workspace, id) = ids();
        let invoice = StorageKey::team_scoped(team, ObjectKind::Invoice, id, "2026-08.pdf")
            .expect("valid key");
        assert!(invoice.to_path().contains(WORKSPACE_SENTINEL));
        assert_eq!(invoice.workspace(), None);
        // A "delete this workspace" sweep lists by workspace prefix. The invoice is not in it.
        let sweep = KeyPrefix::workspace(RetentionClass::Invoice, team, workspace);
        assert!(!sweep.contains(&invoice.to_path()));
    }

    #[test]
    fn the_sentinel_cannot_collide_with_a_workspace_id() {
        // `_` is not a hex digit, so this is structural rather than improbable.
        assert!(WORKSPACE_SENTINEL.starts_with('_'));
        assert!(Uuid::try_parse(WORKSPACE_SENTINEL).is_err());
    }

    #[test]
    fn scope_is_enforced_by_the_constructor() {
        let (team, workspace, id) = ids();
        assert!(matches!(
            StorageKey::new(team, workspace, ObjectKind::Invoice, id, "x.pdf"),
            Err(KeyError::WrongScope { .. })
        ));
        assert!(matches!(
            StorageKey::team_scoped(team, ObjectKind::Render, id, "x.mp4"),
            Err(KeyError::WrongScope { .. })
        ));
    }

    #[test]
    fn every_kind_round_trips_through_the_path() {
        let (team, workspace, id) = ids();
        for kind in ObjectKind::ALL {
            let built = if kind.is_team_scoped() {
                StorageKey::team_scoped(team, kind, id, "x.pdf")
            } else {
                StorageKey::new(team, workspace, kind, id, "x.pdf")
            }
            .expect("valid key");
            let path = built.to_path();
            let parsed = StorageKey::parse(&path).expect("parse");
            assert_eq!(parsed, built, "{kind} did not round-trip");
            assert_eq!(parsed.to_path(), path);
        }
    }

    #[test]
    fn parse_refuses_anything_it_did_not_write() {
        // A hand-edited or imported key is refused rather than repaired.
        let base = "media/11111111-1111-4111-8111-111111111111/\
                    22222222-2222-4222-8222-222222222222/render/\
                    33333333-3333-4333-8333-333333333333/final.mp4";
        assert!(StorageKey::parse(base).is_ok());

        // Too few and too many segments.
        assert!(matches!(
            StorageKey::parse("media/x/y/render/z"),
            Err(KeyError::WrongSegmentCount { found: 5 })
        ));
        assert!(StorageKey::parse(&format!("{base}/extra")).is_err());

        // A leading slash is a different key that some middleware collapses and some does not.
        assert!(StorageKey::parse(&format!("/{base}")).is_err());

        // Uppercase UUIDs parse but do not render back identically, so accepting them would make
        // two key strings resolve to one `StorageKey`.
        assert!(matches!(
            StorageKey::parse(&base.to_uppercase()),
            Err(KeyError::UnknownRetention { .. } | KeyError::NonCanonicalId { .. })
        ));

        // The retention segment must agree with what the kind implies. A `render` filed under
        // `scratch/` is an object one lifecycle rule believes it owns and another does not.
        assert!(matches!(
            StorageKey::parse(&base.replacen("media/", "scratch/", 1)),
            Err(KeyError::RetentionMismatch { .. })
        ));

        // ...and the filename in a parsed key is validated exactly as a constructed one is.
        assert!(StorageKey::parse(&base.replace("final.mp4", "final.html")).is_err());
    }

    #[test]
    fn every_prefix_ends_with_a_separator() {
        // Without the trailing `/`, the prefix for team `…aaa` also lists team `…aaab`.
        let (team, workspace, _) = ids();
        let prefixes = [
            KeyPrefix::team(RetentionClass::Media, team),
            KeyPrefix::workspace(RetentionClass::Media, team, workspace),
            KeyPrefix::kind(team, workspace, ObjectKind::Render).expect("workspace-scoped"),
            KeyPrefix::object(&key("final.mp4").expect("valid")),
        ];
        for prefix in prefixes {
            assert!(prefix.as_str().ends_with('/'), "{prefix}");
        }
    }

    #[test]
    fn a_prefix_cannot_be_built_without_a_tenant() {
        // No constructor takes a bare string; the observable consequence is that every prefix names a team.
        let (team, workspace, _) = ids();
        for prefix in [
            KeyPrefix::team(RetentionClass::Media, team),
            KeyPrefix::workspace(RetentionClass::Media, team, workspace),
        ] {
            assert!(prefix.as_str().contains(&team.to_string()), "{prefix}");
        }
    }

    #[test]
    fn one_teams_prefix_never_matches_another_teams_key() {
        let entropy = SeededEntropy::for_tests(11);
        let (mine, theirs) = (TeamId::generate(&entropy), TeamId::generate(&entropy));
        let workspace = WorkspaceId::generate(&entropy);
        let id = looptake_core::uuid_v4(&entropy);
        let theirs_key =
            StorageKey::new(theirs, workspace, ObjectKind::Render, id, "final.mp4").expect("valid");
        assert!(!KeyPrefix::team(RetentionClass::Media, mine).contains(&theirs_key.to_path()));
        assert!(KeyPrefix::team(RetentionClass::Media, theirs).contains(&theirs_key.to_path()));
    }
}
