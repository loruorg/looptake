//! Lab plans: chains of steps, each started by the worker once the steps it takes from are done.
//! See `0112_lab_chains.sql` and [`looptake_core::chain`].

use chrono::{DateTime, Utc};
use looptake_core::WorkspaceId;
use looptake_core::chain::{ChainStatus, Step};
use serde_json::Value;
use uuid::Uuid;

use crate::error::{DbError, Result};
use crate::pool::TeamScope;
use crate::row::RowExt as _;

/// The most plans [`list`] reads.
pub const MAX_LIST: u32 = 20;

/// A plan the customer pressed Run on.
#[derive(Debug, Clone, PartialEq)]
pub struct NewLabChain {
    pub id: Uuid,
    pub workspace_id: WorkspaceId,
    pub title: String,
    /// `[{kind, id, label}]`.
    pub sources: Value,
    pub steps: Vec<Step>,
}

/// One plan and where it is.
#[derive(Debug, Clone, PartialEq)]
pub struct LabChain {
    pub id: Uuid,
    pub workspace_id: WorkspaceId,
    pub title: String,
    pub status: ChainStatus,
    pub sources: Value,
    pub steps: Vec<Step>,
    /// The first failed step's number; the first step is 1.
    pub failed_step: Option<i32>,
    pub error: Option<String>,
    pub post_id: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
}

impl LabChain {
    /// A new plan as the store would read it back at `now`, for the in-memory stores.
    #[must_use]
    pub fn from_new(new: &NewLabChain, now: DateTime<Utc>) -> Self {
        Self {
            id: new.id,
            workspace_id: new.workspace_id,
            title: new.title.trim().to_owned(),
            status: ChainStatus::Running,
            sources: new.sources.clone(),
            steps: new.steps.clone(),
            failed_step: None,
            error: None,
            post_id: None,
            created_at: now,
            updated_at: now,
            finished_at: None,
        }
    }

    /// Bring `status`, `failed_step` and `finished_at` in line with the steps, at `now`.
    pub fn settle(&mut self, now: DateTime<Utc>) {
        let (status, failed) = looptake_core::chain::status(&self.steps);
        self.status = status;
        self.failed_step = failed.and_then(|number| i32::try_from(number).ok());
        self.error = failed.and_then(|number| {
            let step = self.steps.get(number - 1)?;
            Some(format!(
                "Step {number} failed: {}",
                step.error.as_deref().unwrap_or("it did not finish.")
            ))
        });
        self.post_id = self.steps.iter().rev().find_map(|step| step.post_id);
        self.finished_at = match status {
            ChainStatus::Running => None,
            _ => self.finished_at.or(Some(now)),
        };
    }
}

macro_rules! chain_columns {
    () => {
        "id, workspace_id, title, status, sources, steps, failed_step, error, post_id, \
         created_at, updated_at, finished_at"
    };
}

const INSERT_CHAIN: &str = concat!(
    "insert into lab_chains (id, team_id, workspace_id, title, sources, steps) \
     values ($1, $2, $3, $4, $5, $6) returning ",
    chain_columns!()
);

const SELECT_CHAIN: &str = concat!(
    "select ",
    chain_columns!(),
    " from lab_chains where id = $1"
);

const LOCK_CHAIN: &str = concat!(
    "select ",
    chain_columns!(),
    " from lab_chains where id = $1 for update"
);

const SELECT_CHAINS: &str = concat!(
    "select ",
    chain_columns!(),
    " from lab_chains where workspace_id = $1 order by created_at desc, id desc limit $2"
);

const SAVE_CHAIN: &str = concat!(
    "update lab_chains set status = $2, steps = $3, failed_step = $4, error = $5, \
     post_id = $6, finished_at = $7 where id = $1 returning ",
    chain_columns!()
);

fn map_chain(row: &sqlx::postgres::PgRow) -> Result<LabChain> {
    Ok(LabChain {
        id: row.col("id")?,
        workspace_id: row.id("workspace_id")?,
        title: row.col("title")?,
        status: row.wire("status")?,
        sources: row.col("sources")?,
        steps: row.json("steps")?,
        failed_step: row.col("failed_step")?,
        error: row.col("error")?,
        post_id: row.col("post_id")?,
        created_at: row.col("created_at")?,
        updated_at: row.col("updated_at")?,
        finished_at: row.col("finished_at")?,
    })
}

fn steps_json(steps: &[Step]) -> Result<Value> {
    serde_json::to_value(steps).map_err(|error| DbError::InvalidRow {
        detail: format!("a plan's steps do not serialise: {error}"),
    })
}

/// Insert a running plan.
///
/// # Errors
///
/// [`DbError::InvalidRow`] for a plan with no steps or more than
/// [`looptake_core::chain::MAX_STEPS`]; otherwise the database's.
pub async fn create(scope: &mut TeamScope<'_>, new: &NewLabChain) -> Result<LabChain> {
    if new.steps.is_empty() || new.steps.len() > looptake_core::chain::MAX_STEPS {
        return Err(DbError::InvalidRow {
            detail: "a plan has one to eight steps".to_owned(),
        });
    }
    let row = sqlx::query(INSERT_CHAIN)
        .bind(new.id)
        .bind(scope.team().as_uuid())
        .bind(new.workspace_id.as_uuid())
        .bind(new.title.trim())
        .bind(&new.sources)
        .bind(steps_json(&new.steps)?)
        .fetch_one(scope.conn())
        .await?;
    map_chain(&row)
}

