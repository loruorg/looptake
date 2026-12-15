//! [`super::super::LabStore`] over the in-memory tables, applying the statements' predicates.

use looptake_core::Clock as _;
use looptake_core::{TeamId, WorkspaceId};
use looptake_db::DbError;
use looptake_db::lab::{
    ItemMarks, ItemStatus, LabItem, LabRun, Look, NewLook, RunPage, RunQuery, RunWithItems,
};
use looptake_db::lab_chains::{LabChain, NewLabChain};
use uuid::Uuid;

use super::{Inner, MemoryStore};
use crate::store::{LabReservation, LabStore, Result, missing, within_queue_limit};

impl Inner {
    fn lab_run_with_items(&self, team: TeamId, id: Uuid) -> Option<RunWithItems> {
        let run = self
            .lab_runs
            .iter()
            .find(|(owner, row)| *owner == team && row.id == id)
            .map(|(_, row)| row.clone())?;
        let items = self
            .lab_items
            .iter()
            .filter(|(owner, row)| *owner == team && row.run_id == id)
            .map(|(_, row)| row.clone())
            .collect();
        Some(RunWithItems { run, items })
    }

    fn active_lab_items(&self, team: TeamId) -> i64 {
        let count = self
            .lab_items
            .iter()
            .filter(|(owner, row)| *owner == team && row.status.is_active())
            .count();
        i64::try_from(count).unwrap_or(i64::MAX)
    }
}

impl MemoryStore {
    /// Edit one Lab item in place, as the worker's statements do.
    pub fn with_lab_item<R>(&self, id: Uuid, edit: impl FnOnce(&mut LabItem) -> R) -> Option<R> {
        let mut inner = self.inner.lock();
        inner
            .lab_items
            .iter_mut()
            .find(|(_, row)| row.id == id)
            .map(|(_, row)| edit(row))
    }

    /// Every Lab item of every team, for tests.
    #[must_use]
    pub fn lab_item_rows(&self) -> Vec<LabItem> {
        self.inner
            .lock()
            .lab_items
            .iter()
            .map(|(_, row)| row.clone())
            .collect()
    }

    /// Edit one plan in place, as the worker's statements do.
    pub fn with_lab_chain<R>(&self, id: Uuid, edit: impl FnOnce(&mut LabChain) -> R) -> Option<R> {
        let mut inner = self.inner.lock();
        inner
            .lab_chains
            .iter_mut()
            .find(|(_, row)| row.id == id)
            .map(|(_, row)| edit(row))
    }

    /// Every plan of every team, for tests.
    #[must_use]
    pub fn lab_chain_rows(&self) -> Vec<LabChain> {
        self.inner
            .lock()
            .lab_chains
            .iter()
            .map(|(_, row)| row.clone())
            .collect()
    }

    /// Mark one item finished, for tests that need a slot back.
    pub fn settle_lab_item(&self, id: Uuid, status: ItemStatus) {
        let now = self.clock.now();
        self.with_lab_item(id, |row| {
            row.status = status;
            row.finished_at = Some(now);
        });
    }
}

