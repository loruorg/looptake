//! An in-process [`ObjectStore`] so nothing above this crate needs a bucket to be tested.
//!
//! Not permissive: [`MemoryStore`] runs the same shared guards as [`S3Store`](crate::S3Store).
//! A `BTreeMap` gives the lexicographic order `ListObjectsV2` returns. Its presigned URLs work
//! ([`MemoryStore::resolve_presigned`], [`MemoryStore::upload_to_presigned`]) and honour expiry,
//! verb and signed length.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use bytes::Bytes;
use chrono::{DateTime, TimeDelta, Utc};
use looptake_core::Clock;
use parking_lot::RwLock;
use sha2::{Digest as _, Sha256};
use url::Url;

use crate::config::{MAX_INLINE_OBJECT_BYTES, Ttl, public_url_from};
use crate::key::{KeyPrefix, StorageKey};
use crate::store::{
    MAX_LIST_KEYS, ObjectMeta, ObjectStore, PresignedMethod, PresignedUrl, PutOptions,
    StorageError, guard_copy, guard_delete, guard_inline_size, guard_overwrite,
};

/// The host every [`MemoryStore`] presigned URL points at. `.invalid` (RFC 2606) never resolves.
pub const MEMORY_HOST: &str = "memory.invalid";

/// Query parameter carrying the expiry instant, so [`MemoryStore::resolve_presigned`] can honour
/// it. Not `X-Amz-*`, so nothing mistakes it for a real signature.
const EXPIRES_PARAM: &str = "x-looptake-expires";
const METHOD_PARAM: &str = "x-looptake-method";

/// The two `PutOptions` fields a real presigned PUT signs and this fake therefore enforces.
///
/// Without them the fake would accept any body length under a bounded URL. `Cache-Control` is
/// re-derived from the retention class on arrival, as [`PutOptions::for_key`] would.
const SIZE_PARAM: &str = "x-looptake-content-length";
const TYPE_PARAM: &str = "x-looptake-content-type";

#[derive(Debug, Clone)]
struct StoredObject {
    key: StorageKey,
    body: Bytes,
    content_type: String,
    cache_control: String,
    etag: String,
    last_modified: DateTime<Utc>,
}

impl StoredObject {
    fn meta(&self) -> ObjectMeta {
        ObjectMeta {
            key: self.key.clone(),
            size: self.body.len() as u64,
            content_type: Some(self.content_type.clone()),
            cache_control: Some(self.cache_control.clone()),
            etag: Some(self.etag.clone()),
            last_modified: Some(self.last_modified),
        }
    }
}

/// An [`ObjectStore`] backed by a `parking_lot`-guarded `BTreeMap`.
pub struct MemoryStore {
    objects: RwLock<BTreeMap<String, StoredObject>>,
    clock: Arc<dyn Clock>,
    cdn_base: Option<Url>,
    max_inline_object_bytes: u64,
}

