//! The takes of the paid stages: which to start, which are chosen, and what a stage will cost.
//!
//! Each frame, shot, line and the music bed is an owner. Running a paid stage queues a take for
//! every owner that has no current one: a take is current while its prompt, model and settings
//! are what the owner asks for now, so an edited prompt or a new first frame makes a new take and
//! an unchanged owner makes none.

use uuid::Uuid;

use super::script::Line;
use super::sound::{Music, Sound};
use super::storyboard::Shot;
use super::take::{Purpose, Take, TakeSpec, price};
use super::{Production, ProductionError, Stage};
use crate::chain::StepState;

/// What the music bed is asked for when the Director wrote nothing.
fn music_prompt(production: &Production) -> String {
    let story = production
        .script
        .as_ref()
        .map_or(production.brief.idea.as_str(), |script| {
            script.logline.as_str()
        });
    format!(
        "An instrumental score for a {}: {}. No vocals.",
        production
            .template()
            .map_or("short film", |template| template.name.as_str())
            .to_lowercase(),
        story.trim().trim_end_matches('.')
    )
}

/// Where the takes of one purpose are.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Progress {
    /// Owners with a chosen take that succeeded.
    pub done: usize,
    /// Owners with a take still waiting or running.
    pub open: usize,
    /// Owners whose takes all failed: their number (the first is 1) and the last error.
    pub failed: Vec<(usize, String)>,
}

impl Progress {
    /// Nothing is still running.
    #[must_use]
    pub fn settled(&self) -> bool {
        self.open == 0
    }
}

impl Production {
    fn look(&self) -> String {
        self.settings
            .look
            .as_deref()
            .map_or_else(String::new, |look| format!("\nLook: {}", look.trim()))
    }

    fn cast_pictures(&self, ids: &[Uuid]) -> Vec<String> {
        ids.iter()
            .filter_map(|id| super::cast::member(&self.cast, *id))
            .filter_map(|member| member.image_url.clone())
            .collect()
    }

    fn aspect(&self) -> String {
        self.settings.aspect.as_str().to_owned()
    }

    /// The take that makes a shot's first frame.
    #[must_use]
    pub fn frame_spec(&self, shot: &Shot) -> TakeSpec {
        let mut spec = TakeSpec::new(
            Purpose::Frame,
            &shot.image_model,
            format!("{}{}", shot.frame_prompt.trim(), self.look()),
        );
        spec.aspect = Some(self.aspect());
        spec.references = self.cast_pictures(&shot.cast);
        spec.draft = self.settings.draft;
        spec
    }

    /// The take that makes a shot's video from its chosen first frame.
    #[must_use]
    pub fn video_spec(&self, shot: &Shot) -> TakeSpec {
        let mut spec = TakeSpec::new(
            Purpose::Video,
            &shot.video_model,
            format!("{}{}", shot.video_prompt.trim(), self.look()),
        );
        spec.aspect = Some(self.aspect());
        spec.seconds = Some(shot.seconds);
        spec.first_frame = shot
            .frame
            .and_then(|id| self.take(id))
            .and_then(Take::url)
            .map(str::to_owned);
        spec.references = self.cast_pictures(&shot.cast);
        spec.draft = self.settings.draft;
        spec
    }

    /// The take that says a line.
    #[must_use]
    pub fn voice_spec(&self, sound: &Sound, line: &Line) -> TakeSpec {
        let mut spec = TakeSpec::new(Purpose::Voice, &sound.voice_model, line.text.trim());
        spec.voice = sound.voice_of(line.speaker).map(str::to_owned);
        spec.instructions.clone_from(&line.direction);
        spec
    }

    /// The take that makes the music bed.
    #[must_use]
    pub fn music_spec(&self, music: &Music) -> TakeSpec {
        let mut spec = TakeSpec::new(Purpose::Music, &music.model, music.prompt.trim());
        spec.seconds = Some(self.settings.seconds);
        spec
    }