#[async_trait::async_trait]
impl LabStore for MemoryStore {
    async fn start_lab_run(
        &self,
        team: TeamId,
        reservation: LabReservation,
    ) -> Result<RunWithItems> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        if !inner.owns(team, reservation.run.workspace_id) {
            return missing();
        }
        within_queue_limit(
            inner.active_lab_items(team),
            reservation.items.len(),
            reservation.queue_limit,
        )?;
        // All or nothing, as the transaction is: a refusal leaves the meter as it was.
        let saved = inner.books.get(&team).cloned();
        for item in &reservation.items {
            if let Err(error) = inner.reserve(
                team,
                &item.reservation,
                reservation.run.workspace_id,
                Some(&item.item.model),
                now,
            ) {
                inner.restore_book(team, saved);
                return Err(error);
            }
        }
        let run = reservation.run.row(now);
        inner.lab_runs.push((team, run.clone()));
        let mut items = Vec::with_capacity(reservation.items.len());
        for item in reservation.items {
            let row = LabItem::queued(&item.item, now);
            inner.lab_items.push((team, row.clone()));
            inner.queue(team, item.job, now);
            items.push(row);
        }
        Ok(RunWithItems { run, items })
    }

    async fn lab_run(&self, team: TeamId, id: Uuid) -> Result<RunWithItems> {
        self.inner
            .lock()
            .lab_run_with_items(team, id)
            .map_or_else(missing, Ok)
    }

    async fn lab_runs(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        query: RunQuery,
    ) -> Result<RunPage> {
        let inner = self.inner.lock();
        let mut runs: Vec<&LabRun> = inner
            .lab_runs
            .iter()
            .filter(|(owner, row)| *owner == team && row.workspace_id == workspace)
            .map(|(_, row)| row)
            .collect();
        // `timestamptz` keeps microseconds, so the order and the cursor compare at that grain.
        runs.sort_by(|a, b| {
            (b.created_at.timestamp_micros(), b.id).cmp(&(a.created_at.timestamp_micros(), a.id))
        });
        let all: Vec<RunWithItems> = runs
            .into_iter()
            .filter_map(|run| inner.lab_run_with_items(team, run.id))
            .filter(|row| query.filter.matches(row))
            .collect();
        Ok(RunPage::of(all, &query))
    }

    async fn mark_lab_item(
        &self,
        team: TeamId,
        id: Uuid,
        marks: ItemMarks,
    ) -> Result<Option<LabItem>> {
        let mut inner = self.inner.lock();
        // `MARK_ITEM`: a succeeded item of this team, or nothing.
        let Some((_, row)) = inner.lab_items.iter_mut().find(|(owner, row)| {
            *owner == team && row.id == id && row.status == ItemStatus::Succeeded
        }) else {
            return Ok(None);
        };
        marks.apply(row);
        let item = row.clone();
        // `LIKE_ITEM_ASSETS`.
        if let Some(liked) = marks.liked {
            for asset in inner
                .assets
                .iter_mut()
                .filter(|asset| asset.lab_item_id == Some(id))
            {
                asset.liked = liked;
            }
        }
        Ok(Some(item))
    }

    async fn lab_item(&self, team: TeamId, id: Uuid) -> Result<(LabRun, LabItem)> {
        let inner = self.inner.lock();
        let Some(item) = inner
            .lab_items
            .iter()
            .find(|(owner, row)| *owner == team && row.id == id)
            .map(|(_, row)| row.clone())
        else {
            return missing();
        };
        inner
            .lab_runs
            .iter()
            .find(|(owner, row)| *owner == team && row.id == item.run_id)
            .map(|(_, run)| (run.clone(), item))
            .map_or_else(missing, Ok)
    }

    async fn active_lab_items(&self, team: TeamId) -> Result<i64> {
        Ok(self.inner.lock().active_lab_items(team))
    }

    async fn claim_lab_item(
        &self,
        team: TeamId,
        id: Uuid,
        slots: looptake_db::lab::Slots,
    ) -> Result<looptake_db::lab::ItemClaim> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        let Some(target) = inner
            .lab_items
            .iter()
            .find(|(owner, row)| *owner == team && row.id == id)
            .map(|(_, row)| row.clone())
        else {
            return missing();
        };
        let claim = looptake_db::lab::decide(
            &target,
            inner
                .lab_items
                .iter()
                .filter(|(owner, _)| *owner == team)
                .map(|(_, row)| row),
            slots,
        );
        if matches!(claim, looptake_db::lab::ItemClaim::Started(_))
            && target.status == ItemStatus::Queued
            && let Some((_, row)) = inner.lab_items.iter_mut().find(|(_, row)| row.id == id)
        {
            row.status = ItemStatus::Running;
            row.started_at.get_or_insert(now);
            return Ok(looptake_db::lab::ItemClaim::Started(row.clone()));
        }
        Ok(claim)
    }

    async fn looks(&self, team: TeamId, workspace: WorkspaceId) -> Result<Vec<Look>> {
        let inner = self.inner.lock();
        let mut rows: Vec<Look> = inner
            .looks
            .iter()
            .filter(|(owner, row)| *owner == team && row.workspace_id == workspace)
            .map(|(_, row)| row.clone())
            .collect();
        rows.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(b.id.cmp(&a.id)));
        Ok(rows)
    }

    async fn look(&self, team: TeamId, id: Uuid) -> Result<Look> {
        self.inner
            .lock()
            .looks
            .iter()
            .find(|(owner, row)| *owner == team && row.id == id)
            .map(|(_, row)| row.clone())
            .map_or_else(missing, Ok)
    }

    async fn create_look(&self, team: TeamId, new: NewLook) -> Result<Look> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        if !inner.owns(team, new.workspace_id) {
            return missing();
        }
        let row = new.row(now);
        inner.looks.push((team, row.clone()));
        Ok(row)
    }

    async fn delete_look(&self, team: TeamId, id: Uuid) -> Result<bool> {
        let mut inner = self.inner.lock();
        let before = inner.looks.len();
        inner
            .looks
            .retain(|(owner, row)| !(*owner == team && row.id == id));
        Ok(inner.looks.len() < before)
    }

    async fn start_lab_chain(
        &self,
        team: TeamId,
        chain: NewLabChain,
        job: looptake_db::jobs::NewJob,
    ) -> Result<LabChain> {
        let now = self.clock.now();
        let mut inner = self.inner.lock();
        if !inner.owns(team, chain.workspace_id) {
            return missing();
        }
        if chain.steps.is_empty() || chain.steps.len() > looptake_core::chain::MAX_STEPS {
            return Err(DbError::InvalidRow {
                detail: "a plan has one to eight steps".to_owned(),
            });
        }
        let row = LabChain::from_new(&chain, now);
        inner.lab_chains.push((team, row.clone()));
        inner.queue(team, job, now);
        Ok(row)
    }

    async fn lab_chain(&self, team: TeamId, id: Uuid) -> Result<LabChain> {
        self.inner
            .lock()
            .lab_chains
            .iter()
            .find(|(owner, row)| *owner == team && row.id == id)
            .map_or_else(missing, |(_, row)| Ok(row.clone()))
    }

    async fn lab_chains(
        &self,
        team: TeamId,
        workspace: WorkspaceId,
        limit: u32,
    ) -> Result<Vec<LabChain>> {
        let inner = self.inner.lock();
        let mut rows: Vec<LabChain> = inner
            .lab_chains
            .iter()
            .filter(|(owner, row)| *owner == team && row.workspace_id == workspace)
            .map(|(_, row)| row.clone())
            .collect();
        rows.sort_by_key(|row| std::cmp::Reverse((row.created_at, row.id)));
        rows.truncate(limit.clamp(1, looptake_db::lab_chains::MAX_LIST) as usize);
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    use looptake_core::{LabKind, UsageKind};
    use looptake_db::lab::{ITEM_REF_KIND, NewLabItem, NewLabRun, PURPOSE_RUN};

    use crate::store::{LabItemReservation, LabReservation, LabStore as _, Reservation};
    use crate::testing::Harness;

    async fn reservation(harness: &Harness, micros: &[i64], limit: u32) -> LabReservation {
        let run_id = uuid::Uuid::new_v4();
        let terms = looptake_db::usage::Terms::of(&harness.allowance().await);
        LabReservation {
            run: NewLabRun {
                id: run_id,
                workspace_id: harness.workspace,
                kind: LabKind::Video,
                prompt: "a fox on a skateboard".to_owned(),
                draft: true,
                purpose: PURPOSE_RUN,
                source_item_id: None,
                params: serde_json::json!({}),
            },
            items: micros
                .iter()
                .map(|&micros| {
                    let id = uuid::Uuid::new_v4();
                    LabItemReservation {
                        item: NewLabItem {
                            id,
                            run_id,
                            model: "bytedance/seedance-2.5".to_owned(),
                            tier: "480p".to_owned(),
                            seed: None,
                            quote_micros: micros,
                            reserved_micros: micros,
                            lane: looptake_core::Lane::Metered,
                            params: serde_json::json!({}),
                        },
                        reservation: Reservation {
                            entry_id: uuid::Uuid::new_v4(),
                            kind: UsageKind::Lab,
                            lane: looptake_core::Lane::Metered,
                            micros,
                            terms,
                            ref_id: id,
                            ref_kind: ITEM_REF_KIND,
                        },
                        job: crate::jobs::lab_item(
                            looptake_core::JobId::from_uuid(uuid::Uuid::new_v4()),
                            harness.workspace,
                            id,
                        ),
                    }
                })
                .collect(),
            queue_limit: limit,
        }
    }

    #[tokio::test]
    async fn a_run_debits_every_item_and_queues_one_job_each() {
        let harness = Harness::new().await;
        let before = harness.store.usage_book(harness.team).used;
        let run = harness
            .store
            .start_lab_run(harness.team, reservation(&harness, &[412, 9], 10).await)
            .await
            .expect("affordable");
        assert_eq!(run.items.len(), 2);
        assert_eq!(
            harness.store.usage_book(harness.team).used,
            before + looptake_core::charge_micros(412) + looptake_core::charge_micros(9)
        );
        let jobs = harness
            .store
            .queued_jobs()
            .into_iter()
            .filter(|(_, job)| job.kind == crate::jobs::LAB_ITEM)
            .count();
        assert_eq!(jobs, 2);
        assert_eq!(
            harness
                .store
                .active_lab_items(harness.team)
                .await
                .expect("count"),
            2
        );
    }

    #[tokio::test]
    async fn a_short_balance_writes_nothing_at_all() {
        let harness = Harness::new().await;
        // Room for one of the two items, so all or nothing is what is tested.
        let allowance = harness.allowance().await;
        let terms = looptake_db::usage::Terms::of(&allowance);
        harness.store.set_used(
            harness.team,
            &terms,
            allowance.budget().expect("a plan") - 500,
        );
        let rows = harness.store.usage_rows().len();
        let refused = harness
            .store
            .start_lab_run(harness.team, reservation(&harness, &[412, 412], 10).await)
            .await
            .expect_err("824 of 500");
        assert!(
            matches!(
                refused,
                looptake_db::DbError::Core(looptake_core::CoreError::Usage(_))
            ),
            "{refused:?}"
        );
        assert_eq!(
            harness.store.usage_rows().len(),
            rows,
            "the first item must not be charged alone"
        );
        assert!(harness.store.lab_item_rows().is_empty());
    }

    #[tokio::test]
    async fn the_queue_cap_counts_what_is_already_in_flight() {
        let harness = Harness::new().await;
        harness
            .store
            .start_lab_run(harness.team, reservation(&harness, &[10, 10], 3).await)
            .await
            .expect("two of three");
        let refused = harness
            .store
            .start_lab_run(harness.team, reservation(&harness, &[10, 10], 3).await)
            .await
            .expect_err("four of three");
        assert!(
            matches!(
                refused,
                looptake_db::DbError::QuotaExhausted {
                    metric: crate::store::LAB_QUEUE_METRIC
                }
            ),
            "{refused:?}"
        );
        // A finished item frees its slot.
        let first = harness.store.lab_item_rows()[0].id;
        harness
            .store
            .settle_lab_item(first, looptake_db::lab::ItemStatus::Succeeded);
        harness
            .store
            .start_lab_run(harness.team, reservation(&harness, &[10, 10], 3).await)
            .await
            .expect("one finished, so two fit again");
    }

    #[tokio::test]
    async fn another_teams_run_is_not_found() {
        let harness = Harness::new().await;
        let run = harness
            .store
            .start_lab_run(harness.team, reservation(&harness, &[10], 3).await)
            .await
            .expect("run");
        let other = looptake_core::TeamId::from_uuid(uuid::Uuid::new_v4());
        assert!(harness.store.lab_run(other, run.run.id).await.is_err());
        assert!(
            harness
                .store
                .lab_item(other, run.items[0].id)
                .await
                .is_err()
        );
    }
}