impl MemoryStore {
    /// A store with no CDN base, so [`ObjectStore::public_url`] returns `None` for everything.
    #[must_use]
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self {
            objects: RwLock::new(BTreeMap::new()),
            clock,
            cdn_base: None,
            max_inline_object_bytes: MAX_INLINE_OBJECT_BYTES,
        }
    }

    /// Attach a CDN base, so tests can assert on the URLs the API would hand a browser.
    ///
    /// Takes a parsed [`Url`]; base validation lives in [`StorageConfig`](crate::StorageConfig).
    #[must_use]
    pub fn with_cdn_base(mut self, base: Url) -> Self {
        self.cdn_base = Some(base);
        self
    }

    /// Lower the in-process transfer ceiling, so a test can exercise the limit without allocating
    /// 256 MiB.
    #[must_use]
    pub const fn with_max_inline_object_bytes(mut self, bytes: u64) -> Self {
        self.max_inline_object_bytes = bytes;
        self
    }

    /// How many objects are held.
    #[must_use]
    pub fn len(&self) -> usize {
        self.objects.read().len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.objects.read().is_empty()
    }

    /// Every key currently held, in lexicographic order.
    #[must_use]
    pub fn paths(&self) -> Vec<String> {
        self.objects.read().keys().cloned().collect()
    }

    #[must_use]
    pub fn contains(&self, key: &StorageKey) -> bool {
        self.objects.read().contains_key(&key.to_path())
    }

    /// Follow one of this store's presigned URLs, honouring its expiry.
    pub fn resolve_presigned(&self, url: &Url) -> Result<Bytes, StorageError> {
        let (path, _) = self.authorise(url, PresignedMethod::Get)?;
        self.objects
            .read()
            .get(&path)
            .map(|object| object.body.clone())
            .ok_or(StorageError::NotFound { key: path })
    }

    /// The client-side half of a presigned upload: what the browser does with the URL we minted.
    ///
    /// Stored headers are re-derived from the key, as the bucket does: they were signed at mint time,
    /// not chosen by the URL holder.
    pub fn upload_to_presigned(&self, url: &Url, body: Bytes) -> Result<ObjectMeta, StorageError> {
        let (path, params) = self.authorise(url, PresignedMethod::Put)?;
        // Re-parsed rather than trusted, so an edited URL path cannot store a key that
        // `StorageKey::parse` would refuse.
        let key = StorageKey::parse(&path)?;

        if let Some(declared) = params
            .get(SIZE_PARAM)
            .and_then(|value| value.parse::<u64>().ok())
        {
            let actual = body.len() as u64;
            if declared != actual {
                // `Content-Length` is signed, so a body of a different length is refused.
                return Err(StorageError::Backend(format!(
                    "presigned PUT signed a {declared} byte body and the upload is {actual} bytes"
                )));
            }
        }
        guard_inline_size(body.len() as u64, self.max_inline_object_bytes)?;

        let mut options = PutOptions::for_key(&key);
        if let Some(content_type) = params.get(TYPE_PARAM) {
            options = options.with_content_type(content_type)?;
        }
        self.store_object(&key, body, &options)
    }

    /// Check the parts of a presigned URL this store minted, and hand back the key path it names.
    ///
    /// Shared by the read and write paths so a foreign, expired or wrong-verb URL fails the same way.
    fn authorise(
        &self,
        url: &Url,
        method: PresignedMethod,
    ) -> Result<(String, BTreeMap<String, String>), StorageError> {
        if url.host_str() != Some(MEMORY_HOST) {
            return Err(StorageError::Backend(format!(
                "{url} was not minted by this MemoryStore"
            )));
        }
        let params: BTreeMap<String, String> = url
            .query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();

        let expires = params
            .get(EXPIRES_PARAM)
            .and_then(|value| value.parse::<i64>().ok())
            .and_then(|secs| DateTime::from_timestamp(secs, 0))
            .ok_or_else(|| StorageError::Backend("presigned URL has no expiry".to_owned()))?;
        if self.clock.now() >= expires {
            return Err(StorageError::Backend(format!(
                "presigned URL expired at {expires}"
            )));
        }
        if params.get(METHOD_PARAM).map(String::as_str) != Some(method.as_str()) {
            return Err(StorageError::Backend(format!(
                "presigned URL does not authorise {method}"
            )));
        }

        // Keys are ASCII-safe, so the decode is a no-op today; kept for a future charset change.
        let path = percent_encoding::percent_decode_str(url.path().trim_start_matches('/'))
            .decode_utf8()
            .map_err(|error| StorageError::Backend(error.to_string()))?
            .into_owned();
        Ok((path, params))
    }

    fn presign(
        &self,
        key: &StorageKey,
        ttl: Ttl,
        method: PresignedMethod,
        options: Option<&PutOptions>,
    ) -> Result<PresignedUrl, StorageError> {
        let expires_at = self.expires_at(ttl)?;
        let mut url = Url::parse(&format!("https://{MEMORY_HOST}/"))
            .map_err(|error| StorageError::Presign(error.to_string()))?;
        url.set_path(&key.to_path());
        {
            let mut pairs = url.query_pairs_mut();
            pairs
                .append_pair(METHOD_PARAM, method.as_str())
                .append_pair(EXPIRES_PARAM, &expires_at.timestamp().to_string());
            if let Some(options) = options {
                pairs.append_pair(TYPE_PARAM, options.content_type());
                if let Some(size) = options.declared_size() {
                    pairs.append_pair(SIZE_PARAM, &size.to_string());
                }
            }
        }
        Ok(PresignedUrl::new(url, method, expires_at))
    }

    /// Insert an object and report its metadata.
    ///
    /// Shared by [`ObjectStore::put`] and [`Self::upload_to_presigned`] so both doors store the same thing.
    fn store_object(
        &self,
        key: &StorageKey,
        body: Bytes,
        options: &PutOptions,
    ) -> Result<ObjectMeta, StorageError> {
        let object = StoredObject {
            key: key.clone(),
            etag: etag_for(&body),
            body,
            content_type: options.content_type().to_owned(),
            cache_control: options.cache_control().as_str().to_owned(),
            last_modified: self.clock.now(),
        };
        let meta = object.meta();
        // The write lock is held across the existence check and the insert, so a write-once overwrite
        // is refused atomically, as `S3Store` does with `If-None-Match`.
        let mut objects = self.objects.write();
        guard_overwrite(key, objects.contains_key(&key.to_path()))?;
        objects.insert(key.to_path(), object);
        Ok(meta)
    }

    /// Where the injected clock enters. There is no ambient `Utc::now` anywhere in this crate.
    fn expires_at(&self, ttl: Ttl) -> Result<DateTime<Utc>, StorageError> {
        let delta = TimeDelta::from_std(ttl.as_duration())
            .map_err(|error| StorageError::Presign(error.to_string()))?;
        self.clock
            .now()
            .checked_add_signed(delta)
            .ok_or_else(|| StorageError::Presign("expiry overflows the calendar".to_owned()))
    }
}

