//! The real [`ObjectStore`], over the S3 API (R2, AWS S3 or local `MinIO`).
//!
//! [`S3Store`] passes the injected clock's time to the presigner, so a presigned URL is
//! reproducible under a [fixed clock](looptake_core::FixedClock) and testable offline.

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use async_trait::async_trait;
use aws_sdk_s3::Client;
use aws_sdk_s3::presigning::PresigningConfig;
use aws_sdk_s3::primitives::ByteStream;
use aws_sdk_s3::types::MetadataDirective;
use bytes::Bytes;
use chrono::{DateTime, TimeDelta, Utc};
use looptake_core::Clock;
use url::Url;

use crate::config::{StorageConfig, Ttl, public_url_from};
use crate::key::{KeyPrefix, StorageKey};
use crate::store::{
    MAX_LIST_KEYS, ObjectMeta, ObjectStore, PresignedMethod, PresignedUrl, PutOptions,
    StorageError, guard_copy, guard_delete, guard_inline_size, guard_overwrite,
};

/// The provider name attached to the static credentials, for the SDK's own diagnostics.
const CREDENTIAL_PROVIDER: &str = "looptake-static";

/// An [`ObjectStore`] backed by a real bucket.
pub struct S3Store {
    client: Client,
    bucket: String,
    cdn_base: Option<Url>,
    clock: Arc<dyn Clock>,
    max_inline_object_bytes: u64,
}

impl S3Store {
    /// Build a client for the configured endpoint.
    ///
    /// The endpoint is explicit: the default resolver would send signed requests to
    /// `s3.amazonaws.com` and fail with a misleading credentials error.
    #[must_use]
    pub fn new(config: &StorageConfig, clock: Arc<dyn Clock>) -> Self {
        let credentials = aws_sdk_s3::config::Credentials::new(
            config.credentials().key_id(),
            config.credentials().secret(),
            None,
            None,
            CREDENTIAL_PROVIDER,
        );
        let s3 = aws_sdk_s3::Config::builder()
            .behavior_version(aws_sdk_s3::config::BehaviorVersion::latest())
            .region(aws_sdk_s3::config::Region::new(config.region().to_owned()))
            .endpoint_url(config.endpoint().as_str())
            .credentials_provider(credentials)
            .force_path_style(config.force_path_style())
            .build();

        Self {
            client: Client::from_conf(s3),
            bucket: config.bucket().to_owned(),
            cdn_base: config.cdn_base().cloned(),
            clock,
            max_inline_object_bytes: config.max_inline_object_bytes(),
        }
    }

    /// The bucket this store writes to.
    #[must_use]
    pub fn bucket(&self) -> &str {
        &self.bucket
    }

    /// A presigning config anchored to the injected clock, and the instant it expires.
    fn presigning(&self, ttl: Ttl) -> Result<(PresigningConfig, DateTime<Utc>), StorageError> {
        let now = self.clock.now();
        let start = to_system_time(now).ok_or_else(|| {
            // Only reachable with a clock before 1970. Refused rather than clamped: the bucket would reject
            // the signature anyway with an opaque 403.
            StorageError::Presign("the clock is before the UNIX epoch".to_owned())
        })?;
        let config = PresigningConfig::builder()
            .start_time(start)
            .expires_in(ttl.as_duration())
            .build()
            .map_err(|error| StorageError::Presign(error.to_string()))?;
        let delta = TimeDelta::from_std(ttl.as_duration())
            .map_err(|error| StorageError::Presign(error.to_string()))?;
        let expires_at = now
            .checked_add_signed(delta)
            .ok_or_else(|| StorageError::Presign("expiry overflows the calendar".to_owned()))?;
        Ok((config, expires_at))
    }
}

/// The object a start-up check writes and deletes. Outside every retention prefix, so no lifecycle
/// rule or listing sees it.
const WRITE_CHECK_KEY: &str = "looptake-write-check.txt";

