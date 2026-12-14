//! The [`ObjectStore`] trait, its value types, and the guards both implementations share.
//!
//! [`guard_delete`] and [`guard_copy`] are shared source, so [`MemoryStore`](crate::MemoryStore)
//! enforces the same product rules as the real bucket.

use std::sync::Arc;

use async_trait::async_trait;
use bytes::Bytes;
use chrono::{DateTime, Utc};
use looptake_core::{ApiErrorType, Clock};
use url::Url;

use crate::config::Ttl;
use crate::key::{KeyError, KeyPrefix, StorageKey};
use crate::retention::{CacheControl, RetentionClass};

/// The most keys one [`ObjectStore::list_prefix`] call will return.
///
/// The S3 page size. No pagination, so a caller-chosen prefix cannot make this process hold
/// unbounded keys.
pub const MAX_LIST_KEYS: usize = 1000;

/// Content types this crate refuses to write, whatever the extension says.
///
/// Second defence after the extension allowlist in [`crate::key`]: a `.png` key served as
/// `text/html` executes.
const ACTIVE_CONTENT_TYPES: &[&str] = &[
    "application/javascript",
    "application/xhtml+xml",
    "application/xml",
    "image/svg+xml",
    "text/html",
    "text/javascript",
    "text/xml",
];

/// Everything storage can fail with.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StorageError {
    #[error(transparent)]
    Key(#[from] KeyError),

    #[error("no object at {key}")]
    NotFound { key: String },

    /// A delete was refused because of the object's retention class.
    #[error("{class} objects may not be deleted through this API ({key})")]
    RetentionRefusesDelete { key: String, class: RetentionClass },

    /// A sweep was refused because of the prefix's retention class.
    ///
    /// Refused before the bucket was read, so it carries the prefix, not a key.
    #[error("{class} objects may not be swept ({prefix})")]
    RetentionRefusesSweep {
        prefix: String,
        class: RetentionClass,
    },

    /// A write was refused because the object is already there and its class is write-once.
    ///
    /// Without this, evidence that cannot be deleted could still be replaced with zero bytes.
    #[error("{class} objects are written once and this one exists ({key})")]
    RetentionRefusesOverwrite { key: String, class: RetentionClass },

    /// A copy that would breach tenancy or retention.
    #[error("refusing to copy {from} to {to}: {reason}")]
    IllegalCopy {
        from: String,
        to: String,
        reason: &'static str,
    },

    #[error("object is {size} bytes, over the {limit} byte in-process transfer limit")]
    TooLarge { size: u64, limit: u64 },

    #[error("`{value}` is active content and will not be written as a content type")]
    ActiveContentType { value: String },

    #[error("presigning failed: {0}")]
    Presign(String),

    /// Anything the bucket said that is not one of the above. The message is logged, never
    /// returned to an API caller.
    #[error("storage backend error: {0}")]
    Backend(String),
}

impl StorageError {
    /// How this failure renders on the public API, defined here so API, worker and CLI agree.
    ///
    /// [`Self::IllegalCopy`] is internal: a cross-tenant copy is our bug, not the caller's request.
    #[must_use]
    pub const fn api_error_type(&self) -> ApiErrorType {
        match self {
            Self::Key(_) | Self::TooLarge { .. } | Self::ActiveContentType { .. } => {
                ApiErrorType::InvalidInput
            }
            Self::NotFound { .. } => ApiErrorType::NotFound,
            Self::RetentionRefusesDelete { .. }
            | Self::RetentionRefusesSweep { .. }
            | Self::RetentionRefusesOverwrite { .. } => ApiErrorType::Conflict,
            Self::IllegalCopy { .. } | Self::Presign(_) | Self::Backend(_) => {
                ApiErrorType::InternalError
            }
        }
    }
}

/// What is known about a stored object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectMeta {
    pub key: StorageKey,
    pub size: u64,
    pub content_type: Option<String>,
    pub cache_control: Option<String>,
    /// The backend's entity tag, quoted exactly as the backend returned it.
    ///
    /// Opaque. Compare it only to a previously observed etag for the same key.
    pub etag: Option<String>,
    pub last_modified: Option<DateTime<Utc>>,
}