/// Hand-written: a derived `Debug` would print every stored body (customer media).
impl fmt::Debug for MemoryStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MemoryStore")
            .field("objects", &self.objects.read().len())
            .field("cdn_base", &self.cdn_base.as_ref().map(Url::as_str))
            .finish_non_exhaustive()
    }
}

#[async_trait]
impl ObjectStore for MemoryStore {
    async fn put(
        &self,
        key: &StorageKey,
        body: Bytes,
        options: &PutOptions,
    ) -> Result<ObjectMeta, StorageError> {
        guard_inline_size(body.len() as u64, self.max_inline_object_bytes)?;
        self.store_object(key, body, options)
    }

    async fn get(&self, key: &StorageKey) -> Result<Bytes, StorageError> {
        self.objects
            .read()
            .get(&key.to_path())
            .map(|object| object.body.clone())
            .ok_or_else(|| StorageError::NotFound { key: key.to_path() })
    }

    async fn delete(&self, key: &StorageKey) -> Result<(), StorageError> {
        guard_delete(key)?;
        // Absent is success, matching S3, so a retry after a timeout does not fail.
        self.objects.write().remove(&key.to_path());
        Ok(())
    }

    async fn head(&self, key: &StorageKey) -> Result<ObjectMeta, StorageError> {
        self.objects
            .read()
            .get(&key.to_path())
            .map(StoredObject::meta)
            .ok_or_else(|| StorageError::NotFound { key: key.to_path() })
    }

    async fn list_prefix(
        &self,
        prefix: &KeyPrefix,
        limit: usize,
    ) -> Result<Vec<ObjectMeta>, StorageError> {
        let start = prefix.as_str().to_owned();
        let guard = self.objects.read();
        Ok(guard
            .range(start..)
            .take_while(|(path, _)| prefix.contains(path))
            .take(limit.min(MAX_LIST_KEYS))
            .map(|(_, object)| object.meta())
            .collect())
    }

    async fn presigned_get(
        &self,
        key: &StorageKey,
        ttl: Ttl,
    ) -> Result<PresignedUrl, StorageError> {
        self.presign(key, ttl, PresignedMethod::Get, None)
    }

