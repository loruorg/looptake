//! The Lab's image tools: a background removed, a picture relit, a picture extended.
//!
//! Each item sends the source picture to its image model as a reference with the run's
//! instruction, and is billed at the model's receipt. A relight or a cutout asks for the ratio the
//! model makes that is closest to the source's; an expand asks for the run's new frame.
//!
//! A cutout from a model that takes `background` asks for a transparent PNG. Any other model is
//! asked for the subject on flat green, which `ffmpeg` keys out. Either way the result must have
//! clear pixels and a subject, or the item fails and is refunded.

use bytes::Bytes;
use looptake_core::TeamId;
use looptake_core::catalog::CatalogModel;
use looptake_core::image_tools::{cutout_prompt, makes_transparent};
use looptake_core::lab::{LabKind, nearest_ratio};
use looptake_db::lab::{LabItem, LabRun};
use looptake_providers::{LabReference, LabRequest, MediaType};
use looptake_render::clip_tools::clear_share;

use super::lab_audio::{Scratch, read, text, write};
use super::lab_item::{Produced, store};
use crate::context::WorkerContext;
use crate::error::{WorkerError, WorkerResult};

/// The least share of a cutout that must be clear, and the most: a cutout with no background
/// taken off, or with nothing left, is not one.
const CLEAR_SHARE: std::ops::RangeInclusive<f64> = 0.005..=0.995;

/// Make one image tool item.
pub(super) async fn produce(
    context: &WorkerContext,
    team: TeamId,
    run: &LabRun,
    item: &LabItem,
    model: &CatalogModel,
) -> WorkerResult<Produced> {
    let source = text(run, "sourceImageUrl")
        .ok_or_else(|| WorkerError::payload("this run has no source picture"))?;
    let aspect_ratio = if run.kind == LabKind::Expand {
        text(run, "aspectRatio")
    } else {
        let fetched = context.remote_media.fetch(&source).await?;
        let shape = crate::probe::probe(&fetched.bytes);
        shape
            .width
            .zip(shape.height)
            .and_then(|(width, height)| nearest_ratio(width, height, &model.aspect_ratios))
            .map(str::to_owned)
    };
    let cutout = run.kind == LabKind::Cutout;
    let transparent = cutout && makes_transparent(model);
    let request = LabRequest {
        model: model.id.clone(),
        prompt: if cutout {
            cutout_prompt(model).to_owned()
        } else {
            run.prompt.clone()
        },
        tier: Some(item.tier.clone()),
        aspect_ratio,
        seed: item.seed.and_then(|seed| u64::try_from(seed).ok()),
        references: vec![LabReference::image(source)],
        transparent,
        ..LabRequest::default()
    };
    let images = context.lab_models.generate_images(&request).await?;
    let image = images
        .images
        .into_iter()
        .next()
        .ok_or_else(|| WorkerError::payload("the model returned no picture"))?;
    let bytes = if cutout {
        cut_out(context, image.bytes, transparent).await?
    } else {
        image.bytes
    };
    let output = store(context, team, run.workspace_id, item.id, bytes, false).await?;
    Ok(Produced {
        outputs: vec![output],
        cost_usd: images.cost_usd,
        transcript: None,
        team_owned: images.team_owned,
    })
}

