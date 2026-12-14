//! The stages of a production and the rules that move them.
//!
//! A production has the ten stages of [`Stage::ALL`], in that order. One stage at a time is queued
//! or running. A stage can run only when every stage before it is done. When a stage finishes, its
//! gate decides what happens next: `auto` marks it done and queues the next stage, `approve` waits
//! for a person. Running a stage again (a revision) marks every later stage that already ran
//! `stale`: its output is still there, but it no longer follows from what came before.

use serde::{Deserialize, Serialize};

/// One stage of a production.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stage {
    /// The idea, the template and the settings. Done when the production is created.
    Brief,
    /// Scenes, beats, dialogue and voice-over.
    Script,
    /// Who and what appears: Elements with their reference pictures and voices.
    Cast,
    /// Shots per scene, each with a first frame.
    Storyboard,
    /// A video take for each shot, from its first frame.
    Shots,
    /// Voice-over takes with word timings, music and sound effects.
    Sound,
    /// The timeline: shots trimmed and joined, captions, titles and the audio tracks.
    Edit,
    /// The timeline rendered to a video.
    Render,
    /// The quality checks on the render.
    Review,
    /// A post through `ViceVox`.
    Publish,
}

impl Stage {
    /// Every stage, in order.
    pub const ALL: [Self; 10] = [
        Self::Brief,
        Self::Script,
        Self::Cast,
        Self::Storyboard,
        Self::Shots,
        Self::Sound,
        Self::Edit,
        Self::Render,
        Self::Review,
        Self::Publish,
    ];

    /// The wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Brief => "brief",
            Self::Script => "script",
            Self::Cast => "cast",
            Self::Storyboard => "storyboard",
            Self::Shots => "shots",
            Self::Sound => "sound",
            Self::Edit => "edit",
            Self::Render => "render",
            Self::Review => "review",
            Self::Publish => "publish",
        }
    }

    /// Position in [`Self::ALL`].
    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }

    /// The stage after this one.
    #[must_use]
    pub fn next(self) -> Option<Self> {
        Self::ALL.get(self.index() + 1).copied()
    }

    /// Whether the stage spends money on models: it starts Lab takes.
    #[must_use]
    pub const fn is_paid(self) -> bool {
        matches!(
            self,
            Self::Cast | Self::Storyboard | Self::Shots | Self::Sound
        )
    }
}

/// A string that is not a stage.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("`{0}` is not a stage")]
pub struct UnknownStage(pub String);

impl std::str::FromStr for Stage {
    type Err = UnknownStage;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|stage| stage.as_str() == value)
            .ok_or_else(|| UnknownStage(value.to_owned()))
    }
}

/// Where one stage is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// Not run yet.
    Waiting,
    /// Asked to run; the worker has not picked it up.
    Queued,
    Running,
    /// Finished, and waits for a person to approve it.
    Approval,
    Done,
    Failed,
    /// It ran, but an earlier stage ran again after it.
    Stale,
}

impl Status {
    /// The wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Approval => "approval",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Stale => "stale",
        }
    }

    /// Queued or running.
    #[must_use]
    pub const fn is_active(self) -> bool {
        matches!(self, Self::Queued | Self::Running)
    }
}

/// What happens when a stage finishes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Gate {
    /// Mark it done and go on to the next stage.
    #[default]
    Auto,
    /// Wait for a person to approve it.
    Approve,
}

/// One stage and where it is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StageState {
    pub stage: Stage,
    pub status: Status,
    pub gate: Gate,
    /// What the last run was asked to change: the revision notes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    /// Why the last run failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// How many times it ran.
    #[serde(default)]
    pub runs: u32,
}

/// Why a stage cannot move as asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum StageError {
    #[error("Another stage is running. Wait for it, or cancel it.")]
    Busy,
    #[error("An earlier stage is not done yet.")]
    NotReady,
    #[error("The brief is set when the production is made. Edit the production instead.")]
    Brief,
    #[error("This stage is not waiting for approval.")]
    NotWaitingForApproval,
    #[error("This stage is not running.")]
    NotRunning,
    #[error("Nothing is running.")]
    Idle,
}

/// Where a production is, from its stages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProductionStatus {
    /// Nothing is queued or running, and nothing waits for a person.
    Idle,
    Running,
    /// A stage waits for approval.
    Approval,
    Failed,
    /// Reviewed and ready to post.
    Done,
    Published,
}