    async fn presigned_put(
        &self,
        key: &StorageKey,
        ttl: Ttl,
        options: &PutOptions,
    ) -> Result<PresignedUrl, StorageError> {
        // Refused at the mint, because the write happens in the bucket where no guard runs. Residual:
        // nothing stops a second mint for the same key before the upload.
        guard_overwrite(key, self.objects.read().contains_key(&key.to_path()))?;
        self.presign(key, ttl, PresignedMethod::Put, Some(options))
    }

    async fn copy(&self, from: &StorageKey, to: &StorageKey) -> Result<ObjectMeta, StorageError> {
        guard_copy(from, to)?;
        let mut guard = self.objects.write();
        let source = guard
            .get(&from.to_path())
            .cloned()
            .ok_or_else(|| StorageError::NotFound {
                key: from.to_path(),
            })?;
        let copied = StoredObject {
            key: to.clone(),
            // The destination's extension decides how it is served; the source's content type would let
            // `x.png` copied to `y.pdf` be served as an image.
            content_type: to.filename().content_type().to_owned(),
            cache_control: to.retention().default_cache_control().as_str().to_owned(),
            last_modified: self.clock.now(),
            ..source
        };
        let meta = copied.meta();
        guard.insert(to.to_path(), copied);
        Ok(meta)
    }

    fn public_url(&self, key: &StorageKey) -> Option<Url> {
        public_url_from(self.cdn_base.as_ref(), key)
    }
}