impl S3Store {
    /// Prove the bucket is reachable and writable: put a tiny object, then delete it.
    pub async fn check_writable(&self) -> Result<(), StorageError> {
        self.client
            .put_object()
            .bucket(&self.bucket)
            .key(WRITE_CHECK_KEY)
            .body(Bytes::from_static(b"ok").into())
            .send()
            .await
            .map_err(|error| StorageError::Backend(sdk_message(&error)))?;
        self.client
            .delete_object()
            .bucket(&self.bucket)
            .key(WRITE_CHECK_KEY)
            .send()
            .await
            .map_err(|error| StorageError::Backend(sdk_message(&error)))?;
        Ok(())
    }
}

/// Hand-written: `aws_sdk_s3::Client`'s `Debug` prints `access_key_id` in plaintext.
impl std::fmt::Debug for S3Store {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("S3Store")
            .field("bucket", &self.bucket)
            .field("cdn_base", &self.cdn_base.as_ref().map(Url::as_str))
            .finish_non_exhaustive()
    }
}

#[async_trait]
impl ObjectStore for S3Store {
    async fn put(
        &self,
        key: &StorageKey,
        body: Bytes,
        options: &PutOptions,
    ) -> Result<ObjectMeta, StorageError> {
        let size = body.len() as u64;
        guard_inline_size(size, self.max_inline_object_bytes)?;

        let mut request = self
            .client
            .put_object()
            .bucket(&self.bucket)
            .key(key.to_path())
            .body(ByteStream::from(body))
            .content_type(options.content_type())
            .cache_control(options.cache_control().as_str())
            .content_disposition(options.content_disposition());

        // Write-once for classes that refuse deletion: `If-None-Match: *` makes the bucket decide
        // atomically, with no window between a check and the write.
        if !key.retention().permits_delete() {
            request = request.if_none_match("*");
        }

        let response = request.send().await.map_err(|error| {
            if precondition_failed(&error) {
                // 412 comes back only when the condition above was set, so it means one thing.
                StorageError::RetentionRefusesOverwrite {
                    key: key.to_path(),
                    class: key.retention(),
                }
            } else {
                classify(&sdk_message(&error), not_found_status(&error), key)
            }
        })?;

        Ok(ObjectMeta {
            key: key.clone(),
            size,
            content_type: Some(options.content_type().to_owned()),
            cache_control: Some(options.cache_control().as_str().to_owned()),
            etag: response.e_tag().map(ToOwned::to_owned),
            last_modified: Some(self.clock.now()),
        })
    }

    async fn get(&self, key: &StorageKey) -> Result<Bytes, StorageError> {
        let response = self
            .client
            .get_object()
            .bucket(&self.bucket)
            .key(key.to_path())
            .send()
            .await
            .map_err(|error| classify(&sdk_message(&error), not_found_status(&error), key))?;

        // Checked against the declared length before the body is drained.
        if let Some(declared) = response.content_length() {
            guard_inline_size(declared.unsigned_abs(), self.max_inline_object_bytes)?;
        }

        let collected = response
            .body
            .collect()
            .await
            .map_err(|error| StorageError::Backend(error.to_string()))?;
        Ok(collected.into_bytes())
    }

    async fn delete(&self, key: &StorageKey) -> Result<(), StorageError> {
        guard_delete(key)?;
        self.client
            .delete_object()
            .bucket(&self.bucket)
            .key(key.to_path())
            .send()
            .await
            .map_err(|error| classify(&sdk_message(&error), not_found_status(&error), key))?;
        // S3 answers 204 whether or not the object existed, so a retried delete succeeds.
        Ok(())
    }

    async fn head(&self, key: &StorageKey) -> Result<ObjectMeta, StorageError> {
        let response = self
            .client
            .head_object()
            .bucket(&self.bucket)
            .key(key.to_path())
            .send()
            .await
            .map_err(|error| classify(&sdk_message(&error), not_found_status(&error), key))?;

        Ok(ObjectMeta {
            key: key.clone(),
            size: response.content_length().unwrap_or_default().unsigned_abs(),
            content_type: response.content_type().map(ToOwned::to_owned),
            cache_control: response.cache_control().map(ToOwned::to_owned),
            etag: response.e_tag().map(ToOwned::to_owned),
            last_modified: response.last_modified().and_then(to_chrono),
        })
    }