/// A cutout's PNG with alpha: the model's own when it made it transparent, else its flat green
/// keyed out. Refused when no background came off or nothing is left.
async fn cut_out(context: &WorkerContext, made: Bytes, transparent: bool) -> WorkerResult<Bytes> {
    let png = if transparent {
        made
    } else {
        let scratch = Scratch::new(context).await?;
        let ext = MediaType::sniff(&made).map_or("png", MediaType::extension);
        let input = scratch.path(&format!("made.{ext}"));
        write(&input, &made).await?;
        let keyed = scratch.path("keyed.png");
        context
            .clipper
            .key_out(&input, &keyed)
            .await
            .map_err(|error| WorkerError::payload(format!("ffmpeg: {error}")))?;
        read(&keyed).await?
    };
    match clear_share(&png) {
        Some(share) if CLEAR_SHARE.contains(&share) => Ok(png),
        Some(share) if share > *CLEAR_SHARE.end() => Err(WorkerError::payload(
            "the model left nothing of the subject; try another model",
        )),
        _ => Err(WorkerError::payload(if transparent {
            "the model returned no transparent background; try another model"
        } else {
            "the model did not put the subject on flat green; try another model"
        })),
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;
    use std::sync::Arc;

    use super::*;
    use crate::harness::{Harness, job, team, workspace};
    use crate::jobs::JobKind;
    use crate::jobs::lab_item::run as run_item;
    use crate::ports::LabJob;
    use looptake_core::image_tools::{CUTOUT_KEY_PROMPT, CUTOUT_PROMPT, IMAGE_EDIT_MODEL};
    use looptake_db::lab::{ItemStatus, NewLabItem, NewLabRun};
    use looptake_providers::{LabImage, LabImages, ReferenceKind};
    use serde_json::{Value, json};
    use uuid::Uuid;

    const PHOTO: &str = "https://cdn.looptake.com/in/photo.png";
    const MINI: &str = "openai/gpt-5-image-mini";

    /// An RGBA PNG `width` wide and one pixel high: `clear` clear pixels, then opaque ones.
    fn rgba(width: u32, clear: u32) -> Vec<u8> {
        let mut pixels = Vec::new();
        for index in 0..width {
            pixels.extend_from_slice(if index < clear {
                &[0, 0, 0, 0]
            } else {
                &[200, 30, 30, 255]
            });
        }
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, width, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .and_then(|mut writer| writer.write_image_data(&pixels))
            .expect("a png");
        out
    }

    /// A 1080x1920 picture header: what the worker reads the source's shape from.
    fn portrait() -> Vec<u8> {
        let mut png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR".to_vec();
        png.extend_from_slice(&1080_u32.to_be_bytes());
        png.extend_from_slice(&1920_u32.to_be_bytes());
        png.extend_from_slice(&[8, 6, 0, 0, 0]);
        png
    }

    fn seed(h: &Harness, kind: LabKind, model: &str, tier: &str, params: Value) -> Uuid {
        let run = NewLabRun {
            id: Uuid::from_u128(950),
            workspace_id: workspace(),
            kind,
            prompt: "Relight image 1 with neon.".to_owned(),
            draft: false,
            purpose: looptake_db::lab::PURPOSE_RUN,
            source_item_id: None,
            params,
        }
        .row(h.now());
        let item = LabItem::queued(
            &NewLabItem {
                id: Uuid::from_u128(951),
                run_id: run.id,
                model: model.to_owned(),
                tier: tier.to_owned(),
                seed: None,
                quote_micros: 40,
                reserved_micros: 60,
                lane: looptake_core::Lane::Metered,
                params: json!({}),
            },
            h.now(),
        );
        let id = item.id;
        h.remote_media.insert(PHOTO, portrait());
        h.store.seed_lab_item(team(), LabJob { run, item });
        id
    }

    fn lab_job(id: Uuid) -> looptake_db::jobs::Job {
        job(
            JobKind::LabItem,
            Some(team()),
            json!({ "labItemId": id, "release": { "kind": "lab_item", "refId": id } }),
        )
    }

    fn answer(h: &Harness, bytes: Vec<u8>, usd: f64) {
        h.lab.push_images(Ok(LabImages {
            images: vec![LabImage {
                bytes: Bytes::from(bytes),
                media_type: Some("image/png".to_owned()),
            }],
            cost_usd: Some(usd),
            team_owned: false,
        }));
    }

    #[tokio::test]
    async fn a_cutout_asks_for_a_transparent_png_and_keeps_one_with_clear_pixels() {
        let h = Harness::new();
        answer(&h, rgba(4, 2), 0.004);
        let id = seed(
            &h,
            LabKind::Cutout,
            MINI,
            "low",
            json!({ "sourceImageUrl": PHOTO }),
        );
        let result = run_item(&h.context, &lab_job(id)).await.expect("cut out");
        // $0.004 plus 20%, rounded up.
        assert_eq!(result["costMicros"], 4_000);
        let sent = &h.lab.requests()[0];
        assert!(sent.transparent);
        assert_eq!(sent.prompt, CUTOUT_PROMPT);
        assert_eq!(sent.aspect_ratio.as_deref(), Some("2:3"), "closest to 9:16");
        assert_eq!(sent.references.len(), 1);
        assert_eq!(sent.references[0].kind, ReferenceKind::Image);
        assert!(!h.clipper.steps().contains(&"key".to_owned()));
        let row = h.store.lab_item_row(id).expect("row");
        assert_eq!(row.outputs[0]["kind"], "image");
    }

    #[tokio::test]
    async fn a_cutout_with_no_clear_pixels_fails_and_refunds() {
        let h = Harness::new();
        answer(&h, rgba(4, 0), 0.004);
        let id = seed(
            &h,
            LabKind::Cutout,
            MINI,
            "low",
            json!({ "sourceImageUrl": PHOTO }),
        );
        let error = run_item(&h.context, &lab_job(id))
            .await
            .expect_err("opaque");
        assert!(
            error.to_string().contains("no transparent background"),
            "{error}"
        );
        assert_eq!(
            h.store.lab_item_row(id).expect("row").status,
            ItemStatus::Failed
        );
    }

    #[tokio::test]
    async fn a_cutout_on_any_other_model_is_keyed_out_of_green() {
        let h = Harness::new();
        // The fake key copies its input, so the answer already holds the clear pixels.
        answer(&h, rgba(10, 6), 0.0336);
        let id = seed(
            &h,
            LabKind::Cutout,
            IMAGE_EDIT_MODEL,
            "1K",
            json!({ "sourceImageUrl": PHOTO }),
        );
        run_item(&h.context, &lab_job(id)).await.expect("keyed");
        let sent = &h.lab.requests()[0];
        assert!(!sent.transparent);
        assert_eq!(sent.prompt, CUTOUT_KEY_PROMPT);
        assert_eq!(sent.aspect_ratio.as_deref(), Some("9:16"));
        assert_eq!(h.clipper.steps(), ["key"]);
    }

    #[tokio::test]
    async fn relight_sends_the_run_prompt_and_expand_the_new_frame() {
        let h = Harness::new();
        h.lab.set_cost(Some(0.0336));
        let id = seed(
            &h,
            LabKind::Relight,
            IMAGE_EDIT_MODEL,
            "1K",
            json!({ "sourceImageUrl": PHOTO }),
        );
        run_item(&h.context, &lab_job(id)).await.expect("relit");
        let sent = &h.lab.requests()[0];
        assert_eq!(sent.prompt, "Relight image 1 with neon.");
        assert_eq!(sent.aspect_ratio.as_deref(), Some("9:16"));
        assert!(!sent.transparent);

        let h = Harness::new();
        h.lab.set_cost(Some(0.0336));
        let id = seed(
            &h,
            LabKind::Expand,
            IMAGE_EDIT_MODEL,
            "1K",
            json!({ "sourceImageUrl": PHOTO, "aspectRatio": "16:9" }),
        );
        run_item(&h.context, &lab_job(id)).await.expect("expanded");
        assert_eq!(h.lab.requests()[0].aspect_ratio.as_deref(), Some("16:9"));
        assert!(
            h.remote_media.fetched().is_empty(),
            "the frame is the run's"
        );
    }

    #[tokio::test]
    async fn a_green_picture_keyed_on_real_ffmpeg_has_alpha() {
        let runs = |binary: &str| {
            Command::new(binary)
                .arg("-version")
                .output()
                .is_ok_and(|output| output.status.success())
        };
        if !runs("ffmpeg") {
            eprintln!("skipped: ffmpeg is not on the path");
            return;
        }
        let dir = std::env::temp_dir().join(format!("looptake-key-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a dir");
        let green = dir.join("green.png");
        let output = Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
            ])
            .arg("color=c=0x00FF00:s=300x400")
            .args([
                "-vf",
                "drawbox=x=75:y=100:w=150:h=200:color=0xC81E1E:t=fill",
                "-frames:v",
                "1",
            ])
            .arg(&green)
            .output()
            .expect("ffmpeg runs");
        assert!(output.status.success());
        let mut h = Harness::new();
        h.context.clipper = Arc::new(looptake_render::FfmpegClipTool::new("ffmpeg", &dir));
        answer(&h, std::fs::read(&green).expect("the fixture"), 0.0336);
        let id = seed(
            &h,
            LabKind::Cutout,
            IMAGE_EDIT_MODEL,
            "1K",
            json!({ "sourceImageUrl": PHOTO }),
        );
        run_item(&h.context, &lab_job(id)).await.expect("keyed");
        let row = h.store.lab_item_row(id).expect("row");
        let url = row.outputs[0]["url"].as_str().expect("a url");
        let stored = h
            .objects
            .resolve_presigned(&url::Url::parse(url).expect("a url"))
            .expect("stored");
        let share = clear_share(&stored).expect("an alpha channel");
        assert!((0.7..0.8).contains(&share), "{share}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