impl ProductionStatus {
    pub const ALL: [Self; 6] = [
        Self::Idle,
        Self::Running,
        Self::Approval,
        Self::Failed,
        Self::Done,
        Self::Published,
    ];

    /// The wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Running => "running",
            Self::Approval => "approval",
            Self::Failed => "failed",
            Self::Done => "done",
            Self::Published => "published",
        }
    }
}

/// A string that is not a production status.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("`{0}` is not a production status")]
pub struct UnknownProductionStatus(pub String);

impl std::str::FromStr for ProductionStatus {
    type Err = UnknownProductionStatus;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|status| status.as_str() == value)
            .ok_or_else(|| UnknownProductionStatus(value.to_owned()))
    }
}

/// The ten stages, in order. The order is checked when it is read back, so a stored list with a
/// missing or extra stage is refused, not repaired.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(transparent)]
pub struct Stages(Vec<StageState>);

impl<'de> Deserialize<'de> for Stages {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let list = Vec::<StageState>::deserialize(deserializer)?;
        let in_order = list.len() == Stage::ALL.len()
            && list
                .iter()
                .zip(Stage::ALL)
                .all(|(state, stage)| state.stage == stage);
        if !in_order {
            return Err(serde::de::Error::custom(
                "a production has the ten stages, in order",
            ));
        }
        Ok(Self(list))
    }
}

impl Stages {
    /// A new production's stages: the brief done, the rest waiting, each with its gate.
    #[must_use]
    pub fn new(gate: impl Fn(Stage) -> Gate) -> Self {
        Self(
            Stage::ALL
                .into_iter()
                .map(|stage| StageState {
                    stage,
                    status: if stage == Stage::Brief {
                        Status::Done
                    } else {
                        Status::Waiting
                    },
                    gate: gate(stage),
                    notes: None,
                    error: None,
                    runs: 0,
                })
                .collect(),
        )
    }

    /// Every stage, in order.
    #[must_use]
    pub fn all(&self) -> &[StageState] {
        &self.0
    }

    #[must_use]
    pub fn get(&self, stage: Stage) -> &StageState {
        &self.0[stage.index()]
    }

    fn get_mut(&mut self, stage: Stage) -> &mut StageState {
        &mut self.0[stage.index()]
    }

    /// Set a stage's gate.
    pub fn set_gate(&mut self, stage: Stage, gate: Gate) {
        self.get_mut(stage).gate = gate;
    }

    /// The stage that is queued or running.
    #[must_use]
    pub fn active(&self) -> Option<&StageState> {
        self.0.iter().find(|state| state.status.is_active())
    }

    /// Ask a stage to run, the first time or again with `notes`. Every later stage that ran is
    /// marked stale.
    ///
    /// # Errors
    ///
    /// [`StageError::Busy`] while a stage is queued or running, [`StageError::NotReady`] unless
    /// every earlier stage is done, and [`StageError::Brief`] for the brief.
    pub fn run(&mut self, stage: Stage, notes: Option<String>) -> Result<(), StageError> {
        if stage == Stage::Brief {
            return Err(StageError::Brief);
        }
        if self.active().is_some() {
            return Err(StageError::Busy);
        }
        if self.0[..stage.index()]
            .iter()
            .any(|state| state.status != Status::Done)
        {
            return Err(StageError::NotReady);
        }
        let state = self.get_mut(stage);
        state.status = Status::Queued;
        state.notes = notes.filter(|notes| !notes.trim().is_empty());
        state.error = None;
        self.mark_stale_after(stage);
        Ok(())
    }

    /// Mark every stage after `stage` that ran as stale.
    pub fn mark_stale_after(&mut self, stage: Stage) {
        if let Some(next) = stage.next() {
            self.mark_stale_from(next);
        }
    }

    /// Mark `stage` and every stage after it that ran as stale.
    pub fn mark_stale_from(&mut self, stage: Stage) {
        for state in &mut self.0[stage.index()..] {
            if matches!(
                state.status,
                Status::Approval | Status::Done | Status::Failed
            ) {
                state.status = Status::Stale;
            }
        }
    }