/// A content-addressed stand-in for the backend's entity tag.
///
/// **Not** an S3 etag (truncated SHA-256). Lets a test assert a copy preserved the bytes; never
/// compare it to a real bucket's value.
fn etag_for(body: &[u8]) -> String {
    let digest = Sha256::digest(body);
    let mut out = String::with_capacity(34);
    out.push('"');
    for byte in digest.iter().take(16) {
        // Built by hand: `write!` cannot fail, but this crate has no `unwrap` outside tests.
        const HEX: &[u8; 16] = b"0123456789abcdef";
        out.push(HEX[usize::from(byte >> 4)] as char);
        out.push(HEX[usize::from(byte & 0x0f)] as char);
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::retention::{CacheControl, ObjectKind, RetentionClass};
    use looptake_core::{FixedClock, SeededEntropy, TeamId, WorkspaceId};

    fn clock() -> Arc<FixedClock> {
        Arc::new(FixedClock::parse("2026-08-12T09:00:00Z").expect("clock"))
    }

    fn store(clock: &Arc<FixedClock>) -> MemoryStore {
        MemoryStore::new(clock.clone())
    }

    struct Tenant {
        team: TeamId,
        workspace: WorkspaceId,
        entropy: SeededEntropy,
    }

    impl Tenant {
        fn new(seed: u64) -> Self {
            let entropy = SeededEntropy::for_tests(seed);
            Self {
                team: TeamId::generate(&entropy),
                workspace: WorkspaceId::generate(&entropy),
                entropy,
            }
        }

        fn key(&self, kind: ObjectKind, filename: &str) -> StorageKey {
            StorageKey::new(
                self.team,
                self.workspace,
                kind,
                looptake_core::uuid_v4(&self.entropy),
                filename,
            )
            .expect("valid key")
        }

        fn key_with_id(&self, kind: ObjectKind, id: uuid::Uuid, filename: &str) -> StorageKey {
            StorageKey::new(self.team, self.workspace, kind, id, filename).expect("valid key")
        }
    }

    #[tokio::test]
    async fn an_object_survives_a_round_trip_with_its_headers() {
        let clock = clock();
        let store = store(&clock);
        let tenant = Tenant::new(1);
        let key = tenant.key(ObjectKind::Render, "final.mp4");

        let meta = store
            .put(
                &key,
                Bytes::from_static(b"video bytes"),
                &PutOptions::for_key(&key),
            )
            .await
            .expect("put");
        assert_eq!(meta.size, 11);
        assert_eq!(meta.content_type.as_deref(), Some("video/mp4"));
        assert_eq!(
            meta.cache_control.as_deref(),
            Some(CacheControl::Long.as_str())
        );
        assert_eq!(meta.last_modified, Some(clock.now()));

        assert_eq!(
            store.get(&key).await.expect("get"),
            Bytes::from_static(b"video bytes")
        );
        assert_eq!(store.head(&key).await.expect("head"), meta);
    }

    #[tokio::test]
    async fn reading_something_that_is_not_there_is_not_found() {
        let clock = clock();
        let store = store(&clock);
        let tenant = Tenant::new(2);
        let key = tenant.key(ObjectKind::Render, "final.mp4");
        assert!(matches!(
            store.get(&key).await,
            Err(StorageError::NotFound { .. })
        ));
        assert!(matches!(
            store.head(&key).await,
            Err(StorageError::NotFound { .. })
        ));
    }

    #[tokio::test]
    async fn deleting_twice_succeeds_twice() {
        // A delete states a desired end state; a retry after a timeout must not fail.
        let clock = clock();
        let store = store(&clock);
        let tenant = Tenant::new(3);
        let key = tenant.key(ObjectKind::Frame, "frame-000001.png");
        store
            .put(&key, Bytes::from_static(b"x"), &PutOptions::for_key(&key))
            .await
            .expect("put");

        assert!(store.delete(&key).await.is_ok());
        assert!(store.delete(&key).await.is_ok());
        assert!(!store.contains(&key));
    }

    #[tokio::test]
    async fn the_fake_refuses_to_delete_an_invoice_exactly_as_the_bucket_would() {
        // A permissive fake would make an account-closure cascade look correct while deleting invoices.
        let clock = clock();
        let store = store(&clock);
        let tenant = Tenant::new(4);
        let invoice = StorageKey::team_scoped(
            tenant.team,
            ObjectKind::Invoice,
            looptake_core::uuid_v4(&tenant.entropy),
            "2026-08.pdf",
        )
        .expect("valid key");
        store
            .put(
                &invoice,
                Bytes::from_static(b"%PDF-"),
                &PutOptions::for_key(&invoice),
            )
            .await
            .expect("put");

        assert!(matches!(
            store.delete(&invoice).await,
            Err(StorageError::RetentionRefusesDelete { .. })
        ));
        assert!(store.contains(&invoice), "the invoice must still be there");
    }

    #[tokio::test]
    async fn listing_is_ordered_scoped_and_bounded() {
        let clock = clock();
        let store = store(&clock);
        let tenant = Tenant::new(5);
        let id = looptake_core::uuid_v4(&tenant.entropy);

        for index in [3_u32, 1, 2] {
            let key = tenant.key_with_id(ObjectKind::Frame, id, &format!("frame-{index:06}.png"));
            store
                .put(&key, Bytes::from_static(b"f"), &PutOptions::for_key(&key))
                .await
                .expect("put");
        }
        // A sibling in a different retention class, to prove the prefix does not reach it.
        let render = tenant.key_with_id(ObjectKind::Render, id, "final.mp4");
        store
            .put(
                &render,
                Bytes::from_static(b"v"),
                &PutOptions::for_key(&render),
            )
            .await
            .expect("put");

        let prefix = KeyPrefix::kind(tenant.team, tenant.workspace, ObjectKind::Frame)
            .expect("workspace-scoped");
        let listed = store.list_prefix(&prefix, 100).await.expect("list");
        let names: Vec<&str> = listed
            .iter()
            .map(|meta| meta.key.filename().as_str())
            .collect();
        // Lexicographic, which is what ListObjectsV2 returns.
        assert_eq!(
            names,
            ["frame-000001.png", "frame-000002.png", "frame-000003.png"]
        );

        assert_eq!(store.list_prefix(&prefix, 2).await.expect("list").len(), 2);
    }

    #[tokio::test]
    async fn a_listing_cannot_reach_another_teams_objects() {
        let clock = clock();
        let store = store(&clock);
        let mine = Tenant::new(6);
        let theirs = Tenant::new(7);

        let theirs_key = theirs.key(ObjectKind::Render, "final.mp4");
        store
            .put(
                &theirs_key,
                Bytes::from_static(b"secret"),
                &PutOptions::for_key(&theirs_key),
            )
            .await
            .expect("put");

        let listed = store
            .list_prefix(&KeyPrefix::team(RetentionClass::Media, mine.team), 100)
            .await
            .expect("list");
        assert!(
            listed.is_empty(),
            "a team prefix must not reach another team: {listed:?}"
        );
    }

    #[tokio::test]
    async fn copy_moves_the_bytes_and_re_derives_the_headers() {
        let clock = clock();
        let store = store(&clock);
        let tenant = Tenant::new(8);
        let id = looptake_core::uuid_v4(&tenant.entropy);
        let preview = tenant.key_with_id(ObjectKind::Preview, id, "preview.mp4");
        let published = tenant.key_with_id(ObjectKind::Render, id, "final.mp4");

        let source = store
            .put(
                &preview,
                Bytes::from_static(b"rendered"),
                &PutOptions::for_key(&preview),
            )
            .await
            .expect("put");
        let copied = store.copy(&preview, &published).await.expect("copy");

        assert_eq!(
            store.get(&published).await.expect("get"),
            Bytes::from_static(b"rendered")
        );
        // Content-addressed etag, so this is a real statement about the bytes.
        assert_eq!(copied.etag, source.etag);
        // The destination's retention class decides its cache-control, not the source's.
        assert_eq!(
            source.cache_control.as_deref(),
            Some(CacheControl::NoStore.as_str())
        );
        assert_eq!(
            copied.cache_control.as_deref(),
            Some(CacheControl::Long.as_str())
        );
    }

    #[tokio::test]
    async fn the_fake_refuses_a_cross_tenant_copy() {
        let clock = clock();
        let store = store(&clock);
        let mine = Tenant::new(9);
        let theirs = Tenant::new(10);
        let source = mine.key(ObjectKind::Render, "final.mp4");
        let destination = theirs.key(ObjectKind::Render, "final.mp4");
        store
            .put(
                &source,
                Bytes::from_static(b"x"),
                &PutOptions::for_key(&source),
            )
            .await
            .expect("put");

        assert!(matches!(
            store.copy(&source, &destination).await,
            Err(StorageError::IllegalCopy { .. })
        ));
        assert!(!store.contains(&destination));
    }

    #[tokio::test]
    async fn copying_something_absent_is_not_found_rather_than_an_empty_object() {
        let clock = clock();
        let store = store(&clock);
        let tenant = Tenant::new(11);
        let id = looptake_core::uuid_v4(&tenant.entropy);
        let from = tenant.key_with_id(ObjectKind::Preview, id, "preview.mp4");
        let to = tenant.key_with_id(ObjectKind::Render, id, "final.mp4");
        assert!(matches!(
            store.copy(&from, &to).await,
            Err(StorageError::NotFound { .. })
        ));
        assert!(
            !store.contains(&to),
            "a failed copy must not leave a zero-byte object behind"
        );
    }

    #[tokio::test]
    async fn a_presigned_url_stops_working_when_the_injected_clock_passes_its_expiry() {
        // A TTL shorter than a provider's queue delay is only caught if the fake expires URLs.
        let clock = clock();
        let store = store(&clock);
        let tenant = Tenant::new(12);
        let key = tenant.key(ObjectKind::Asset, "upload.mp4");
        store
            .put(
                &key,
                Bytes::from_static(b"asset"),
                &PutOptions::for_key(&key),
            )
            .await
            .expect("put");

        let signed = store
            .presigned_get(&key, Ttl::new(std::time::Duration::from_mins(10)))
            .await
            .expect("presign");
        assert_eq!(signed.method(), PresignedMethod::Get);
        assert_eq!(signed.expires_at(), clock.now() + TimeDelta::seconds(600));
        assert_eq!(
            store.resolve_presigned(signed.url()).expect("fetch"),
            Bytes::from("asset")
        );

        clock.advance(TimeDelta::seconds(601));
        assert!(signed.is_expired(clock.as_ref()));
        let err = store
            .resolve_presigned(signed.url())
            .expect_err("must refuse");
        assert!(err.to_string().contains("expired"), "{err}");
    }

    #[tokio::test]
    async fn a_write_url_does_not_authorise_a_read() {
        let clock = clock();
        let store = store(&clock);
        let tenant = Tenant::new(13);
        let key = tenant.key(ObjectKind::Asset, "upload.mp4");
        store
            .put(
                &key,
                Bytes::from_static(b"asset"),
                &PutOptions::for_key(&key),
            )
            .await
            .expect("put");

        let write = store
            .presigned_put(&key, Ttl::for_put(), &PutOptions::for_key(&key))
            .await
            .expect("presign");
        assert_eq!(write.method(), PresignedMethod::Put);
        assert!(store.resolve_presigned(write.url()).is_err());
    }

    #[tokio::test]
    async fn an_upload_through_a_write_url_is_indistinguishable_from_a_direct_put() {
        // The flow the API runs: mint a URL, the browser uploads, the next request heads the object.
        let clock = clock();
        let store = store(&clock);
        let tenant = Tenant::new(18);
        let key = tenant.key(ObjectKind::Asset, "upload.mp4");

        let write = store
            .presigned_put(&key, Ttl::for_put(), &PutOptions::for_key(&key))
            .await
            .expect("presign");
        let uploaded = store
            .upload_to_presigned(write.url(), Bytes::from_static(b"source footage"))
            .expect("upload");

        assert_eq!(
            store.get(&key).await.expect("get"),
            Bytes::from_static(b"source footage")
        );
        // The headers are the ones the signer chose, not ones the uploader supplied.
        assert_eq!(uploaded.content_type.as_deref(), Some("video/mp4"));
        assert_eq!(store.head(&key).await.expect("head"), uploaded);
    }

    #[tokio::test]
    async fn an_upload_of_a_length_other_than_the_one_signed_is_refused() {
        // `Content-Length` is signed when declared, so the bucket refuses a different size; otherwise
        // the plan's storage limit would be advisory.
        let clock = clock();
        let store = store(&clock);
        let tenant = Tenant::new(19);
        let key = tenant.key(ObjectKind::Asset, "upload.mp4");

        let write = store
            .presigned_put(
                &key,
                Ttl::for_put(),
                &PutOptions::for_key(&key).with_declared_size(5),
            )
            .await
            .expect("presign");

        let err = store
            .upload_to_presigned(write.url(), Bytes::from_static(b"far more than five"))
            .expect_err("must refuse");
        assert!(err.to_string().contains('5'), "{err}");
        assert!(
            !store.contains(&key),
            "a refused upload must not leave an object behind"
        );

        // The declared length exactly is accepted.
        store
            .upload_to_presigned(write.url(), Bytes::from_static(b"12345"))
            .expect("upload");
        assert!(store.contains(&key));
    }

    #[tokio::test]
    async fn an_upload_url_stops_writing_once_it_expires_and_never_authorises_a_read() {
        let clock = clock();
        let store = store(&clock);
        let tenant = Tenant::new(20);
        let key = tenant.key(ObjectKind::Asset, "upload.mp4");

        let read = store
            .presigned_get(&key, Ttl::for_get())
            .await
            .expect("presign");
        // A read URL is not a write URL: a leaked playback URL must not overwrite the media.
        assert!(
            store
                .upload_to_presigned(read.url(), Bytes::from_static(b"overwritten"))
                .is_err()
        );

        let write = store
            .presigned_put(
                &key,
                Ttl::new(std::time::Duration::from_mins(10)),
                &PutOptions::for_key(&key),
            )
            .await
            .expect("presign");
        clock.advance(TimeDelta::seconds(601));
        let err = store
            .upload_to_presigned(write.url(), Bytes::from_static(b"late"))
            .expect_err("must refuse");
        assert!(err.to_string().contains("expired"), "{err}");
        assert!(store.is_empty());
    }

    #[tokio::test]
    async fn copy_reports_the_destination_exactly_as_head_would() {
        // `CopyObject` reports no size, so `S3Store` pays a second round trip; the fake must report the
        // true size too.
        let clock = clock();
        let store = store(&clock);
        let tenant = Tenant::new(21);
        let id = looptake_core::uuid_v4(&tenant.entropy);
        let preview = tenant.key_with_id(ObjectKind::Preview, id, "preview.mp4");
        let published = tenant.key_with_id(ObjectKind::Render, id, "final.mp4");

        store
            .put(
                &preview,
                Bytes::from_static(b"encoded"),
                &PutOptions::for_key(&preview),
            )
            .await
            .expect("put");
        let copied = store.copy(&preview, &published).await.expect("copy");
        assert_eq!(copied, store.head(&published).await.expect("head"));
        assert_eq!(
            copied.size, 7,
            "a copy that reports zero bytes is the bug this pins"
        );
    }

    #[tokio::test]
    async fn a_url_this_store_did_not_mint_is_refused() {
        let clock = clock();
        let store = store(&clock);
        let foreign = Url::parse("https://cdn.looptake.com/media/x").expect("url");
        assert!(store.resolve_presigned(&foreign).is_err());
    }

    #[tokio::test]
    async fn an_oversized_body_is_refused_before_it_is_stored() {
        let clock = clock();
        let store = store(&clock).with_max_inline_object_bytes(8);
        let tenant = Tenant::new(14);
        let key = tenant.key(ObjectKind::Asset, "upload.mp4");
        let err = store
            .put(
                &key,
                Bytes::from_static(b"more than eight"),
                &PutOptions::for_key(&key),
            )
            .await
            .expect_err("must refuse");
        assert!(matches!(err, StorageError::TooLarge { .. }), "{err:?}");
        assert!(store.is_empty());
    }

    #[tokio::test]
    async fn public_urls_follow_the_same_retention_rule_as_the_real_store() {
        let clock = clock();
        let base = Url::parse("https://cdn.looptake.com/").expect("url");
        let store = store(&clock).with_cdn_base(base);
        let tenant = Tenant::new(15);

        let render = tenant.key(ObjectKind::Render, "final.mp4");
        let url = store
            .public_url(&render)
            .expect("media is publicly addressable");
        assert_eq!(
            url.as_str(),
            format!("https://cdn.looptake.com/{}", render.to_path())
        );

        let frame = tenant.key(ObjectKind::Frame, "frame-000001.png");
        assert_eq!(
            store.public_url(&frame),
            None,
            "scratch may not be handed a CDN URL"
        );
    }

    #[tokio::test]
    async fn the_store_works_through_an_arc_dyn_object_store() {
        // Without the blanket impl this line does not compile.
        let clock = clock();
        let store: Arc<dyn ObjectStore> = Arc::new(store(&clock));
        let tenant = Tenant::new(16);
        let key = tenant.key(ObjectKind::Deck, "deck.json");
        store
            .put(&key, Bytes::from_static(b"{}"), &PutOptions::for_key(&key))
            .await
            .expect("put");
        assert_eq!(
            store.get(&key).await.expect("get"),
            Bytes::from_static(b"{}")
        );
    }

    #[tokio::test]
    async fn debug_output_never_contains_a_stored_body() {
        // A derived `Debug` would ship customer bodies to the log aggregator.
        let clock = clock();
        let store = store(&clock);
        let tenant = Tenant::new(17);
        let key = tenant.key(ObjectKind::Asset, "upload.mp4");
        store
            .put(
                &key,
                Bytes::from_static(b"CUSTOMER-MEDIA-BYTES"),
                &PutOptions::for_key(&key),
            )
            .await
            .expect("put");

        let rendered = format!("{store:?}");
        assert!(
            !rendered.contains("CUSTOMER-MEDIA-BYTES"),
            "body leaked: {rendered}"
        );
        assert!(rendered.contains("objects: 1"), "{rendered}");
    }

    #[test]
    fn the_etag_is_content_addressed() {
        assert_eq!(etag_for(b"same"), etag_for(b"same"));
        assert_ne!(etag_for(b"same"), etag_for(b"different"));
        let tag = etag_for(b"x");
        assert!(tag.starts_with('"') && tag.ends_with('"'), "{tag}");
        assert_eq!(tag.len(), 34, "16 bytes of hex plus two quotes");
    }
}
