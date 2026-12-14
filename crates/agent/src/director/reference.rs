//! A video to remake, read: its hook, its beats and its pace, from what its page says about it.
//! Its words and footage are never reused; the script takes only its shape.

use looptake_core::production::ReferenceRead;
use looptake_providers::{ChatProvider, SourceMeta};

use crate::error::AgentError;
use crate::remix::extract_structure;

/// Read the shape of the video `source` describes.
///
/// # Errors
///
/// [`AgentError`] from the model.
pub async fn read_reference(
    chat: &dyn ChatProvider,
    source: &SourceMeta,
) -> Result<ReferenceRead, AgentError> {
    let structure = extract_structure(chat, source).await?;
    Ok(ReferenceRead {
        transcript: structure.beats.join(" "),
        shot_ms: Vec::new(),
        hook: structure.hook_pattern,
        pacing: match structure.length_s {
            Some(seconds) => format!("{} About {seconds} seconds.", structure.pacing),
            None => structure.pacing,
        },
    })
}