    /// The sound a new sound stage starts from: the template's speech and music models, each
    /// cast member's voice, and a music bed when the production has music.
    #[must_use]
    pub fn default_sound(&self) -> Sound {
        let mut sound = Sound {
            voice_model: self.settings.models.speech.clone(),
            ..Sound::default()
        };
        for member in &self.cast {
            if let Some(voice) = &member.voice {
                sound
                    .voices
                    .insert(member.element.to_string(), voice.clone());
            }
        }
        if self.settings.music {
            sound.music = Some(Music {
                model: self.settings.models.music.clone(),
                prompt: music_prompt(self),
                take: None,
            });
        }
        sound
    }

    /// The take that draws a new cast member's reference sheet.
    #[must_use]
    pub fn sheet_spec(&self, prompt: &str) -> TakeSpec {
        let mut spec = TakeSpec::new(Purpose::Sheet, &self.settings.models.image, prompt);
        spec.aspect = Some(super::Aspect::R16x9.as_str().to_owned());
        spec.draft = self.settings.draft;
        spec
    }

    /// Every owner of `purpose` and the take it asks for now, in order.
    #[must_use]
    pub fn wanted(&self, purpose: Purpose) -> Vec<(Uuid, TakeSpec)> {
        match purpose {
            Purpose::Sheet => self
                .cast
                .iter()
                .filter_map(|member| {
                    let prompt = member.sheet.as_deref()?;
                    Some((member.element, self.sheet_spec(prompt)))
                })
                .collect(),
            Purpose::Frame | Purpose::Video => self
                .storyboard
                .iter()
                .flat_map(|board| &board.shots)
                .map(|shot| {
                    let spec = if purpose == Purpose::Frame {
                        self.frame_spec(shot)
                    } else {
                        self.video_spec(shot)
                    };
                    (shot.id, spec)
                })
                .collect(),
            Purpose::Voice => match (&self.script, &self.sound) {
                (Some(script), Some(sound)) => script
                    .lines()
                    .map(|(_, line)| (line.id, self.voice_spec(sound, line)))
                    .collect(),
                _ => Vec::new(),
            },
            Purpose::Music => self
                .sound
                .as_ref()
                .and_then(|sound| sound.music.as_ref())
                .map_or_else(Vec::new, |music| vec![(self.id, self.music_spec(music))]),
        }
    }

    fn is_current(take: &Take, spec: &TakeSpec) -> bool {
        price(spec).is_ok_and(|(run, _)| {
            run.model == take.run.model
                && run.prompt == take.run.prompt
                && run.params == take.run.params
                && run.item_params == take.run.item_params
        })
    }

    /// Queue a take for every owner of `purpose` with no current take that is open or made.
    /// Returns how many were queued.
    ///
    /// # Errors
    ///
    /// [`ProductionError::Take`] when an owner's take cannot be priced; nothing is queued then.
    pub fn queue(
        &mut self,
        purpose: Purpose,
        mint: &dyn Fn() -> Uuid,
    ) -> Result<usize, ProductionError> {
        let mut made = Vec::new();
        for (owner, spec) in self.wanted(purpose) {
            let has_current = self.takes.iter().any(|take| {
                take.owner == owner
                    && take.purpose == purpose
                    && matches!(
                        take.state,
                        StepState::Waiting | StepState::Running | StepState::Succeeded
                    )
                    && Self::is_current(take, &spec)
            });
            if !has_current {
                made.push(Take::new(mint(), owner, &spec)?);
            }
        }
        let count = made.len();
        self.takes.extend(made);
        Ok(count)
    }