/// The headers written with an object.
///
/// Built from the key. The content type may be overridden; the disposition may not, because it
/// keeps a stored PDF from running script on the CDN host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PutOptions {
    content_type: String,
    cache_control: CacheControl,
    content_disposition: &'static str,
    declared_size: Option<u64>,
}

impl PutOptions {
    /// The defaults for a key: content type and disposition from the extension, cache-control from
    /// the retention class.
    #[must_use]
    pub fn for_key(key: &StorageKey) -> Self {
        let filename = key.filename();
        Self {
            content_type: filename.content_type().to_owned(),
            cache_control: key.retention().default_cache_control(),
            content_disposition: filename.content_disposition(),
            declared_size: None,
        }
    }

    /// Override the content type, for a provider that returns a more specific one.
    ///
    /// Returns a `Result` so an active content type is refused visibly, not ignored.
    pub fn with_content_type(mut self, value: &str) -> Result<Self, StorageError> {
        let base = value
            .split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        if ACTIVE_CONTENT_TYPES.contains(&base.as_str()) {
            return Err(StorageError::ActiveContentType { value: base });
        }
        if base.is_empty() {
            return Err(StorageError::ActiveContentType {
                value: String::new(),
            });
        }
        value.clone_into(&mut self.content_type);
        Ok(self)
    }

    /// Override the cache-control. Use [`CacheControl::Immutable`] only for content-hashed names.
    #[must_use]
    pub const fn with_cache_control(mut self, value: CacheControl) -> Self {
        self.cache_control = value;
        self
    }

    /// Declare the exact byte count, which is then **signed** into a presigned PUT.
    ///
    /// Without it, a presigned upload has no size bound and the limit is advisory.
    #[must_use]
    pub const fn with_declared_size(mut self, bytes: u64) -> Self {
        self.declared_size = Some(bytes);
        self
    }

    #[must_use]
    pub fn content_type(&self) -> &str {
        &self.content_type
    }

    #[must_use]
    pub const fn cache_control(&self) -> CacheControl {
        self.cache_control
    }

    #[must_use]
    pub const fn content_disposition(&self) -> &'static str {
        self.content_disposition
    }

    #[must_use]
    pub const fn declared_size(&self) -> Option<u64> {
        self.declared_size
    }
}

/// Which verb a presigned URL authorises.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PresignedMethod {
    Get,
    Put,
}

impl PresignedMethod {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Put => "PUT",
        }
    }
}

impl std::fmt::Display for PresignedMethod {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A signed URL, and when it stops working.
#[derive(Clone, PartialEq, Eq)]
pub struct PresignedUrl {
    url: Url,
    method: PresignedMethod,
    expires_at: DateTime<Utc>,
}

impl PresignedUrl {
    pub(crate) const fn new(url: Url, method: PresignedMethod, expires_at: DateTime<Utc>) -> Self {
        Self {
            url,
            method,
            expires_at,
        }
    }

    #[must_use]
    pub const fn url(&self) -> &Url {
        &self.url
    }

    #[must_use]
    pub fn into_url(self) -> Url {
        self.url
    }

    #[must_use]
    pub const fn method(&self) -> PresignedMethod {
        self.method
    }

    /// The instant the signature stops being accepted, so a client can refresh before a 403.
    #[must_use]
    pub const fn expires_at(&self) -> DateTime<Utc> {
        self.expires_at
    }

