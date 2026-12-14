//! Object storage for Looptake: derived keys, retention classes, presigned URLs, and a fake.
//!
//! [`ObjectStore`] is the trait; [`S3Store`] talks to a real bucket and [`MemoryStore`] runs the same
//! guards in memory. Key layout is `{retention}/{team}/{workspace}/{kind}/{id}/{filename}`: retention
//! leads because S3 lifecycle rules match a literal prefix. Retention comes from
//! [`ObjectKind::retention`], never from the caller; the filename is the only customer input.

pub mod config;
pub mod key;
pub mod memory;
pub mod retention;
pub mod s3;
pub mod store;
pub mod sweep;

pub use config::{
    ConfigError, Credentials, MAX_INLINE_OBJECT_BYTES, SETUP_DOCS, SetupError, Storage,
    StorageConfig, Ttl, open_checked,
};
pub use key::{FileName, KEY_SEGMENTS, KeyError, KeyPrefix, StorageKey, WORKSPACE_SENTINEL};
pub use memory::{MEMORY_HOST, MemoryStore};
pub use retention::{CacheControl, ObjectKind, RetentionClass};
pub use s3::S3Store;
pub use store::{
    MAX_LIST_KEYS, ObjectMeta, ObjectStore, PresignedMethod, PresignedUrl, PutOptions, StorageError,
};
pub use sweep::{Swept, delete_entity_objects};

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use bytes::Bytes;
    use looptake_core::{FixedClock, SeededEntropy, TeamId, WorkspaceId};

    use super::*;

    /// Both implementations must agree on everything a caller can observe. Only the offline half
    /// (guards, derived headers, public URL rule) is checked here; I/O needs a bucket.
    #[tokio::test]
    async fn both_stores_refuse_the_same_things() {
        let clock = Arc::new(FixedClock::parse("2026-08-12T09:00:00Z").expect("clock"));
        let memory = MemoryStore::new(clock.clone());
        let s3 = S3Store::new(
            &StorageConfig::new(
                "https://abc123.r2.cloudflarestorage.com",
                "auto",
                "looptake-media",
                Credentials::new("AKIAEXAMPLEKEYID", "super-secret-value"),
                true,
            )
            .expect("valid config"),
            clock,
        );

        let entropy = SeededEntropy::for_tests(31);
        let team = TeamId::generate(&entropy);
        let workspace = WorkspaceId::generate(&entropy);
        let id = looptake_core::uuid_v4(&entropy);

        let invoice = StorageKey::team_scoped(team, ObjectKind::Invoice, id, "2026-08.pdf")
            .expect("valid key");
        let render = StorageKey::new(team, workspace, ObjectKind::Render, id, "final.mp4")
            .expect("valid key");
        let frame =
            StorageKey::new(team, workspace, ObjectKind::Frame, id, "f.png").expect("valid key");

        // An invoice is undeletable through both, and both refuse before any request is made.
        for store in [&memory as &dyn ObjectStore, &s3 as &dyn ObjectStore] {
            assert!(matches!(
                store.delete(&invoice).await,
                Err(StorageError::RetentionRefusesDelete { .. })
            ));
            // Demoting durable media into the expiring prefix is the deletion nobody notices for
            // seven days.
            assert!(matches!(
                store.copy(&render, &frame).await,
                Err(StorageError::IllegalCopy { .. })
            ));
            // No CDN base on either, so nothing is publicly addressable at all.
            assert_eq!(store.public_url(&render), None);
            // A protected source must not be copied out of its class: that would bypass both
            // `guard_delete` and the CDN refusal.
            assert!(
                matches!(
                    store.copy(&invoice, &render).await,
                    Err(StorageError::IllegalCopy { .. })
                ),
                "an object whose class refuses deletion was copied into one that permits it"
            );
        }
    }

    /// Evidence cannot be replaced, only read. The original must survive the refused `put`.
    #[tokio::test]
    async fn write_once_means_the_bytes_that_were_attested_to_are_the_bytes_that_remain() {
        let clock = Arc::new(FixedClock::parse("2026-08-12T09:00:00Z").expect("clock"));
        let store = MemoryStore::new(clock);

        let entropy = SeededEntropy::for_tests(41);
        let team = TeamId::generate(&entropy);
        let workspace = WorkspaceId::generate(&entropy);
        let id = looptake_core::uuid_v4(&entropy);

        let release = StorageKey::new(
            team,
            workspace,
            ObjectKind::ConsentArtefact,
            id,
            "release.pdf",
        )
        .expect("valid key");
        let signed = Bytes::from_static(b"the release the subject signed");
        store
            .put(&release, signed.clone(), &PutOptions::for_key(&release))
            .await
            .expect("the first write of an artefact is an ordinary write");

        let refused = store
            .put(&release, Bytes::new(), &PutOptions::for_key(&release))
            .await;
        assert!(
            matches!(refused, Err(StorageError::RetentionRefusesOverwrite { .. })),
            "an invoice-class object was overwritten: {refused:?}"
        );
        assert_eq!(
            store
                .get(&release)
                .await
                .expect("the release is still there"),
            signed,
            "the write was refused and the bytes changed anyway, which is the worse defect"
        );

        // A presigned PUT writes where no guard of ours runs, so refuse when the URL is minted.
        let minted = store
            .presigned_put(&release, Ttl::for_put(), &PutOptions::for_key(&release))
            .await;
        assert!(
            matches!(minted, Err(StorageError::RetentionRefusesOverwrite { .. })),
            "a write credential was minted for an object that may not be rewritten: {minted:?}"
        );

        // Write-once applies to the class that refuses deletion, not to media: a retried render must land.
        let render = StorageKey::new(team, workspace, ObjectKind::Render, id, "final.mp4")
            .expect("valid key");
        for attempt in [b"first".as_slice(), b"second".as_slice()] {
            store
                .put(
                    &render,
                    Bytes::from_static(attempt),
                    &PutOptions::for_key(&render),
                )
                .await
                .expect("media is not write-once");
        }
        assert_eq!(
            store.get(&render).await.expect("the render"),
            Bytes::from_static(b"second")
        );
    }

    /// The end-to-end path a worker takes: rasterise into scratch, promote to media, hand out a URL.
    #[tokio::test]
    async fn a_render_is_promoted_out_of_the_expiring_prefix_and_then_addressable() {
        let clock = Arc::new(FixedClock::parse("2026-08-12T09:00:00Z").expect("clock"));
        let base = url::Url::parse("https://cdn.looptake.com/").expect("url");
        let store: Arc<dyn ObjectStore> = Arc::new(MemoryStore::new(clock).with_cdn_base(base));

        let entropy = SeededEntropy::for_tests(32);
        let team = TeamId::generate(&entropy);
        let workspace = WorkspaceId::generate(&entropy);
        let content = looptake_core::uuid_v4(&entropy);

        let preview = StorageKey::new(team, workspace, ObjectKind::Preview, content, "preview.mp4")
            .expect("valid key");
        let published = StorageKey::new(team, workspace, ObjectKind::Render, content, "final.mp4")
            .expect("valid key");

        store
            .put(
                &preview,
                Bytes::from_static(b"encoded"),
                &PutOptions::for_key(&preview),
            )
            .await
            .expect("put");
        // Scratch has no public URL: the object may not be there tomorrow, and a cached CDN 404
        // outlives the object that caused it.
        assert_eq!(store.public_url(&preview), None);

        store.copy(&preview, &published).await.expect("promote");
        let url = store
            .public_url(&published)
            .expect("media is publicly addressable");
        assert_eq!(
            url.as_str(),
            format!("https://cdn.looptake.com/{}", published.to_path())
        );

        // The scratch original is deletable; the published copy survives it.
        store.delete(&preview).await.expect("delete scratch");
        assert_eq!(
            store.get(&published).await.expect("get"),
            Bytes::from_static(b"encoded")
        );
    }

    /// A customer-supplied filename never reaches a key, whichever door it comes through.
    #[test]
    fn the_crate_has_exactly_one_door_for_customer_input() {
        let entropy = SeededEntropy::for_tests(33);
        let team = TeamId::generate(&entropy);
        let workspace = WorkspaceId::generate(&entropy);
        let id = looptake_core::uuid_v4(&entropy);

        for hostile in [
            "../../../invoice/2026-08.pdf",
            "/etc/passwd",
            "x\0.mp4",
            "x.html",
        ] {
            assert!(
                StorageKey::new(team, workspace, ObjectKind::Asset, id, hostile).is_err(),
                "{hostile:?} was accepted by the constructor"
            );
            assert!(
                StorageKey::team_scoped(team, ObjectKind::Invoice, id, hostile).is_err(),
                "{hostile:?} was accepted by the team-scoped constructor"
            );
            // And through the parse path, which is how a database column becomes a key again.
            let smuggled = format!("media/{team}/{workspace}/asset/{id}/{hostile}");
            assert!(StorageKey::parse(&smuggled).is_err(), "{smuggled:?} parsed");
        }
    }
}