    /// The worker picks up the queued stage.
    ///
    /// # Errors
    ///
    /// [`StageError::NotRunning`] unless the stage is queued.
    pub fn begin(&mut self, stage: Stage) -> Result<(), StageError> {
        let state = self.get_mut(stage);
        if state.status != Status::Queued {
            return Err(StageError::NotRunning);
        }
        state.status = Status::Running;
        state.runs = state.runs.saturating_add(1);
        Ok(())
    }

    /// A running stage finished. With an `auto` gate it is done and the next stage is queued;
    /// with `approve` it waits. Returns the stage queued next. Publish never queues itself: it
    /// needs the accounts and the time.
    ///
    /// # Errors
    ///
    /// [`StageError::NotRunning`] unless the stage is running.
    pub fn finish(&mut self, stage: Stage) -> Result<Option<Stage>, StageError> {
        let state = self.get_mut(stage);
        if state.status != Status::Running {
            return Err(StageError::NotRunning);
        }
        state.error = None;
        if state.gate == Gate::Approve {
            state.status = Status::Approval;
            return Ok(None);
        }
        state.status = Status::Done;
        Ok(self.queue_after(stage))
    }

    /// A person approves a stage that waits. Returns the stage queued next.
    ///
    /// # Errors
    ///
    /// [`StageError::NotWaitingForApproval`].
    pub fn approve(&mut self, stage: Stage) -> Result<Option<Stage>, StageError> {
        let state = self.get_mut(stage);
        if state.status != Status::Approval {
            return Err(StageError::NotWaitingForApproval);
        }
        state.status = Status::Done;
        Ok(self.queue_after(stage))
    }

    fn queue_after(&mut self, stage: Stage) -> Option<Stage> {
        let next = stage.next().filter(|next| *next != Stage::Publish)?;
        let state = self.get_mut(next);
        if matches!(state.status, Status::Waiting | Status::Stale) {
            state.status = Status::Queued;
            state.notes = None;
            Some(next)
        } else {
            None
        }
    }

    /// A queued or running stage failed.
    pub fn fail(&mut self, stage: Stage, error: impl Into<String>) {
        let state = self.get_mut(stage);
        if state.status.is_active() {
            state.status = Status::Failed;
            state.error = Some(error.into());
        }
    }

    /// Stop the stage that is queued or running. Returns it.
    ///
    /// # Errors
    ///
    /// [`StageError::Idle`] when nothing is.
    pub fn cancel(&mut self) -> Result<Stage, StageError> {
        let stage = self.active().ok_or(StageError::Idle)?.stage;
        self.fail(stage, "Cancelled.");
        Ok(stage)
    }

    /// Record a stage done outside the worker: a publish.
    pub fn complete(&mut self, stage: Stage) {
        let state = self.get_mut(stage);
        state.status = Status::Done;
        state.error = None;
        state.runs = state.runs.saturating_add(1);
    }