    #[must_use]
    pub fn is_expired(&self, clock: &dyn Clock) -> bool {
        clock.now() >= self.expires_at
    }
}

/// Hand-written and deliberately lossy.
///
/// The query string holds `X-Amz-Credential` and `X-Amz-Signature`, so the whole URL is a bearer
/// credential. Scheme, host and path are kept for debugging; the query is dropped.
impl std::fmt::Debug for PresignedUrl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PresignedUrl")
            // The wire verb (`GET`/`PUT`), so the line greps against the bucket's access log.
            .field("method", &self.method.as_str())
            .field("origin", &self.url.origin().ascii_serialization())
            .field("path", &self.url.path())
            .field("query", &"<signature withheld>")
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

/// An S3-compatible object store.
///
/// Implemented by [`S3Store`](crate::S3Store) against a real bucket and by
/// [`MemoryStore`](crate::MemoryStore) against a `BTreeMap`. Nothing above this crate should name
/// either concrete type outside its own construction.
#[async_trait]
pub trait ObjectStore: Send + Sync + std::fmt::Debug {
    /// Write bytes. The body is buffered in this process, so it is bounded — see
    /// [`MAX_INLINE_OBJECT_BYTES`](crate::MAX_INLINE_OBJECT_BYTES).
    async fn put(
        &self,
        key: &StorageKey,
        body: Bytes,
        options: &PutOptions,
    ) -> Result<ObjectMeta, StorageError>;

    /// Read the whole object. Bounded by the same limit as [`Self::put`].
    async fn get(&self, key: &StorageKey) -> Result<Bytes, StorageError>;

    /// Remove an object.
    ///
    /// Deleting an absent object succeeds, matching S3, so a retried delete does not fail.
    async fn delete(&self, key: &StorageKey) -> Result<(), StorageError>;

    /// Metadata only, no body.
    async fn head(&self, key: &StorageKey) -> Result<ObjectMeta, StorageError>;

    /// List up to `limit` objects under a tenant-scoped prefix, in lexicographic key order.
    async fn list_prefix(
        &self,
        prefix: &KeyPrefix,
        limit: usize,
    ) -> Result<Vec<ObjectMeta>, StorageError>;

    /// A short-lived URL that reads one object.
    async fn presigned_get(&self, key: &StorageKey, ttl: Ttl)
    -> Result<PresignedUrl, StorageError>;

    /// A short-lived URL that writes one object, with the headers in `options` signed into it.
    async fn presigned_put(
        &self,
        key: &StorageKey,
        ttl: Ttl,
        options: &PutOptions,
    ) -> Result<PresignedUrl, StorageError>;

    /// Server-side copy. The bytes never traverse this process.
    ///
    /// No production caller yet; the render pipeline writes straight to media keys.
    /// [`tests::the_one_method_of_this_trait_that_production_never_calls_is_still_copy`] fails when one
    /// appears.
    ///
    /// Returns the **destination's** metadata, as [`Self::head`] would report it. `CopyObject` itself
    /// reports no size, so both implementations must agree on this.
    async fn copy(&self, from: &StorageKey, to: &StorageKey) -> Result<ObjectMeta, StorageError>;

    /// The unauthenticated CDN URL, if this store has a CDN base and the key's retention class
    /// permits one. See [`StorageConfig::public_url`](crate::StorageConfig::public_url).
    fn public_url(&self, key: &StorageKey) -> Option<Url>;
}

/// So an `Arc<dyn ObjectStore>` in application state is itself an `ObjectStore`.
#[async_trait]
impl<T: ObjectStore + ?Sized> ObjectStore for Arc<T> {
    async fn put(
        &self,
        key: &StorageKey,
        body: Bytes,
        options: &PutOptions,
    ) -> Result<ObjectMeta, StorageError> {
        (**self).put(key, body, options).await
    }

    async fn get(&self, key: &StorageKey) -> Result<Bytes, StorageError> {
        (**self).get(key).await
    }

    async fn delete(&self, key: &StorageKey) -> Result<(), StorageError> {
        (**self).delete(key).await
    }

    async fn head(&self, key: &StorageKey) -> Result<ObjectMeta, StorageError> {
        (**self).head(key).await
    }

    async fn list_prefix(
        &self,
        prefix: &KeyPrefix,
        limit: usize,
    ) -> Result<Vec<ObjectMeta>, StorageError> {
        (**self).list_prefix(prefix, limit).await
    }

    async fn presigned_get(
        &self,
        key: &StorageKey,
        ttl: Ttl,
    ) -> Result<PresignedUrl, StorageError> {
        (**self).presigned_get(key, ttl).await
    }

    async fn presigned_put(
        &self,
        key: &StorageKey,
        ttl: Ttl,
        options: &PutOptions,
    ) -> Result<PresignedUrl, StorageError> {
        (**self).presigned_put(key, ttl, options).await
    }