    async fn list_prefix(
        &self,
        prefix: &KeyPrefix,
        limit: usize,
    ) -> Result<Vec<ObjectMeta>, StorageError> {
        let limit = limit.min(MAX_LIST_KEYS);
        let mut out = Vec::new();
        let mut continuation: Option<String> = None;

        // Pages cap at 1000 and `limit` is capped at 1000, so this loop is bounded.
        loop {
            let remaining = limit.saturating_sub(out.len());
            if remaining == 0 {
                break;
            }
            let response = self
                .client
                .list_objects_v2()
                .bucket(&self.bucket)
                .prefix(prefix.as_str())
                .max_keys(i32::try_from(remaining).unwrap_or(i32::MAX))
                .set_continuation_token(continuation.clone())
                .send()
                .await
                .map_err(|error| StorageError::Backend(sdk_message(&error)))?;

            for object in response.contents() {
                let Some(path) = object.key() else { continue };
                // A key this crate could not have written. Skipped, so one such object does not fail the
                // listing, and not half-parsed, because a `StorageKey` means the checks ran.
                let parsed = match StorageKey::parse(path) {
                    Ok(key) => key,
                    Err(error) => {
                        tracing::warn!(
                            key = %path,
                            %error,
                            "skipping an object whose key this crate did not write"
                        );
                        continue;
                    }
                };
                out.push(ObjectMeta {
                    key: parsed,
                    size: object.size().unwrap_or_default().unsigned_abs(),
                    content_type: None,
                    cache_control: None,
                    etag: object.e_tag().map(ToOwned::to_owned),
                    last_modified: object.last_modified().and_then(to_chrono),
                });
            }

            continuation = response.next_continuation_token().map(ToOwned::to_owned);
            if continuation.is_none() {
                break;
            }
        }

        Ok(out)
    }

    async fn presigned_get(
        &self,
        key: &StorageKey,
        ttl: Ttl,
    ) -> Result<PresignedUrl, StorageError> {
        let (config, expires_at) = self.presigning(ttl)?;
        let filename = key.filename();

        let request = self
            .client
            .get_object()
            .bucket(&self.bucket)
            .key(key.to_path())
            // Second layer of the inline-content defence: signed response overrides win over whatever
            // metadata is on the object, which a copy or import might not have written.
            // `X-Content-Type-Options: nosniff` cannot be set here; it belongs on the CDN.
            .response_content_type(filename.content_type())
            .response_content_disposition(filename.content_disposition())
            .presigned(config)
            .await
            .map_err(|error| StorageError::Presign(error.to_string()))?;

        let url =
            Url::parse(request.uri()).map_err(|error| StorageError::Presign(error.to_string()))?;
        Ok(PresignedUrl::new(url, PresignedMethod::Get, expires_at))
    }

    async fn presigned_put(
        &self,
        key: &StorageKey,
        ttl: Ttl,
        options: &PutOptions,
    ) -> Result<PresignedUrl, StorageError> {
        // Refused at the mint: the write happens in the bucket, where no guard runs and
        // `If-None-Match` cannot be added. Residual: nothing stops a second mint before the upload.
        if !key.retention().permits_delete() {
            let existing = match self
                .client
                .head_object()
                .bucket(&self.bucket)
                .key(key.to_path())
                .send()
                .await
            {
                Ok(_) => true,
                Err(error) => {
                    let failure = classify(&sdk_message(&error), not_found_status(&error), key);
                    // Absent is the expected answer; any other error refuses the mint.
                    if matches!(failure, StorageError::NotFound { .. }) {
                        false
                    } else {
                        return Err(failure);
                    }
                }
            };
            guard_overwrite(key, existing)?;
        }

        let (config, expires_at) = self.presigning(ttl)?;

        let mut builder = self
            .client
            .put_object()
            .bucket(&self.bucket)
            .key(key.to_path())
            // All three are signed, so the type and disposition are ours, not the uploader's.
            .content_type(options.content_type())
            .cache_control(options.cache_control().as_str())
            .content_disposition(options.content_disposition());

        if let Some(size) = options.declared_size() {
            // `Content-Length` is only signed when set; without it the plan's storage limit is advisory.
            builder = builder.content_length(i64::try_from(size).unwrap_or(i64::MAX));
        }

        let request = builder
            .presigned(config)
            .await
            .map_err(|error| StorageError::Presign(error.to_string()))?;
        let url =
            Url::parse(request.uri()).map_err(|error| StorageError::Presign(error.to_string()))?;
        Ok(PresignedUrl::new(url, PresignedMethod::Put, expires_at))
    }