    fn chosen(&self, purpose: Purpose, owner: Uuid) -> Option<Uuid> {
        match purpose {
            Purpose::Sheet => {
                let picture = super::cast::member(&self.cast, owner)?
                    .image_url
                    .as_deref()?;
                self.takes
                    .iter()
                    .find(|take| take.owner == owner && take.url() == Some(picture))
                    .map(|take| take.id)
            }
            Purpose::Frame => self.storyboard.as_ref()?.shot(owner)?.frame,
            Purpose::Video => self.storyboard.as_ref()?.shot(owner)?.take,
            Purpose::Voice => self.sound.as_ref()?.lines.get(&owner).copied(),
            Purpose::Music => self.sound.as_ref()?.music.as_ref()?.take,
        }
    }

    fn set_chosen(&mut self, purpose: Purpose, owner: Uuid, take: Uuid) -> bool {
        match purpose {
            Purpose::Sheet => {
                let url = self.take(take).and_then(Take::url).map(str::to_owned);
                match self.cast.iter_mut().find(|member| member.element == owner) {
                    Some(member) if url.is_some() => {
                        member.image_url = url;
                        true
                    }
                    _ => false,
                }
            }
            Purpose::Frame | Purpose::Video => {
                let Some(shot) = self
                    .storyboard
                    .as_mut()
                    .and_then(|board| board.shot_mut(owner))
                else {
                    return false;
                };
                if purpose == Purpose::Frame {
                    shot.frame = Some(take);
                } else {
                    shot.take = Some(take);
                }
                true
            }
            Purpose::Voice => self.sound.as_mut().is_some_and(|sound| {
                sound.lines.insert(owner, take);
                true
            }),
            Purpose::Music => self
                .sound
                .as_mut()
                .and_then(|sound| sound.music.as_mut())
                .is_some_and(|music| {
                    music.take = Some(take);
                    true
                }),
        }
    }

    /// For every owner of `purpose`, choose its newest current take that succeeded, unless a
    /// person picked one that still stands.
    pub fn choose(&mut self, purpose: Purpose) {
        for (owner, spec) in self.wanted(purpose) {
            if self
                .chosen(purpose, owner)
                .and_then(|id| self.take(id))
                .is_some_and(|take| {
                    take.state == StepState::Succeeded && Self::is_current(take, &spec)
                })
            {
                continue;
            }
            let newest = self
                .takes
                .iter()
                .rev()
                .filter(|take| take.owner == owner && take.purpose == purpose)
                .filter(|take| take.state == StepState::Succeeded)
                .find(|take| Self::is_current(take, &spec))
                .map(|take| take.id);
            if let Some(id) = newest {
                self.set_chosen(purpose, owner, id);
            }
        }
    }

    /// Where the takes of `purpose` are.
    #[must_use]
    pub fn progress(&self, purpose: Purpose) -> Progress {
        let mut progress = Progress::default();
        for (number, (owner, _)) in self.wanted(purpose).into_iter().enumerate() {
            let chosen = self
                .chosen(purpose, owner)
                .and_then(|id| self.take(id))
                .filter(|take| take.state == StepState::Succeeded);
            let mine = || {
                self.takes
                    .iter()
                    .filter(move |take| take.owner == owner && take.purpose == purpose)
            };
            if mine().any(Take::is_open) {
                progress.open += 1;
            } else if chosen.is_some() {
                progress.done += 1;
            } else {
                let error = mine()
                    .next_back()
                    .and_then(|take| take.error.clone())
                    .unwrap_or_else(|| "No take was made.".to_owned());
                progress.failed.push((number + 1, error));
            }
        }
        progress
    }

    /// Pick a take that succeeded for its owner. Later stages that used the old one go stale.
    ///
    /// # Errors
    ///
    /// [`ProductionError::UnknownId`] or [`ProductionError::NotReady`].
    pub fn pick(&mut self, take: Uuid) -> Result<(), ProductionError> {
        let found = self.take(take).ok_or(ProductionError::UnknownId)?;
        if found.state != StepState::Succeeded {
            return Err(ProductionError::NotReady);
        }
        let (purpose, owner) = (found.purpose, found.owner);
        if !self.set_chosen(purpose, owner, take) {
            return Err(ProductionError::UnknownId);
        }
        self.stages.mark_stale_from(match purpose {
            Purpose::Sheet => Stage::Storyboard,
            Purpose::Frame => Stage::Shots,
            Purpose::Video | Purpose::Voice | Purpose::Music => Stage::Edit,
        });
        Ok(())
    }

