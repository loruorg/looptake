//! [`super::super::ElementStore`] over the in-memory tables, applying the schema's rules: one
//! handle per workspace, versions written once, consent moving with its record.

use chrono::{DateTime, Utc};
use looptake_core::Clock as _;
use looptake_core::{ConsentStatus, ElementId, TeamId, WorkspaceId};
use looptake_db::DbError;
use looptake_db::elements::{Element, ElementQuery, ElementVersion, Likeness};
use looptake_db::influencers::consent::ConsentTarget;

use super::{Inner, MemoryStore};
use crate::store::{ElementCreation, ElementEdit, ElementStore, Result, missing};

impl Inner {
    fn element_index(&self, team: TeamId, id: ElementId) -> Option<usize> {
        self.elements
            .iter()
            .position(|(owner, row)| *owner == team && row.id == id)
    }

    fn handle_taken(
        &self,
        workspace: WorkspaceId,
        handle: &str,
        other_than: Option<ElementId>,
    ) -> bool {
        self.elements.iter().any(|(_, row)| {
            row.workspace_id == workspace
                && row.handle.as_str() == handle
                && Some(row.id) != other_than
        })
    }

    /// Whether the likeness a consent record names is this team's.
    pub(super) fn has_likeness(&self, team: TeamId, target: ConsentTarget) -> bool {
        match target {
            ConsentTarget::Influencer(id) => self
                .influencers
                .iter()
                .any(|row| row.id == id && self.owns(team, row.workspace_id)),
            ConsentTarget::Element(id) => self.element_index(team, id).is_some(),
        }
    }

    /// Move a likeness's consent status with its record. An element that is not a real person's
    /// has no status to move, as `SET_CONSENT` matches no row.
    pub(super) fn set_likeness_status(
        &mut self,
        target: ConsentTarget,
        status: ConsentStatus,
        now: DateTime<Utc>,
    ) {
        match target {
            ConsentTarget::Influencer(id) => {
                if let Some(row) = self.influencers.iter_mut().find(|row| row.id == id) {
                    row.consent_status = Some(status);
                    row.updated_at = now;
                }
            }
            ConsentTarget::Element(id) => {
                if let Some((_, row)) = self.elements.iter_mut().find(|(_, row)| row.id == id)
                    && matches!(row.likeness, Likeness::RealPerson(_))
                {
                    row.likeness = Likeness::RealPerson(status);
                }
            }
        }
    }
}

fn conflict(constraint: &str) -> DbError {
    DbError::Conflict {
        constraint: constraint.to_owned(),
    }
}

#[async_trait::async_trait]
impl ElementStore for MemoryStore {
    async fn create_element(&self, team: TeamId, creation: ElementCreation) -> Result<Element> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        let new = creation.element;
        if !inner.owns(team, new.workspace_id) {
            return missing();
        }
        if inner.handle_taken(new.workspace_id, new.handle.as_str(), None) {
            return Err(conflict("elements_handle_unique"));
        }
        let row = new.row(now);
        inner.elements.push((team, row.clone()));
        inner
            .element_versions
            .push((team, row.id, row.version.clone()));
        if let Some(consent) = creation.consent {
            inner.record_consent(team, consent, now)?;
        }
        if let Some(audit) = creation.audit {
            inner.record_audit(team, audit, now);
        }
        Ok(row)
    }

    async fn list_elements(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        query: ElementQuery,
    ) -> Result<Vec<Element>> {
        let inner = self.inner.lock();
        let mut rows: Vec<Element> = inner
            .elements
            .iter()
            .filter(|(owner, row)| {
                *owner == team && row.workspace_id == workspace && query.matches(row)
            })
            .map(|(_, row)| row.clone())
            .collect();
        rows.sort_by_key(|row| std::cmp::Reverse((row.created_at, row.id)));
        Ok(rows)
    }

    async fn element(&self, team: TeamId, id: ElementId) -> Result<Element> {
        let inner = self.inner.lock();
        inner
            .element_index(team, id)
            .map(|at| inner.elements[at].1.clone())
            .map_or_else(missing, Ok)
    }

    async fn elements_by_handle(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        handles: Vec<String>,
    ) -> Result<Vec<Element>> {
        let inner = self.inner.lock();
        Ok(inner
            .elements
            .iter()
            .filter(|(owner, row)| {
                *owner == team
                    && row.workspace_id == workspace
                    && handles.iter().any(|handle| handle == row.handle.as_str())
            })
            .map(|(_, row)| row.clone())
            .collect())
    }

    async fn element_versions(&self, team: TeamId, id: ElementId) -> Result<Vec<ElementVersion>> {
        let inner = self.inner.lock();
        if inner.element_index(team, id).is_none() {
            return missing();
        }
        let mut rows: Vec<ElementVersion> = inner
            .element_versions
            .iter()
            .filter(|(owner, element, _)| *owner == team && *element == id)
            .map(|(_, _, row)| row.clone())
            .collect();
        rows.sort_by_key(|row| std::cmp::Reverse(row.version));
        Ok(rows)
    }

    async fn element_version(
        &self,
        team: TeamId,
        id: ElementId,
        version: i32,
    ) -> Result<ElementVersion> {
        let inner = self.inner.lock();
        inner
            .element_versions
            .iter()
            .find(|(owner, element, row)| {
                *owner == team && *element == id && row.version == version
            })
            .map(|(_, _, row)| row.clone())
            .map_or_else(missing, Ok)
    }

    async fn edit_element(
        &self,
        team: TeamId,
        id: ElementId,
        edit: ElementEdit,
    ) -> Result<Element> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        let Some(at) = inner.element_index(team, id) else {
            return missing();
        };
        let workspace = inner.elements[at].1.workspace_id;
        if let Some(handle) = edit.handle()
            && inner.handle_taken(workspace, handle.as_str(), Some(id))
        {
            return Err(conflict("elements_handle_unique"));
        }
        let current = inner.elements[at].1.current_version;
        if let Some(next) = edit.version()
            && next.based_on.is_some_and(|based_on| based_on != current)
        {
            return Err(conflict("element_versions_based_on"));
        }
        let version = edit.version().map(|next| ElementVersion {
            version: current + 1,
            body: next.body.clone(),
            note: next.note.clone(),
            created_at: now,
        });
        if let Some(version) = &version {
            inner.element_versions.push((team, id, version.clone()));
        }
        let row = &mut inner.elements[at].1;
        if let Some(handle) = edit.handle() {
            row.handle = handle.clone();
        }
        if let Some(version) = version {
            row.current_version = version.version;
            row.version = version;
        }
        row.updated_at = now;
        Ok(row.clone())
    }

    async fn delete_element(&self, team: TeamId, id: ElementId) -> Result<bool> {
        let mut inner = self.inner.lock();
        let before = inner.elements.len();
        inner
            .elements
            .retain(|(owner, row)| !(*owner == team && row.id == id));
        let deleted = inner.elements.len() < before;
        if deleted {
            inner
                .element_versions
                .retain(|(owner, element, _)| !(*owner == team && *element == id));
            inner
                .consents
                .retain(|(_, record)| record.target != ConsentTarget::Element(id));
        }
        Ok(deleted)
    }
}