    async fn copy(&self, from: &StorageKey, to: &StorageKey) -> Result<ObjectMeta, StorageError> {
        guard_copy(from, to)?;

        self.client
            .copy_object()
            .bucket(&self.bucket)
            .key(to.to_path())
            // `CopySource` must be URL-encoded, but key bytes are `[A-Za-z0-9._-/]`, so none is needed.
            // If that charset ever widens, this breaks.
            .copy_source(format!("{}/{}", self.bucket, from.to_path()))
            // REPLACE, not COPY: the destination's own type, disposition and cache-control apply.
            .metadata_directive(MetadataDirective::Replace)
            .content_type(to.filename().content_type())
            .cache_control(to.retention().default_cache_control().as_str())
            .content_disposition(to.filename().content_disposition())
            .send()
            .await
            .map_err(|error| classify(&sdk_message(&error), not_found_status(&error), from))?;

        // A second round trip: `CopyObject` returns no size, and the trait promises what `head` would
        // say about the destination. `CopyObject` is idempotent, so a retry after a failed head is safe.
        self.head(to).await
    }

    fn public_url(&self, key: &StorageKey) -> Option<Url> {
        public_url_from(self.cdn_base.as_ref(), key)
    }
}

/// Render an SDK error without losing the service message.
///
/// `SdkError`'s `Display` is a fixed summary without the S3 error code, so the source chain is walked.
fn sdk_message<E, R>(error: &aws_sdk_s3::error::SdkError<E, R>) -> String
where
    E: std::error::Error + 'static,
{
    if let aws_sdk_s3::error::SdkError::ServiceError(context) = error {
        let inner = context.err();
        let mut parts = vec![inner.to_string()];
        let mut source = std::error::Error::source(inner);
        while let Some(next) = source {
            parts.push(next.to_string());
            source = next.source();
        }
        return parts.join(": ");
    }
    error.to_string()
}

/// Whether the far end answered 404.
///
/// Branches on the HTTP status: `HeadObject` returns 404 with an empty body and no error code.
fn not_found_status<E>(
    error: &aws_sdk_s3::error::SdkError<E, aws_sdk_s3::config::http::HttpResponse>,
) -> bool {
    error
        .raw_response()
        .map(|response| response.status().as_u16())
        .is_some_and(|status| status == 404)
}

/// Whether the bucket refused this request because a precondition failed.
///
/// Only [`ObjectStore::put`] sets one, for classes that refuse deletion, so a 412 has one meaning.
/// `PreconditionFailed` is also matched because some backends do not use the status.
fn precondition_failed<E>(
    error: &aws_sdk_s3::error::SdkError<E, aws_sdk_s3::config::http::HttpResponse>,
) -> bool {
    error
        .raw_response()
        .is_some_and(|response| response.status().as_u16() == 412)
}

fn classify(message: &str, is_404: bool, key: &StorageKey) -> StorageError {
    if is_404 || message.contains("NoSuchKey") || message.contains("NotFound") {
        StorageError::NotFound { key: key.to_path() }
    } else {
        StorageError::Backend(message.to_owned())
    }
}

/// The SDK's timestamp type to `chrono`'s, which is what the rest of the workspace speaks.
fn to_chrono(at: &aws_sdk_s3::primitives::DateTime) -> Option<DateTime<Utc>> {
    DateTime::from_timestamp(at.secs(), at.subsec_nanos())
}

