//! [`super::super::ProductionStore`] over the in-memory tables, applying the statements'
//! predicates: the revision check, the workspace's ownership and the cast library's references.

use looptake_core::Clock as _;
use looptake_core::production::Production;
use looptake_core::production::cast::CastMember;
use looptake_core::{TeamId, WorkspaceId};
use looptake_db::DbError;
use looptake_db::productions::{ListFilter, MAX_LIST, REVISION_CONFLICT, Series};
use uuid::Uuid;

use super::MemoryStore;
use crate::store::{ProductionStore, Result, missing};

#[async_trait::async_trait]
impl ProductionStore for MemoryStore {
    async fn create_production(
        &self,
        team: TeamId,
        production: Production,
        job: Option<looptake_db::jobs::NewJob>,
    ) -> Result<Production> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        if !inner.owns(team, production.workspace_id) {
            return missing();
        }
        let mut row = production;
        row.revision = 0;
        row.created_at = now;
        row.updated_at = now;
        inner.productions.push((team, row.clone()));
        if let Some(job) = job {
            inner.queue(team, job, now);
        }
        Ok(row)
    }

    async fn production(&self, team: TeamId, id: Uuid) -> Result<Production> {
        self.inner
            .lock()
            .productions
            .iter()
            .find(|(owner, row)| *owner == team && row.id == id)
            .map_or_else(missing, |(_, row)| Ok(row.clone()))
    }

    async fn productions(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        filter: ListFilter,
    ) -> Result<Vec<Production>> {
        let inner = self.inner.lock();
        let mut rows: Vec<Production> = inner
            .productions
            .iter()
            .filter(|(owner, row)| *owner == team && row.workspace_id == workspace)
            .filter(|(_, row)| {
                filter
                    .series
                    .is_none_or(|series| row.series_id == Some(series))
            })
            .filter(|(_, row)| filter.status.is_none_or(|status| row.status() == status))
            .map(|(_, row)| row.clone())
            .collect();
        rows.sort_by_key(|row| std::cmp::Reverse((row.updated_at, row.id)));
        rows.truncate(filter.limit.clamp(1, MAX_LIST) as usize);
        Ok(rows)
    }

    async fn save_production(
        &self,
        team: TeamId,
        production: &Production,
        job: Option<looptake_db::jobs::NewJob>,
    ) -> Result<Production> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        let Some((_, stored)) = inner
            .productions
            .iter_mut()
            .find(|(owner, row)| *owner == team && row.id == production.id)
        else {
            return missing();
        };
        if stored.revision != production.revision {
            return Err(DbError::Conflict {
                constraint: REVISION_CONFLICT.to_owned(),
            });
        }
        let mut row = production.clone();
        row.revision += 1;
        row.updated_at = now;
        *stored = row.clone();
        if let Some(job) = job {
            inner.queue(team, job, now);
        }
        Ok(row)
    }

    async fn delete_production(&self, team: TeamId, id: Uuid) -> Result<bool> {
        let mut inner = self.inner.lock();
        let before = inner.productions.len();
        inner
            .productions
            .retain(|(owner, row)| !(*owner == team && row.id == id));
        Ok(inner.productions.len() < before)
    }

    async fn next_episode(&self, team: TeamId, series: Uuid) -> Result<u32> {
        let inner = self.inner.lock();
        Ok(inner
            .productions
            .iter()
            .filter(|(owner, row)| *owner == team && row.series_id == Some(series))
            .filter_map(|(_, row)| row.episode)
            .max()
            .unwrap_or(0)
            .saturating_add(1))
    }

    async fn create_series(&self, team: TeamId, series: Series) -> Result<Series> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        if !inner.owns(team, series.workspace_id) {
            return missing();
        }
        let row = Series {
            title: series.title.trim().to_owned(),
            created_at: now,
            updated_at: now,
            ..series
        };
        inner.series.push((team, row.clone()));
        Ok(row)
    }

    async fn series(&self, team: TeamId, id: Uuid) -> Result<Series> {
        self.inner
            .lock()
            .series
            .iter()
            .find(|(owner, row)| *owner == team && row.id == id)
            .map_or_else(missing, |(_, row)| Ok(row.clone()))
    }

    async fn series_list(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        limit: u32,
    ) -> Result<Vec<Series>> {
        let inner = self.inner.lock();
        let mut rows: Vec<Series> = inner
            .series
            .iter()
            .filter(|(owner, row)| *owner == team && row.workspace_id == workspace)
            .map(|(_, row)| row.clone())
            .collect();
        rows.sort_by_key(|row| std::cmp::Reverse((row.updated_at, row.id)));
        rows.truncate(limit.clamp(1, MAX_LIST) as usize);
        Ok(rows)
    }

    async fn save_series(&self, team: TeamId, series: &Series) -> Result<Series> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        let Some((_, stored)) = inner
            .series
            .iter_mut()
            .find(|(owner, row)| *owner == team && row.id == series.id)
        else {
            return missing();
        };
        series.title.trim().clone_into(&mut stored.title);
        stored.bible = series.bible.clone();
        stored.updated_at = now;
        Ok(stored.clone())
    }

    async fn elements(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        ids: &[Uuid],
    ) -> Result<Vec<CastMember>> {
        let inner = self.inner.lock();
        Ok(ids
            .iter()
            .filter_map(|id| {
                inner.elements.iter().find(|(owner, row)| {
                    *owner == team && row.id.as_uuid() == *id && row.workspace_id == workspace
                })
            })
            .map(|(_, row)| looptake_db::productions::member_of(row))
            .collect())
    }
}