    /// Where the production is.
    #[must_use]
    pub fn status(&self) -> ProductionStatus {
        if self.active().is_some() {
            return ProductionStatus::Running;
        }
        if self.0.iter().any(|state| state.status == Status::Approval) {
            return ProductionStatus::Approval;
        }
        if self.0.iter().any(|state| state.status == Status::Failed) {
            return ProductionStatus::Failed;
        }
        if self.get(Stage::Publish).status == Status::Done {
            return ProductionStatus::Published;
        }
        if self.get(Stage::Review).status == Status::Done {
            return ProductionStatus::Done;
        }
        ProductionStatus::Idle
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn gates(stage: Stage) -> Gate {
        if matches!(stage, Stage::Script | Stage::Storyboard) {
            Gate::Approve
        } else {
            Gate::Auto
        }
    }

    fn statuses(stages: &Stages) -> Vec<Status> {
        stages.all().iter().map(|state| state.status).collect()
    }

    #[test]
    fn a_production_runs_stage_by_stage_and_stops_at_each_approval() {
        let mut stages = Stages::new(gates);
        assert_eq!(stages.status(), ProductionStatus::Idle);
        assert_eq!(
            stages.run(Stage::Storyboard, None),
            Err(StageError::NotReady)
        );
        stages.run(Stage::Script, None).expect("script runs");
        assert_eq!(stages.status(), ProductionStatus::Running);
        assert_eq!(stages.run(Stage::Cast, None), Err(StageError::Busy));
        stages.begin(Stage::Script).expect("begins");
        assert_eq!(stages.finish(Stage::Script), Ok(None));
        assert_eq!(stages.get(Stage::Script).status, Status::Approval);
        assert_eq!(stages.status(), ProductionStatus::Approval);

        assert_eq!(stages.approve(Stage::Script), Ok(Some(Stage::Cast)));
        stages.begin(Stage::Cast).expect("begins");
        // Cast is auto: storyboard is queued at once.
        assert_eq!(stages.finish(Stage::Cast), Ok(Some(Stage::Storyboard)));
        stages.begin(Stage::Storyboard).expect("begins");
        assert_eq!(stages.finish(Stage::Storyboard), Ok(None));
        assert_eq!(stages.approve(Stage::Storyboard), Ok(Some(Stage::Shots)));
        for stage in [Stage::Shots, Stage::Sound, Stage::Edit, Stage::Render] {
            stages.begin(stage).expect("begins");
            assert_eq!(stages.finish(stage), Ok(stage.next()));
        }
        stages.begin(Stage::Review).expect("begins");
        // Publish never queues itself.
        assert_eq!(stages.finish(Stage::Review), Ok(None));
        assert_eq!(stages.status(), ProductionStatus::Done);
        stages.run(Stage::Publish, None).expect("publish can run");
        stages.complete(Stage::Publish);
        assert_eq!(stages.status(), ProductionStatus::Published);
    }

    #[test]
    fn a_revision_marks_every_later_stage_that_ran_stale() {
        let mut stages = Stages::new(|_| Gate::Auto);
        stages.run(Stage::Script, None).expect("runs");
        for stage in [Stage::Script, Stage::Cast, Stage::Storyboard] {
            stages.begin(stage).expect("begins");
            stages.finish(stage).expect("finishes");
        }
        stages.fail(Stage::Shots, "The model refused the prompt.");
        assert_eq!(stages.status(), ProductionStatus::Failed);

        stages
            .run(Stage::Script, Some("Make the ending sadder.".to_owned()))
            .expect("a revision runs");
        assert_eq!(
            statuses(&stages),
            vec![
                Status::Done,
                Status::Queued,
                Status::Stale,
                Status::Stale,
                Status::Stale,
                Status::Waiting,
                Status::Waiting,
                Status::Waiting,
                Status::Waiting,
                Status::Waiting,
            ]
        );
        assert_eq!(
            stages.get(Stage::Script).notes.as_deref(),
            Some("Make the ending sadder.")
        );
        // A stale stage cannot run before the stages ahead of it are done again.
        assert_eq!(stages.cancel(), Ok(Stage::Script));
        assert_eq!(stages.run(Stage::Cast, None), Err(StageError::NotReady));
        stages.run(Stage::Script, None).expect("runs again");
        stages.begin(Stage::Script).expect("begins");
        // The next stale stage is queued again by an auto gate.
        assert_eq!(stages.finish(Stage::Script), Ok(Some(Stage::Cast)));
    }

    #[test]
    fn approve_and_finish_refuse_a_stage_in_the_wrong_state() {
        let mut stages = Stages::new(gates);
        assert_eq!(
            stages.approve(Stage::Script),
            Err(StageError::NotWaitingForApproval)
        );
        assert_eq!(stages.finish(Stage::Script), Err(StageError::NotRunning));
        assert_eq!(stages.begin(Stage::Script), Err(StageError::NotRunning));
        assert_eq!(stages.cancel(), Err(StageError::Idle));
        assert_eq!(stages.run(Stage::Brief, None), Err(StageError::Brief));
    }

    #[test]
    fn stages_read_back_only_in_order() {
        let stages = Stages::new(gates);
        let json = serde_json::to_value(&stages).expect("serialise");
        assert_eq!(json[1]["stage"], "script");
        assert_eq!(json[1]["gate"], "approve");
        let back: Stages = serde_json::from_value(json.clone()).expect("reads back");
        assert_eq!(back, stages);
        let mut shuffled = json;
        shuffled.as_array_mut().expect("array").swap(1, 2);
        assert!(serde_json::from_value::<Stages>(shuffled).is_err());
        assert_eq!("shots".parse::<Stage>(), Ok(Stage::Shots));
    }
}