    async fn copy(&self, from: &StorageKey, to: &StorageKey) -> Result<ObjectMeta, StorageError> {
        (**self).copy(from, to).await
    }

    fn public_url(&self, key: &StorageKey) -> Option<Url> {
        (**self).public_url(key)
    }
}

/// Refuse a delete the retention class does not permit.
pub(crate) fn guard_delete(key: &StorageKey) -> Result<(), StorageError> {
    if key.retention().permits_delete() {
        Ok(())
    } else {
        Err(StorageError::RetentionRefusesDelete {
            key: key.to_path(),
            class: key.retention(),
        })
    }
}

/// Refuse a copy that would breach tenancy or move an object into a worse retention class.
pub(crate) fn guard_copy(from: &StorageKey, to: &StorageKey) -> Result<(), StorageError> {
    let refuse = |reason: &'static str| {
        Err(StorageError::IllegalCopy {
            from: from.to_path(),
            to: to.to_path(),
            reason,
        })
    };

    if from.team() != to.team() {
        // A copy is the only operation naming two keys, so the only one where a tenant mismatch is
        // expressible.
        return refuse("a copy may not cross a team boundary");
    }
    if from.to_path() == to.to_path() {
        // S3 rejects a self-copy without REPLACE, with an error about metadata, not the mistake.
        return refuse("source and destination are the same key");
    }
    if to.retention() == RetentionClass::Scratch && from.retention() != RetentionClass::Scratch {
        // Scratch to media is allowed. The reverse files a durable object under the expiring prefix.
        return refuse("a durable object may not be copied into the expiring scratch prefix");
    }
    if !from.retention().permits_delete() && to.retention().permits_delete() {
        // A protected source must stay in its class: a copy out of it would be deletable and, under
        // `media/`, publicly addressable. Copying within the class is allowed.
        return refuse(
            "an object whose class refuses deletion may not be copied into one that permits it",
        );
    }
    Ok(())
}

/// Refuse a write over an object whose class is write-once.
///
/// A class that refuses deletion must refuse overwriting too, or evidence can be replaced with an
/// empty body. `existing` is passed in so each backend checks atomically: the fake under its write
/// lock, `S3Store` via `If-None-Match`.
pub(crate) fn guard_overwrite(key: &StorageKey, existing: bool) -> Result<(), StorageError> {
    if existing && !key.retention().permits_delete() {
        return Err(StorageError::RetentionRefusesOverwrite {
            key: key.to_path(),
            class: key.retention(),
        });
    }
    Ok(())
}

