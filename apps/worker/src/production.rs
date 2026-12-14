//! Productions in the worker: the walk both stores run under a production's lock. It settles the
//! running takes from their Lab items and starts the waiting ones, each as a Lab run through
//! [`crate::chain::RunWrites`], so a take holds, bills and refunds exactly as a run does. The
//! stage work is [`crate::jobs::production`]; the rules are [`looptake_core::production`].

use looptake_core::chain::StepState;
use looptake_core::production::Production;
use looptake_db::lab::LabItem;
use uuid::Uuid;

use crate::chain::{RunWrites, item_state, run_rows};
use crate::error::WorkerResult;

/// Settle every running take from its item and start every waiting take. Returns how many
/// started. A take the balance cannot hold fails with nothing written.
///
/// # Errors
///
/// The store's, from `writes`.
pub async fn move_takes(
    production: &mut Production,
    items: &[LabItem],
    mint: &(dyn Fn() -> Uuid + Send + Sync),
    writes: &mut dyn RunWrites,
) -> WorkerResult<usize> {
    looptake_core::production::take::settle(&mut production.takes, |id| item_state(items, id));
    let workspace = production.workspace_id;
    let mut started = 0;
    for take in &mut production.takes {
        if take.state != StepState::Waiting {
            continue;
        }
        let rows = run_rows(workspace, &take.run, take.run.params.clone(), mint);
        if writes.start(&rows).await? {
            take.state = StepState::Running;
            take.run_id = Some(rows.run.id);
            take.item_id = Some(rows.item.id);
            started += 1;
        } else {
            take.state = StepState::Failed;
            take.error = Some("There is not enough balance left to start this take.".to_owned());
        }
    }
    Ok(started)
}

/// The Lab items of a production's running takes.
#[must_use]
pub fn running_items(production: &Production) -> Vec<Uuid> {
    production
        .takes
        .iter()
        .filter(|take| take.state == StepState::Running)
        .filter_map(|take| take.item_id)
        .collect()
}
