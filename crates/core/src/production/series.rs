//! Series: productions that share a bible, so every episode knows the cast, the tone and what
//! happened before.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// The most running jokes, rules or episode notes a bible keeps.
pub const MAX_NOTES: usize = 40;

/// The longest premise or tone, in characters.
pub const MAX_BIBLE_CHARS: usize = 2_000;

/// What every episode of a series is written from.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bible {
    /// What the series is about.
    pub premise: String,
    /// How it feels: genre, humour, pace.
    #[serde(default)]
    pub tone: String,
    /// The recurring cast, as Element ids.
    #[serde(default)]
    pub cast: Vec<Uuid>,
    #[serde(default)]
    pub running_jokes: Vec<String>,
    /// Facts the story must keep: "Mira never takes off her scarf."
    #[serde(default)]
    pub rules: Vec<String>,
    /// What happened in each finished episode, in order.
    #[serde(default)]
    pub episodes: Vec<EpisodeNote>,
}

/// One finished episode, as the next one reads it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EpisodeNote {
    pub production: Uuid,
    pub number: u32,
    pub title: String,
    /// What happened, in a few sentences.
    pub summary: String,
}

/// Why a bible cannot be kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum BibleError {
    #[error("The premise is empty, or the premise or tone is longer than 2,000 characters.")]
    Premise,
    #[error("A bible keeps at most 40 running jokes, 40 rules and 12 cast members.")]
    TooMany,
}

impl Bible {
    /// Check the bible's limits.
    ///
    /// # Errors
    ///
    /// [`BibleError`].
    pub fn check(&self) -> Result<(), BibleError> {
        if self.premise.trim().is_empty()
            || self.premise.chars().count() > MAX_BIBLE_CHARS
            || self.tone.chars().count() > MAX_BIBLE_CHARS
        {
            return Err(BibleError::Premise);
        }
        if self.running_jokes.len() > MAX_NOTES
            || self.rules.len() > MAX_NOTES
            || self.cast.len() > super::cast::MAX_CAST
        {
            return Err(BibleError::TooMany);
        }
        Ok(())
    }

    /// Record a finished episode, replacing an earlier note for the same production. The oldest
    /// notes go first past [`MAX_NOTES`].
    pub fn remember(&mut self, note: EpisodeNote) {
        self.episodes
            .retain(|known| known.production != note.production);
        self.episodes.push(note);
        self.episodes.sort_by_key(|known| known.number);
        let extra = self.episodes.len().saturating_sub(MAX_NOTES);
        self.episodes.drain(..extra);
    }

    /// The next episode's number.
    #[must_use]
    pub fn next_episode(&self) -> u32 {
        self.episodes
            .iter()
            .map(|note| note.number)
            .max()
            .unwrap_or(0)
            .saturating_add(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remember_replaces_an_episode_and_keeps_them_in_order() {
        let mut bible = Bible {
            premise: "Two rival laundromats on one street.".to_owned(),
            ..Bible::default()
        };
        assert_eq!(bible.check(), Ok(()));
        let note = |production: u128, number: u32, summary: &str| EpisodeNote {
            production: Uuid::from_u128(production),
            number,
            title: format!("Episode {number}"),
            summary: summary.to_owned(),
        };
        bible.remember(note(2, 2, "The dryer war starts."));
        bible.remember(note(1, 1, "Mira opens the shop."));
        bible.remember(note(2, 2, "The dryer war starts at midnight."));
        assert_eq!(bible.episodes.len(), 2);
        assert_eq!(bible.episodes[0].number, 1);
        assert_eq!(
            bible.episodes[1].summary,
            "The dryer war starts at midnight."
        );
        assert_eq!(bible.next_episode(), 3);
        assert_eq!(Bible::default().check(), Err(BibleError::Premise));
    }
}