    /// Queue one more take for a shot (its frame or its video), a line or the music, with a new
    /// prompt when one is given. Returns the take's id.
    ///
    /// # Errors
    ///
    /// [`ProductionError::UnknownId`] for an owner the production does not have, and
    /// [`ProductionError::Take`] when the take cannot be priced.
    pub fn retake(
        &mut self,
        owner: Uuid,
        purpose: Purpose,
        prompt: Option<String>,
        mint: &dyn Fn() -> Uuid,
    ) -> Result<Uuid, ProductionError> {
        let prompt = prompt
            .map(|text| text.trim().to_owned())
            .filter(|text| !text.is_empty());
        if let Some(text) = prompt {
            match purpose {
                Purpose::Frame | Purpose::Video => {
                    let shot = self
                        .storyboard
                        .as_mut()
                        .and_then(|board| board.shot_mut(owner))
                        .ok_or(ProductionError::UnknownId)?;
                    if purpose == Purpose::Frame {
                        shot.frame_prompt = text;
                    } else {
                        shot.video_prompt = text;
                    }
                }
                Purpose::Music => {
                    let music = self
                        .sound
                        .as_mut()
                        .and_then(|sound| sound.music.as_mut())
                        .ok_or(ProductionError::UnknownId)?;
                    music.prompt = text;
                }
                Purpose::Sheet => {
                    let member = self
                        .cast
                        .iter_mut()
                        .find(|member| member.element == owner && member.sheet.is_some())
                        .ok_or(ProductionError::UnknownId)?;
                    member.sheet = Some(text);
                }
                // A line's words are the script's: edit the script to change them.
                Purpose::Voice => {}
            }
        }
        let spec = self
            .wanted(purpose)
            .into_iter()
            .find(|(id, _)| *id == owner)
            .map(|(_, spec)| spec)
            .ok_or(ProductionError::UnknownId)?;
        let take = Take::new(mint(), owner, &spec)?;
        let id = take.id;
        self.takes.push(take);
        Ok(id)
    }

    /// Drop takes whose shot, line or bed is gone, unless they are still running.
    pub fn prune_takes(&mut self) {
        let owners: std::collections::BTreeSet<Uuid> = [
            Purpose::Sheet,
            Purpose::Frame,
            Purpose::Video,
            Purpose::Voice,
            Purpose::Music,
        ]
        .into_iter()
        .flat_map(|purpose| self.wanted(purpose).into_iter().map(|(owner, _)| owner))
        .collect();
        self.takes
            .retain(|take| take.state == StepState::Running || owners.contains(&take.owner));
    }

    /// What a paid stage will cost to run now, in USD: the takes it would queue. Before the shots
    /// or lines exist, an estimate from the template and the target length.
    #[must_use]
    pub fn estimate_usd(&self, stage: Stage) -> f64 {
        let purposes: &[Purpose] = match stage {
            Stage::Cast => &[Purpose::Sheet],
            Stage::Storyboard => &[Purpose::Frame],
            Stage::Shots => &[Purpose::Video],
            Stage::Sound => &[Purpose::Voice, Purpose::Music],
            _ => return 0.0,
        };
        let mut usd = 0.0;
        for purpose in purposes {
            let wanted = self.wanted(*purpose);
            if wanted.is_empty() {
                usd += self.rough_usd(*purpose);
                continue;
            }
            for (owner, spec) in wanted {
                let made = self.takes.iter().any(|take| {
                    take.owner == owner
                        && take.purpose == *purpose
                        && take.state != StepState::Failed
                        && Self::is_current(take, &spec)
                });
                if !made {
                    usd += price(&spec).map_or(0.0, |(_, usd)| usd);
                }
            }
        }
        (usd * 1_000_000.0).round() / 1_000_000.0 + 0.0
    }

