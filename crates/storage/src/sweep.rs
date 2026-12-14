//! Removing the objects one row owns of one kind.
//!
//! A free function over [`ObjectStore`], built from two calls both stores make identically. The
//! caller must first confirm no other row references the bytes. One call removes at most
//! [`MAX_LIST_KEYS`] objects (see [`Swept::truncated`]), and only keys that parse as a
//! [`StorageKey`].

use uuid::Uuid;

use looptake_core::{TeamId, WorkspaceId};

use crate::key::KeyPrefix;
use crate::retention::ObjectKind;
use crate::store::{MAX_LIST_KEYS, ObjectStore, StorageError};

/// What one sweep removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Swept {
    /// How many objects were deleted.
    pub deleted: usize,
    /// Whether the listing filled its page, so there may be more underneath the same prefix.
    ///
    /// Treat as "not finished" and call again. Not an error: the page really was removed.
    pub truncated: bool,
}

impl Swept {
    /// Whether the prefix is now empty as far as this crate can see.
    #[must_use]
    pub const fn is_complete(self) -> bool {
        !self.truncated
    }
}

/// Delete every object one entity owns of one kind.
///
/// The prefix is [`KeyPrefix::entity`]. There is no variant taking a [`KeyPrefix`], so a tenant's
/// `media/` (which holds customer uploads, [`ObjectKind::Asset`]) cannot be swept.
///
/// # Errors
///
/// [`StorageError::RetentionRefusesSweep`] if the kind's class refuses deletion, checked before the
/// listing. [`guard_delete`](crate::store::guard_delete) still refuses per object.
/// [`StorageError::Key`] for a team-scoped kind. Backend errors are returned unchanged.
pub async fn delete_entity_objects(
    store: &dyn ObjectStore,
    team: TeamId,
    workspace: WorkspaceId,
    kind: ObjectKind,
    entity: Uuid,
) -> Result<Swept, StorageError> {
    let prefix = KeyPrefix::entity(team, workspace, kind, entity)?;

    // Checked before the listing, so a refused sweep issues no request and deletes nothing.
    if !prefix.retention().permits_delete() {
        return Err(StorageError::RetentionRefusesSweep {
            prefix: prefix.as_str().to_owned(),
            class: prefix.retention(),
        });
    }

    let listed = store.list_prefix(&prefix, MAX_LIST_KEYS).await?;
    let truncated = listed.len() >= MAX_LIST_KEYS;

    let mut deleted = 0;
    for meta in listed {
        store.delete(&meta.key).await?;
        deleted += 1;
    }

    Ok(Swept { deleted, truncated })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use bytes::Bytes;
    use looptake_core::{FixedClock, SeededEntropy, TeamId, WorkspaceId};

    use super::*;
    use crate::key::StorageKey;
    use crate::memory::MemoryStore;
    use crate::retention::RetentionClass;
    use crate::store::PutOptions;

    struct World {
        store: Arc<MemoryStore>,
        team: TeamId,
        other_team: TeamId,
        workspace: WorkspaceId,
        entropy: SeededEntropy,
    }

    fn world(seed: u64) -> World {
        let clock = Arc::new(FixedClock::parse("2026-08-17T09:00:00Z").expect("clock"));
        let entropy = SeededEntropy::for_tests(seed);
        World {
            store: Arc::new(MemoryStore::new(clock)),
            team: TeamId::generate(&entropy),
            other_team: TeamId::generate(&entropy),
            workspace: WorkspaceId::generate(&entropy),
            entropy,
        }
    }

    impl World {
        async fn put(
            &self,
            team: TeamId,
            kind: ObjectKind,
            entity: Uuid,
            filename: &str,
        ) -> StorageKey {
            let key = StorageKey::new(team, self.workspace, kind, entity, filename).expect("key");
            self.store
                .put(
                    &key,
                    Bytes::from_static(b"bytes"),
                    &PutOptions::for_key(&key),
                )
                .await
                .expect("put");
            key
        }
    }

    #[tokio::test]
    async fn a_sweep_removes_one_entity_and_leaves_its_neighbours_standing() {
        let w = world(101);
        let content = looptake_core::uuid_v4(&w.entropy);
        let sibling = looptake_core::uuid_v4(&w.entropy);

        let doomed = w.put(w.team, ObjectKind::Render, content, "a.mp4").await;
        let also_doomed = w.put(w.team, ObjectKind::Render, content, "b.mp4").await;
        // Same kind, different row.
        let neighbour = w.put(w.team, ObjectKind::Render, sibling, "a.mp4").await;
        // Same row, different kind: a sweep names one kind at a time, so this survives this call.
        let other_kind = w.put(w.team, ObjectKind::Thumbnail, content, "a.png").await;
        // Same everything, different tenant. The team segment is what keeps this out.
        let other_tenant = w
            .put(w.other_team, ObjectKind::Render, content, "a.mp4")
            .await;

        let swept = delete_entity_objects(
            w.store.as_ref(),
            w.team,
            w.workspace,
            ObjectKind::Render,
            content,
        )
        .await
        .expect("sweep");

        assert_eq!(swept.deleted, 2);
        assert!(swept.is_complete());
        assert!(w.store.head(&doomed).await.is_err());
        assert!(w.store.head(&also_doomed).await.is_err());
        assert!(
            w.store.head(&neighbour).await.is_ok(),
            "another row's render"
        );
        assert!(w.store.head(&other_kind).await.is_ok(), "another kind");
        assert!(
            w.store.head(&other_tenant).await.is_ok(),
            "another team's identical id"
        );
    }

    /// The guard that must never come off: evidence is refused, and refused before any request.
    #[tokio::test]
    async fn a_sweep_cannot_be_pointed_at_the_class_that_refuses_deletion() {
        let w = world(102);
        let artefact = looptake_core::uuid_v4(&w.entropy);
        let key = w
            .put(w.team, ObjectKind::ConsentArtefact, artefact, "release.pdf")
            .await;
        assert_eq!(key.retention(), RetentionClass::Invoice);

        let refused = delete_entity_objects(
            w.store.as_ref(),
            w.team,
            w.workspace,
            ObjectKind::ConsentArtefact,
            artefact,
        )
        .await;

        assert!(matches!(
            refused,
            Err(StorageError::RetentionRefusesSweep {
                class: RetentionClass::Invoice,
                ..
            })
        ));
        assert!(
            w.store.head(&key).await.is_ok(),
            "the release a likeness rests on survives the sweep that was pointed at it"
        );
    }

    /// The per-object guard is still underneath as a second layer.
    #[tokio::test]
    async fn the_per_object_guard_refuses_the_same_object_on_its_own() {
        let w = world(103);
        let artefact = looptake_core::uuid_v4(&w.entropy);
        let key = w
            .put(w.team, ObjectKind::ConsentArtefact, artefact, "release.pdf")
            .await;

        assert!(matches!(
            w.store.delete(&key).await,
            Err(StorageError::RetentionRefusesDelete { .. })
        ));
    }

    #[tokio::test]
    async fn a_team_scoped_kind_has_no_entity_prefix_and_is_refused_as_a_key_error() {
        let w = world(104);
        let invoice = looptake_core::uuid_v4(&w.entropy);

        let refused = delete_entity_objects(
            w.store.as_ref(),
            w.team,
            w.workspace,
            ObjectKind::Invoice,
            invoice,
        )
        .await;

        assert!(matches!(refused, Err(StorageError::Key(_))));
    }

    #[tokio::test]
    async fn an_empty_prefix_sweeps_nothing_and_says_so() {
        let w = world(105);
        let never_rendered = looptake_core::uuid_v4(&w.entropy);

        let swept = delete_entity_objects(
            w.store.as_ref(),
            w.team,
            w.workspace,
            ObjectKind::Render,
            never_rendered,
        )
        .await
        .expect("sweep");

        assert_eq!(swept, Swept::default());
        assert!(swept.is_complete());
    }

    #[tokio::test]
    async fn the_expiring_class_is_sweepable_too() {
        let w = world(106);
        let export = looptake_core::uuid_v4(&w.entropy);
        let key = w
            .put(w.team, ObjectKind::Export, export, "bundle.zip")
            .await;
        assert_eq!(key.retention(), RetentionClass::Scratch);

        let swept = delete_entity_objects(
            w.store.as_ref(),
            w.team,
            w.workspace,
            ObjectKind::Export,
            export,
        )
        .await
        .expect("sweep");

        assert_eq!(swept.deleted, 1);
        assert!(w.store.head(&key).await.is_err());
    }

    /// A full page is not a finished sweep. Asserted against the real cap the store applies.
    #[tokio::test]
    async fn a_full_page_reports_itself_as_unfinished() {
        let w = world(107);
        let content = looptake_core::uuid_v4(&w.entropy);
        for index in 0..MAX_LIST_KEYS {
            w.put(w.team, ObjectKind::Render, content, &format!("{index}.mp4"))
                .await;
        }

        let swept = delete_entity_objects(
            w.store.as_ref(),
            w.team,
            w.workspace,
            ObjectKind::Render,
            content,
        )
        .await
        .expect("sweep");

        assert_eq!(swept.deleted, MAX_LIST_KEYS);
        assert!(
            !swept.is_complete(),
            "a caller told this was complete would report a removal it did not finish"
        );
    }
}