/// One plan.
///
/// # Errors
///
/// [`DbError::NotFound`] when this tenant has no such plan; otherwise the database's.
pub async fn get(scope: &mut TeamScope<'_>, id: Uuid) -> Result<LabChain> {
    let row = sqlx::query(SELECT_CHAIN)
        .bind(id)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    map_chain(&row)
}

/// One plan, locked to the end of the transaction, so two workers cannot both start its next step.
///
/// # Errors
///
/// [`DbError::NotFound`] when this tenant has no such plan; otherwise the database's.
pub async fn lock(scope: &mut TeamScope<'_>, id: Uuid) -> Result<LabChain> {
    let row = sqlx::query(LOCK_CHAIN)
        .bind(id)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    map_chain(&row)
}

/// A workspace's latest plans, newest first, at most [`MAX_LIST`].
///
/// # Errors
///
/// The database's.
pub async fn list(
    scope: &mut TeamScope<'_>,
    workspace: WorkspaceId,
    limit: u32,
) -> Result<Vec<LabChain>> {
    let rows = sqlx::query(SELECT_CHAINS)
        .bind(workspace.as_uuid())
        .bind(i64::from(limit.clamp(1, MAX_LIST)))
        .fetch_all(scope.conn())
        .await?;
    rows.iter().map(map_chain).collect()
}

/// Write a plan's state: its status, steps, failure and post.
///
/// # Errors
///
/// [`DbError::NotFound`] when this tenant has no such plan; otherwise the database's.
pub async fn save(scope: &mut TeamScope<'_>, chain: &LabChain) -> Result<LabChain> {
    let row = sqlx::query(SAVE_CHAIN)
        .bind(chain.id)
        .bind(chain.status.as_str())
        .bind(steps_json(&chain.steps)?)
        .bind(chain.failed_step)
        .bind(chain.error.as_deref())
        .bind(chain.post_id)
        .bind(chain.finished_at)
        .fetch_optional(scope.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    map_chain(&row)
}

#[cfg(test)]
mod tests {
    use looptake_core::chain::{Output, RunTemplate, StepState, Work};
    use serde_json::json;

    use super::*;

    const MIGRATION: &str = include_str!("../migrations/0112_lab_chains.sql");

    fn step(state: StepState, error: Option<&str>) -> Step {
        Step {
            title: "Video".to_owned(),
            from: Vec::new(),
            slots: Vec::new(),
            output: Output::Video,
            seconds: Some(5),
            estimate_usd: 0.2,
            work: Work::Run(RunTemplate {
                kind: looptake_core::LabKind::Video,
                prompt: "A bottle.".to_owned(),
                draft: true,
                params: json!({}),
                model: "m".to_owned(),
                tier: "480p".to_owned(),
                seed: None,
                item_params: json!({}),
                quote_micros: 10,
                reserved_micros: 15,
            }),
            state,
            run_id: None,
            item_id: None,
            post_id: None,
            result: None,
            error: error.map(str::to_owned),
        }
    }

    #[test]
    fn the_table_is_tenant_isolated_granted_and_bounded() {
        for line in [
            "select looptake_enable_tenant_rls('lab_chains');",
            "grant select, insert, update, delete on lab_chains to looptake_app;",
            "status in ('running', 'succeeded', 'failed')",
            "jsonb_array_length(steps) between 1 and 8",
            "lab_chains_workspace_idx on lab_chains (workspace_id, created_at desc, id desc)",
        ] {
            assert!(MIGRATION.contains(line), "{line}");
        }
        for status in ChainStatus::ALL {
            assert!(MIGRATION.contains(&format!("'{}'", status.as_str())));
        }
        assert!(
            MIGRATION
                .trim_end()
                .ends_with("select looptake_assert_rls_complete();")
        );
        assert!(MIGRATION.contains(&format!(
            "between 1 and {}",
            looptake_core::chain::MAX_STEPS
        )));
    }

    #[test]
    fn the_statements_bind_what_they_name() {
        let source = include_str!("lab_chains.rs");
        for (name, sql) in [
            ("INSERT_CHAIN", INSERT_CHAIN),
            ("SAVE_CHAIN", SAVE_CHAIN),
            ("SELECT_CHAINS", SELECT_CHAINS),
        ] {
            crate::bind_audit::assert_agree(source, name, sql);
        }
    }

    #[test]
    fn settle_follows_the_steps_and_names_the_failed_one() {
        let now = DateTime::<Utc>::UNIX_EPOCH;
        let mut chain = LabChain::from_new(
            &NewLabChain {
                id: Uuid::nil(),
                workspace_id: WorkspaceId::from_uuid(Uuid::nil()),
                title: " Bottle ad ".to_owned(),
                sources: json!([]),
                steps: vec![
                    step(StepState::Succeeded, None),
                    step(StepState::Running, None),
                ],
            },
            now,
        );
        assert_eq!(chain.title, "Bottle ad");
        chain.settle(now);
        assert_eq!(chain.status, ChainStatus::Running);
        assert_eq!(chain.finished_at, None);

        chain.steps[1] = step(StepState::Failed, Some("the provider refused the prompt."));
        chain.settle(now);
        assert_eq!(chain.status, ChainStatus::Failed);
        assert_eq!(chain.failed_step, Some(2));
        assert_eq!(
            chain.error.as_deref(),
            Some("Step 2 failed: the provider refused the prompt.")
        );
        assert_eq!(chain.finished_at, Some(now));
    }
}