    /// A take's price times how many the template and the length suggest.
    fn rough_usd(&self, purpose: Purpose) -> f64 {
        let Ok(template) = self.template() else {
            return 0.0;
        };
        let shot = (template.shot_seconds.min + template.shot_seconds.max)
            .div_ceil(2)
            .max(1);
        let shots = self.settings.seconds.div_ceil(shot);
        let models = &self.settings.models;
        let (model, count, seconds, prompt) = match purpose {
            Purpose::Frame => (&models.image, shots, None, "x".to_owned()),
            Purpose::Video => (&models.video, shots, Some(shot), "x".to_owned()),
            Purpose::Voice => (
                &models.speech,
                1,
                None,
                "x".repeat(
                    (self.settings.seconds * super::take::CHARS_PER_SECOND * 2 / 3) as usize,
                ),
            ),
            Purpose::Music if self.settings.music => (
                &models.music,
                1,
                Some(self.settings.seconds),
                "x".to_owned(),
            ),
            Purpose::Sheet | Purpose::Music => return 0.0,
        };
        let mut spec = TakeSpec::new(purpose, model, prompt);
        spec.seconds = seconds;
        spec.draft = self.settings.draft;
        price(&spec).map_or(0.0, |(_, usd)| usd * f64::from(count))
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;
    use crate::chain::StepResult;
    use crate::production::fixtures::production;
    use crate::production::script::{Scene, Script};
    use crate::production::storyboard::Storyboard;

    fn mint() -> impl Fn() -> Uuid {
        let next = std::cell::Cell::new(0x1000_u128);
        move || {
            next.set(next.get() + 1);
            Uuid::from_u128(next.get())
        }
    }

    fn shot(id: u128) -> Shot {
        Shot {
            id: Uuid::from_u128(id),
            scene: Uuid::from_u128(1),
            description: "Mira opens the dryer.".to_owned(),
            camera: Some("push-in".to_owned()),
            seconds: 4,
            cast: vec![Uuid::from_u128(9)],
            lines: Vec::new(),
            frame_prompt: "A nurse at an open dryer, night.".to_owned(),
            video_prompt: "She pulls out a folded note. Slow push in.".to_owned(),
            image_model: "google/gemini-nano-banana-2.1".to_owned(),
            video_model: "kwaivgi/kling-v3.0-std".to_owned(),
            frame: None,
            take: None,
        }
    }

    fn boarded() -> Production {
        let mut made = production();
        made.script = Some(Script {
            logline: "A nurse finds a note.".to_owned(),
            scenes: vec![Scene {
                id: Uuid::from_u128(1),
                heading: "Night. A laundromat.".to_owned(),
                summary: "She finds it.".to_owned(),
                beats: Vec::new(),
                lines: Vec::new(),
            }],
        });
        made.storyboard = Some(Storyboard {
            shots: vec![shot(0x10), shot(0x11)],
        });
        made
    }

    fn succeed(made: &mut Production, id: Uuid, url: &str) {
        let take = made
            .takes
            .iter_mut()
            .find(|take| take.id == id)
            .expect("the take");
        take.state = StepState::Succeeded;
        take.result = Some(StepResult {
            url: url.to_owned(),
            kind: take.purpose.output(),
            seconds: Some(4.0),
        });
    }

    #[test]
    fn running_a_stage_twice_queues_only_what_changed() {
        let mut made = boarded();
        let mint = mint();
        assert_eq!(made.queue(Purpose::Frame, &mint), Ok(2));
        assert_eq!(made.queue(Purpose::Frame, &mint), Ok(0), "both are open");
        assert_eq!(made.progress(Purpose::Frame).open, 2);
        let first = made.takes[0].id;
        assert!(
            made.takes[0]
                .run
                .prompt
                .ends_with("Look: Fluorescent night light, green tint.")
        );
        succeed(&mut made, first, "https://cdn/f1.png");
        made.takes[1].state = StepState::Failed;
        made.takes[1].error = Some("Refused.".to_owned());
        made.choose(Purpose::Frame);
        assert_eq!(
            made.progress(Purpose::Frame),
            Progress {
                done: 1,
                open: 0,
                failed: vec![(2, "Refused.".to_owned())],
            }
        );
        // The failed shot gets a new take; the made one does not.
        assert_eq!(made.queue(Purpose::Frame, &mint), Ok(1));
        // An edited prompt is a new take.
        made.storyboard.as_mut().expect("board").shots[0].frame_prompt = "Closer.".to_owned();
        assert_eq!(made.queue(Purpose::Frame, &mint), Ok(1));
    }

    #[test]
    fn a_shot_video_starts_from_its_chosen_frame() {
        let mut made = boarded();
        let mint = mint();
        made.queue(Purpose::Frame, &mint).expect("queued");
        let ids: Vec<Uuid> = made.takes.iter().map(|take| take.id).collect();
        succeed(&mut made, ids[0], "https://cdn/f1.png");
        succeed(&mut made, ids[1], "https://cdn/f2.png");
        made.choose(Purpose::Frame);
        made.queue(Purpose::Video, &mint).expect("queued");
        let video = made
            .takes
            .iter()
            .find(|take| take.purpose == Purpose::Video)
            .expect("a video take");
        assert_eq!(video.run.params["firstFrame"], json!("https://cdn/f1.png"));
        assert_eq!(video.owner, Uuid::from_u128(0x10));
    }

    #[test]
    fn picking_a_frame_marks_the_shots_stale_and_a_retake_adds_a_take() {
        let mut made = boarded();
        let mint = mint();
        made.queue(Purpose::Frame, &mint).expect("queued");
        let first = made.takes[0].id;
        succeed(&mut made, first, "https://cdn/f1.png");
        made.stages.run(Stage::Script, None).expect("runs");
        for stage in [Stage::Script, Stage::Cast, Stage::Storyboard, Stage::Shots] {
            made.stages.begin(stage).expect("begins");
            made.stages.finish(stage).expect("finishes");
            if made.stages.get(stage).status == crate::production::Status::Approval {
                made.stages.approve(stage).expect("approves");
            }
        }
        assert_eq!(
            made.stages.get(Stage::Shots).status,
            crate::production::Status::Done
        );
        made.pick(first).expect("picked");
        assert_eq!(
            made.stages.get(Stage::Shots).status,
            crate::production::Status::Stale
        );
        assert_eq!(made.pick(made.takes[1].id), Err(ProductionError::NotReady));
        let again = made
            .retake(
                Uuid::from_u128(0x10),
                Purpose::Frame,
                Some("Wider.".to_owned()),
                &mint,
            )
            .expect("a retake");
        assert_eq!(
            made.take(again)
                .map(|take| take.run.prompt.starts_with("Wider.")),
            Some(true)
        );
        assert_eq!(
            made.retake(Uuid::from_u128(0x99), Purpose::Frame, None, &mint),
            Err(ProductionError::UnknownId)
        );
    }

    #[test]
    fn a_paid_stage_has_an_estimate_before_its_shots_exist() {
        let made = production();
        assert!(made.estimate_usd(Stage::Storyboard) > 0.0);
        assert!(made.estimate_usd(Stage::Shots) > made.estimate_usd(Stage::Storyboard));
        assert!(made.estimate_usd(Stage::Sound) > 0.0);
        assert!(made.estimate_usd(Stage::Edit).abs() < f64::EPSILON);
    }
}
