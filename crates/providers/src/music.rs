//! Background music. One short instrumental track per video, looped and mixed by the worker.

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use async_trait::async_trait;

use crate::error::{ProviderError, ProviderResult};

/// Makes an instrumental track from a mood description.
#[async_trait]
pub trait MusicProvider: Send + Sync + fmt::Debug {
    /// The track's bytes (MP3).
    async fn compose(&self, mood: &str) -> ProviderResult<Vec<u8>>;
}

/// Returns fixed bytes and records the moods it was asked for, for tests.
#[derive(Debug, Default)]
pub struct FakeMusic {
    calls: Mutex<Vec<String>>,
    fail: AtomicBool,
}

impl FakeMusic {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Make every later call fail.
    pub fn fail_from_now(&self) {
        self.fail.store(true, Ordering::Relaxed);
    }

    #[must_use]
    pub fn calls(&self) -> Vec<String> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

#[async_trait]
impl MusicProvider for FakeMusic {
    async fn compose(&self, mood: &str) -> ProviderResult<Vec<u8>> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(mood.to_owned());
        if self.fail.load(Ordering::Relaxed) {
            return Err(ProviderError::Config("no music today"));
        }
        Ok(b"ID3fake-music".to_vec())
    }
}