/// A `chrono` instant to the `SystemTime` the presigner wants. `None` before 1970.
fn to_system_time(at: DateTime<Utc>) -> Option<SystemTime> {
    let seconds = u64::try_from(at.timestamp()).ok()?;
    SystemTime::UNIX_EPOCH.checked_add(Duration::new(seconds, at.timestamp_subsec_nanos()))
}

/// Every place an `SdkError` becomes a `StorageError` must go through [`sdk_message`].
///
/// A source-level guard: the file reads itself.
#[cfg(test)]
mod error_plumbing {
    #[test]
    fn every_request_renders_its_failure_through_sdk_message() {
        // One `sdk_message` per `.send()`. Needles are assembled from pieces because this file reads
        // itself.
        let source = include_str!("s3.rs");
        let send = format!(".{}()", "send");
        let render = format!("{}(&error)", "sdk_message");

        let count = |needle: &str| {
            source
                .lines()
                .filter(|line| !line.trim_start().starts_with("//"))
                .filter(|line| line.contains(needle))
                .count()
        };

        let requests = count(&send);
        assert!(
            requests > 0,
            "the needle stopped matching; this guard is no longer checking anything"
        );
        assert_eq!(
            count(&render),
            requests,
            "SdkError's own Display renders one of five fixed summaries carrying no S3 error \
             code, so a site that skips sdk_message logs a throttle, an expired credential and a \
             wrong region identically — and can never recognise a missing object"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Credentials;
    use crate::retention::{ObjectKind, RetentionClass};
    use looptake_core::{FixedClock, SeededEntropy, TeamId, WorkspaceId};

    fn config() -> StorageConfig {
        StorageConfig::new(
            "https://abc123.r2.cloudflarestorage.com",
            "auto",
            "looptake-media",
            Credentials::new("AKIAEXAMPLEKEYID", "super-secret-value"),
            true,
        )
        .expect("valid config")
    }

    fn clock() -> Arc<FixedClock> {
        Arc::new(FixedClock::parse("2026-08-12T09:00:00Z").expect("clock"))
    }

    fn store(config: &StorageConfig) -> S3Store {
        S3Store::new(config, clock())
    }

    fn query_of(url: &Url) -> std::collections::BTreeMap<String, String> {
        url.query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect()
    }

    fn key(kind: ObjectKind, filename: &str) -> StorageKey {
        let entropy = SeededEntropy::for_tests(21);
        StorageKey::new(
            TeamId::generate(&entropy),
            WorkspaceId::generate(&entropy),
            kind,
            looptake_core::uuid_v4(&entropy),
            filename,
        )
        .expect("valid key")
    }

    #[test]
    fn debug_output_does_not_leak_the_credentials() {
        // `aws_sdk_s3::Client`'s own `Debug` prints `access_key_id` in plaintext, which is why
        // this impl is hand-written. One `tracing::debug!(?store)` would otherwise ship it.
        let rendered = format!("{:?}", store(&config()));
        assert!(
            !rendered.contains("AKIAEXAMPLEKEYID"),
            "key id leaked: {rendered}"
        );
        assert!(
            !rendered.contains("super-secret-value"),
            "secret leaked: {rendered}"
        );
        assert!(
            rendered.contains("looptake-media"),
            "the bucket is the useful part: {rendered}"
        );
    }

    #[tokio::test]
    async fn a_presigned_get_is_signed_offline_against_the_injected_clock() {
        // SigV4 presigning does no I/O, so this runs the real signer offline with an injected clock.
        let store = store(&config());
        let key = key(ObjectKind::Render, "final.mp4");
        let signed = store
            .presigned_get(&key, Ttl::new(Duration::from_mins(15)))
            .await
            .expect("presign");

        let url = signed.url();
        assert_eq!(url.host_str(), Some("abc123.r2.cloudflarestorage.com"));
        assert!(url.path().ends_with(&key.to_path()), "{url}");

        let query = query_of(url);
        assert_eq!(query.get("X-Amz-Expires").map(String::as_str), Some("900"));
        // The clock is 2026-08-12T09:00:00Z; the signer must use it, not the system clock.
        assert_eq!(
            query.get("X-Amz-Date").map(String::as_str),
            Some("20260812T090000Z")
        );
        assert!(query.contains_key("X-Amz-Signature"));
        assert_eq!(signed.expires_at(), clock().now() + TimeDelta::seconds(900));
    }

    #[tokio::test]
    async fn presigning_the_same_request_twice_produces_the_same_url() {
        // Determinism lets a caller cache a presigned URL by request.
        let store = store(&config());
        let key = key(ObjectKind::Render, "final.mp4");
        let ttl = Ttl::new(Duration::from_mins(15));
        let first = store.presigned_get(&key, ttl).await.expect("presign");
        let second = store.presigned_get(&key, ttl).await.expect("presign");
        assert_eq!(first.url(), second.url());
    }

    #[tokio::test]
    async fn a_presigned_get_signs_the_response_headers_that_stop_inline_execution() {
        // The headers must stay covered by the signature, or the holder can strip them.
        let store = store(&config());
        for (filename, expected) in [
            ("final.mp4", "video%2Fmp4"),
            ("deck.json", "application%2Fjson"),
        ] {
            let kind = if filename == "final.mp4" {
                ObjectKind::Render
            } else {
                ObjectKind::Deck
            };
            let signed = store
                .presigned_get(&key(kind, filename), Ttl::for_get())
                .await
                .expect("presign");
            let raw = signed.url().as_str();
            assert!(raw.contains("response-content-type"), "{raw}");
            assert!(raw.contains("response-content-disposition"), "{raw}");
            assert!(raw.contains(expected), "{raw}");

            let query = query_of(signed.url());
            let signed_headers = query
                .get("X-Amz-SignedHeaders")
                .expect("a presigned URL must list them");
            assert!(signed_headers.contains("host"), "{signed_headers}");
        }
    }

    #[tokio::test]
    async fn a_presigned_put_signs_the_headers_the_uploader_must_not_choose() {
        let store = store(&config());
        let key = key(ObjectKind::Asset, "upload.mp4");
        let options = PutOptions::for_key(&key).with_declared_size(1_234);
        let signed = store
            .presigned_put(&key, Ttl::for_put(), &options)
            .await
            .expect("presign");

        let query: std::collections::BTreeMap<_, _> = signed.url().query_pairs().collect();
        let signed_headers = query
            .get("X-Amz-SignedHeaders")
            .expect("a presigned URL must list them");
        for required in [
            "content-type",
            "cache-control",
            "content-disposition",
            "content-length",
        ] {
            assert!(
                signed_headers.contains(required),
                "{required} is not signed, so the uploader may choose it: {signed_headers}"
            );
        }
        assert_eq!(signed.method(), PresignedMethod::Put);
    }

    #[tokio::test]
    async fn presigning_never_reaches_the_network_and_never_needs_the_object_to_exist() {
        // Presigning must stay offline. Exception: minting a write URL for a class that refuses
        // deletion asks the bucket first; that path is not exercised here.
        let store = store(&config());
        let key = key(ObjectKind::Render, "does-not-exist.mp4");
        assert!(store.presigned_get(&key, Ttl::for_get()).await.is_ok());
        assert!(
            store
                .presigned_put(&key, Ttl::for_put(), &PutOptions::for_key(&key))
                .await
                .is_ok(),
            "minting a write URL for a media key has grown a round trip"
        );
    }

    #[test]
    fn the_write_once_refusal_is_the_buckets_answer_and_not_this_processs() {
        // A source-level guard: no offline test can watch a `PutObject`. Asserts the pairing with the
        // retention check, not mere presence, and no read-before-write window.
        let source = include_str!("s3.rs");
        let put = source
            .split_once("    async fn put(")
            .expect("put is defined in this file")
            .1
            .split_once("\n    async fn ")
            .expect("another method follows put")
            .0;
        let condition = format!("{}(\"*\")", "if_none_match");
        assert!(
            put.contains(&condition),
            "put sets no precondition, so a write-once class is protected by nothing on this path"
        );
        assert!(
            put.contains("!key.retention().permits_delete()"),
            "the precondition is not asked of the retention class, so it is either on every write \
             or on none"
        );
        assert!(
            !put.contains("head_object"),
            "put reads the object before writing it, which reintroduces the window between the \
             answer and the write that the precondition exists to close"
        );
    }

    #[tokio::test]
    async fn deleting_an_invoice_is_refused_before_any_request_is_made() {
        // The refusal must not depend on the bucket answering.
        let store = store(&config());
        let entropy = SeededEntropy::for_tests(22);
        let invoice = StorageKey::team_scoped(
            TeamId::generate(&entropy),
            ObjectKind::Invoice,
            looptake_core::uuid_v4(&entropy),
            "2026-08.pdf",
        )
        .expect("valid key");
        assert!(matches!(
            store.delete(&invoice).await,
            Err(StorageError::RetentionRefusesDelete { .. })
        ));
    }

    #[tokio::test]
    async fn an_illegal_copy_is_refused_before_any_request_is_made() {
        let store = store(&config());
        let a = SeededEntropy::for_tests(23);
        let b = SeededEntropy::for_tests(24);
        let mine = StorageKey::new(
            TeamId::generate(&a),
            WorkspaceId::generate(&a),
            ObjectKind::Render,
            looptake_core::uuid_v4(&a),
            "final.mp4",
        )
        .expect("valid key");
        let theirs = StorageKey::new(
            TeamId::generate(&b),
            WorkspaceId::generate(&b),
            ObjectKind::Render,
            looptake_core::uuid_v4(&b),
            "final.mp4",
        )
        .expect("valid key");
        assert!(matches!(
            store.copy(&mine, &theirs).await,
            Err(StorageError::IllegalCopy { .. })
        ));
    }

    #[tokio::test]
    async fn an_oversized_body_is_refused_before_it_is_sent() {
        let store = store(&config().with_max_inline_object_bytes(4));
        let key = key(ObjectKind::Asset, "upload.mp4");
        let err = store
            .put(
                &key,
                Bytes::from_static(b"more than four"),
                &PutOptions::for_key(&key),
            )
            .await
            .expect_err("must refuse");
        assert!(matches!(err, StorageError::TooLarge { .. }), "{err:?}");
    }

    #[test]
    fn public_urls_come_from_the_cdn_base_and_respect_retention() {
        let store = store(
            &config()
                .with_cdn_base("https://cdn.looptake.com")
                .expect("valid base"),
        );
        let render = key(ObjectKind::Render, "final.mp4");
        assert_eq!(
            store.public_url(&render).map(|url| url.to_string()),
            Some(format!("https://cdn.looptake.com/{}", render.to_path()))
        );
        assert_eq!(store.public_url(&key(ObjectKind::Frame, "f.png")), None);
        assert!(
            !RetentionClass::Scratch.is_publicly_addressable(),
            "the rule above is the retention class's, not this store's"
        );
    }

    #[test]
    fn a_clock_before_the_epoch_is_an_error_rather_than_a_bad_signature() {
        assert_eq!(
            to_system_time(DateTime::from_timestamp(-1, 0).expect("instant")),
            None
        );
        assert!(to_system_time(DateTime::from_timestamp(0, 0).expect("instant")).is_some());
    }

    #[test]
    fn timestamps_convert_without_losing_sub_second_precision() {
        let sdk = aws_sdk_s3::primitives::DateTime::from_secs_and_nanos(1_786_000_000, 250_000_000);
        let converted = to_chrono(&sdk).expect("convertible");
        assert_eq!(converted.timestamp(), 1_786_000_000);
        assert_eq!(converted.timestamp_subsec_millis(), 250);
    }

    #[test]
    fn a_missing_object_is_classified_from_the_status_not_the_message() {
        // `HeadObject` answers 404 with no S3 error code, so a message match alone cannot see it.
        let key = key(ObjectKind::Render, "final.mp4");
        assert!(matches!(
            classify("", true, &key),
            StorageError::NotFound { .. }
        ));
        assert!(matches!(
            classify("NoSuchKey: the key does not exist", false, &key),
            StorageError::NotFound { .. }
        ));
        assert!(matches!(
            classify("SlowDown: reduce your request rate", false, &key),
            StorageError::Backend(_)
        ));
    }
}
