//! This instance's own public media, read from the bucket by [`looptake_providers::MediaFetcher`].
//!
//! Without a CDN, public media URLs are the site's own (`/media/...`), and a self-hosted site is
//! often on a private or loopback address, which the fetch guard refuses. Only those URLs are read
//! here, and only for keys whose retention class is public: they carry their own authority. Any
//! other URL goes over the network through the guard.

use std::sync::Arc;

use async_trait::async_trait;
use bytes::Bytes;
use looptake_providers::{OwnMedia, ProviderError, ProviderResult};
use looptake_storage::{ObjectStore, StorageKey};
use url::Url;

#[derive(Debug)]
pub struct StoredMedia {
    objects: Arc<dyn ObjectStore>,
    site: Url,
}

impl StoredMedia {
    #[must_use]
    pub const fn new(objects: Arc<dyn ObjectStore>, site: Url) -> Self {
        Self { objects, site }
    }

    /// The public key a `/media/...` URL of this site names, or `None`.
    fn key(&self, url: &str) -> Option<StorageKey> {
        let url = Url::parse(url).ok()?;
        if url.origin() != self.site.origin() || !url.path().starts_with("/media/") {
            return None;
        }
        StorageKey::parse(&url.path()[1..])
            .ok()
            .filter(|key| key.retention().is_publicly_addressable())
    }
}

#[async_trait]
impl OwnMedia for StoredMedia {
    async fn read(&self, url: &str) -> Option<ProviderResult<Bytes>> {
        let key = self.key(url)?;
        Some(
            self.objects
                .get(&key)
                .await
                .map_err(|error| ProviderError::Transport {
                    provider: "storage",
                    message: error.to_string(),
                }),
        )
    }
}

#[cfg(test)]
mod tests {
    use looptake_core::{FixedClock, TeamId, WorkspaceId};
    use looptake_storage::{MemoryStore, ObjectKind, PutOptions};

    use super::*;

    #[tokio::test]
    async fn public_media_of_this_site_is_read_from_the_store_and_nothing_else_is() {
        let site = Url::parse("http://192.168.1.20:8080").expect("site");
        let clock = Arc::new(FixedClock::parse("2026-08-12T09:00:00Z").expect("clock"));
        let base = Url::parse("http://192.168.1.20:8080/").expect("base");
        let objects: Arc<dyn ObjectStore> = Arc::new(MemoryStore::new(clock).with_cdn_base(base));
        let team = TeamId::from_uuid(uuid::Uuid::from_u128(1));
        let workspace = WorkspaceId::from_uuid(uuid::Uuid::from_u128(2));
        let public = StorageKey::new(
            team,
            workspace,
            ObjectKind::Render,
            uuid::Uuid::from_u128(3),
            "a.mp4",
        )
        .expect("key");
        let private = StorageKey::new(
            team,
            workspace,
            ObjectKind::Crawl,
            uuid::Uuid::from_u128(4),
            "b.png",
        )
        .expect("key");
        for key in [&public, &private] {
            objects
                .put(key, Bytes::from_static(b"bytes"), &PutOptions::for_key(key))
                .await
                .expect("put");
        }
        let own = StoredMedia::new(Arc::clone(&objects), site);

        let public_url = objects.public_url(&public).expect("public").to_string();
        assert_eq!(
            own.read(&public_url).await.expect("ours").expect("read"),
            "bytes"
        );
        let private_url = format!("http://192.168.1.20:8080/{}", private.to_path());
        assert!(
            own.read(&private_url).await.is_none(),
            "a private key is never read by URL"
        );
        assert!(
            own.read("https://elsewhere.example/media/x.mp4")
                .await
                .is_none()
        );
    }
}
