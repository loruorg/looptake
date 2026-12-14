//! The "Made with Looptake" mark on what a Free team takes out of Looptake. See
//! [`looptake_render::mark`].
//!
//! Decided from the team's plan when the file is made: a render draws the mark in the renderer
//! ([`applies`] sets [`looptake_render::RenderAssets::mark`]), and a file a provider or a clip tool
//! made gets it from [`file`] before it is stored. So every download, share and post of the file
//! carries it. Paid plans and billing off never get it.

use bytes::Bytes;
use looptake_core::TeamId;
use looptake_providers::MediaType;
use looptake_render::Mark;
use looptake_render::clip_tools::MarkedFile;

use super::lab_audio::{Scratch, read, write};
use crate::context::WorkerContext;
use crate::error::{WorkerError, WorkerResult};

/// Whether what the team makes now carries the mark: it is on the Free plan.
pub(crate) async fn applies(context: &WorkerContext, team: TeamId) -> WorkerResult<bool> {
    Ok(context
        .usage
        .allowance(team, context.now())
        .await?
        .features()
        .watermark)
}

/// `bytes` with the mark when the team is on the Free plan, else as they are.
pub(crate) async fn file(
    context: &WorkerContext,
    team: TeamId,
    bytes: Bytes,
) -> WorkerResult<Bytes> {
    if applies(context, team).await? {
        stamp(context, bytes).await
    } else {
        Ok(bytes)
    }
}

/// `bytes` with the mark. A video comes back as an MP4, a JPEG as a JPEG and any other still as
/// a PNG (an animated GIF keeps its first frame). A file too small to hold the mark, or one that is
/// not a picture, comes back as it is.
///
/// # Errors
///
/// [`WorkerError::Payload`] when `ffmpeg` cannot read or write the file.
pub(crate) async fn stamp(context: &WorkerContext, bytes: Bytes) -> WorkerResult<Bytes> {
    let Some(media_type) = MediaType::sniff(&bytes) else {
        return Ok(bytes);
    };
    let scratch = Scratch::new(context).await?;
    let input = scratch.path(&format!("source.{}", media_type.extension()));
    write(&input, &bytes).await?;
    let shape = crate::probe::probe(&bytes);
    let size = if let Some(size) = shape.width.zip(shape.height) {
        Some(size)
    } else {
        let info = context.clipper.inspect(&input).await.map_err(failed)?;
        info.width.zip(info.height)
    };
    let Some(mark) =
        size.and_then(|(width, height)| Mark::for_frame(&context.fonts, width, height))
    else {
        return Ok(bytes);
    };
    let png = scratch.path("mark.png");
    write(
        &png,
        &mark
            .png()
            .map_err(|error| WorkerError::payload(error.to_string()))?,
    )
    .await?;
    let (file, name) = match media_type {
        kind if kind.is_video() => (MarkedFile::Video, "marked.mp4"),
        MediaType::Jpeg => (MarkedFile::Still, "marked.jpg"),
        _ => (MarkedFile::Still, "marked.png"),
    };
    let output = scratch.path(name);
    context
        .clipper
        .mark(&input, &png, mark.position(), file, &output)
        .await
        .map_err(failed)?;
    read(&output).await
}

#[allow(clippy::needless_pass_by_value)]
fn failed(error: looptake_render::ClipError) -> WorkerError {
    WorkerError::payload(format!("the Looptake mark could not be added: {error}"))
}