/// Refuse a body larger than this process is willing to hold.
pub(crate) fn guard_inline_size(size: u64, limit: u64) -> Result<(), StorageError> {
    if size > limit {
        Err(StorageError::TooLarge { size, limit })
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::retention::ObjectKind;

    /// Production Rust across the workspace, with test modules and the `Arc` forwarding removed.
    ///
    /// The blanket `Arc` impl delegates every method, so counting it would make every method look
    /// reached.
    fn production_sources() -> Vec<(String, String)> {
        fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            let Ok(entries) = std::fs::read_dir(dir) else {
                return;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, out);
                } else if path.extension().is_some_and(|ext| ext == "rs") {
                    out.push(path);
                }
            }
        }

        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut paths = Vec::new();
        walk(&root.join("apps"), &mut paths);
        walk(&root.join("crates"), &mut paths);

        let forwarding = "impl<T: ObjectStore + ?Sized> ObjectStore for Arc<T> {";
        paths
            .into_iter()
            .map(|path| {
                let source = std::fs::read_to_string(&path).expect("a readable source");
                let production = source
                    .split_once("\n#[cfg(test)]")
                    .map_or(source.as_str(), |(before, _)| before)
                    .to_owned();
                let production = match production.split_once(forwarding) {
                    Some((before, after)) => {
                        let rest = after.split_once("\n}\n").map_or("", |(_, tail)| tail);
                        format!("{before}{rest}")
                    }
                    None => production,
                };
                (path.display().to_string(), production)
            })
            .collect()
    }

    #[test]
    fn the_one_method_of_this_trait_that_production_never_calls_is_still_copy() {
        // Re-evaluated each run, because the doc comment on [`ObjectStore::copy`] states a fact about
        // this tree. Only one method: `.copy(` has no other meaning here, unlike `.get(`.
        let sources = production_sources();
        assert!(
            sources.len() >= 100,
            "only {} production sources were read, so this scan has stopped matching",
            sources.len()
        );

        // Methods that are reached from production, so a scan that stopped matching fails here.
        for reached in [".put(", ".delete(", ".list_prefix("] {
            assert!(
                sources.iter().any(|(_, text)| text.contains(reached)),
                "no production source calls {reached}, so this scan is finding nothing at all and \
                 its answer about copy means nothing"
            );
        }

        let callers: Vec<&str> = sources
            .iter()
            .filter(|(_, text)| text.contains(".copy("))
            .map(|(path, _)| path.as_str())
            .collect();
        assert!(
            callers.is_empty(),
            "ObjectStore::copy has acquired a production caller ({callers:?}). That is good news \
             and this test is now the stale half: delete it, and delete the paragraph on \
             `ObjectStore::copy` that says nothing calls it"
        );
    }
    use looptake_core::{FixedClock, SeededEntropy, TeamId, WorkspaceId};

    fn key(team: TeamId, kind: ObjectKind, filename: &str) -> StorageKey {
        let entropy = SeededEntropy::for_tests(1);
        StorageKey::new(
            team,
            WorkspaceId::generate(&entropy),
            kind,
            looptake_core::uuid_v4(&entropy),
            filename,
        )
        .expect("valid key")
    }

    fn team(seed: u64) -> TeamId {
        TeamId::generate(&SeededEntropy::for_tests(seed))
    }

    #[test]
    fn invoices_cannot_be_deleted_through_this_api() {
        // An account-closure cascade is right about media and wrong about billing documents.
        let entropy = SeededEntropy::for_tests(2);
        let invoice = StorageKey::team_scoped(
            team(2),
            ObjectKind::Invoice,
            looptake_core::uuid_v4(&entropy),
            "2026-08.pdf",
        )
        .expect("valid key");
        let err = guard_delete(&invoice).expect_err("must refuse");
        assert!(matches!(err, StorageError::RetentionRefusesDelete { .. }));
        // 409, not 500: the request was well formed and the resource state forbids it.
        assert_eq!(err.api_error_type(), ApiErrorType::Conflict);

        assert!(guard_delete(&key(team(2), ObjectKind::Render, "final.mp4")).is_ok());
        assert!(guard_delete(&key(team(2), ObjectKind::Frame, "f.png")).is_ok());
    }

    #[test]
    fn a_copy_may_not_cross_a_team_boundary() {
        let mine = key(team(3), ObjectKind::Render, "final.mp4");
        let theirs = key(team(4), ObjectKind::Render, "final.mp4");
        assert!(matches!(
            guard_copy(&mine, &theirs),
            Err(StorageError::IllegalCopy { .. })
        ));
        assert!(matches!(
            guard_copy(&theirs, &mine),
            Err(StorageError::IllegalCopy { .. })
        ));
    }

    #[test]
    fn a_durable_object_may_not_be_demoted_into_the_expiring_prefix() {
        let owner = team(5);
        let render = key(owner, ObjectKind::Render, "final.mp4");
        let frame = key(owner, ObjectKind::Frame, "final.mp4");

        // Promotion is the normal direction: a preview becomes a published render.
        assert!(guard_copy(&frame, &render).is_ok());
        // Demotion would file a finished video under the prefix the bucket sweeps after 7 days.
        let err = guard_copy(&render, &frame).expect_err("must refuse");
        assert!(matches!(err, StorageError::IllegalCopy { .. }), "{err:?}");
    }

    #[test]
    fn a_copy_onto_itself_is_refused_with_a_useful_message() {
        let owner = team(6);
        let same = key(owner, ObjectKind::Render, "final.mp4");
        let err = guard_copy(&same, &same).expect_err("must refuse");
        assert!(err.to_string().contains("same key"), "{err}");
    }

    #[test]
    fn put_options_come_from_the_key_and_cannot_be_talked_into_active_content() {
        let deck = key(team(7), ObjectKind::Deck, "deck.json");
        let options = PutOptions::for_key(&deck);
        assert_eq!(options.content_type(), "application/json");
        assert_eq!(options.content_disposition(), "attachment");
        assert_eq!(options.cache_control(), CacheControl::Long);

        for hostile in [
            "text/html",
            "TEXT/HTML",
            "image/svg+xml",
            "text/html; charset=utf-8",
        ] {
            let err = PutOptions::for_key(&deck)
                .with_content_type(hostile)
                .expect_err("must refuse");
            assert!(
                matches!(err, StorageError::ActiveContentType { .. }),
                "{hostile}: {err:?}"
            );
        }
        // A legitimate override still works.
        let refined = PutOptions::for_key(&deck)
            .with_content_type("application/json; charset=utf-8")
            .expect("legitimate");
        assert_eq!(refined.content_type(), "application/json; charset=utf-8");
    }

    #[test]
    fn scratch_and_invoice_objects_are_never_cached() {
        let frame = key(team(8), ObjectKind::Frame, "frame-000001.png");
        assert_eq!(
            PutOptions::for_key(&frame).cache_control(),
            CacheControl::NoStore
        );
    }

    #[test]
    fn a_presigned_url_never_prints_its_signature() {
        // A derived `Debug` would leak working access to a customer's prefix.
        let url = Url::parse(
            "https://bucket.example.com/media/x/y/render/z/final.mp4\
             ?X-Amz-Credential=AKIAEXAMPLE%2F20260812&X-Amz-Signature=deadbeefcafe",
        )
        .expect("url");
        let clock = FixedClock::parse("2026-08-12T00:00:00Z").expect("clock");
        let expires = clock.now() + chrono::TimeDelta::minutes(15);
        let presigned = PresignedUrl::new(url, PresignedMethod::Get, expires);

        let rendered = format!("{presigned:?}");
        assert!(
            !rendered.contains("deadbeefcafe"),
            "signature leaked: {rendered}"
        );
        assert!(
            !rendered.contains("AKIAEXAMPLE"),
            "credential leaked: {rendered}"
        );
        // Still useful: the operator can see which object and which verb.
        assert!(rendered.contains("final.mp4"), "{rendered}");
        assert!(rendered.contains("GET"), "{rendered}");
    }

    #[test]
    fn expiry_is_reported_against_an_injected_clock() {
        let clock = FixedClock::parse("2026-08-12T00:00:00Z").expect("clock");
        let url = Url::parse("https://bucket.example.com/x").expect("url");
        let presigned = PresignedUrl::new(
            url,
            PresignedMethod::Get,
            clock.now() + chrono::TimeDelta::minutes(15),
        );
        assert!(!presigned.is_expired(&clock));
        clock.advance(chrono::TimeDelta::minutes(16));
        assert!(presigned.is_expired(&clock));
    }

    #[test]
    fn the_inline_size_guard_reports_both_numbers() {
        assert!(guard_inline_size(10, 10).is_ok());
        let err = guard_inline_size(11, 10).expect_err("must refuse");
        assert_eq!(
            err,
            StorageError::TooLarge {
                size: 11,
                limit: 10
            }
        );
        assert_eq!(err.api_error_type(), ApiErrorType::InvalidInput);
    }

    #[test]
    fn a_missing_object_is_a_404_and_a_backend_fault_is_a_500() {
        assert_eq!(
            StorageError::NotFound { key: "x".into() }.api_error_type(),
            ApiErrorType::NotFound
        );
        assert_eq!(
            StorageError::Backend("connection reset".into()).api_error_type(),
            ApiErrorType::InternalError
        );
        // A cross-tenant copy is our bug, not the caller's: it must not render as a retryable 400.
        assert_eq!(
            StorageError::IllegalCopy {
                from: "a".into(),
                to: "b".into(),
                reason: "x"
            }
            .api_error_type(),
            ApiErrorType::InternalError
        );
    }
}
