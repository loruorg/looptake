//! Every field the Studio demands is a field the renderer reads.
//!
//! `apps/api` owns which fields a studio endpoint requires; `apps/worker` owns `spec_for`, which
//! turns a stored body into the provider job. Only together can a test see a required field that is
//! accepted and then dropped. Bodies are built from `Kind::required`, so a new required field fails
//! here until `spec_for` reads it. [`NOT_HONOURED`] lists exactly the documented fields it ignores.

use looptake_api::routes::v1::studio::KINDS;
use looptake_providers::video::VideoJobSpec;
use looptake_worker::jobs::studio::spec_for;

/// A recognisable value for one required field, distinct per field so a spec that carried the
/// wrong one is a failure rather than a coincidence.
fn value_for(kind: &looptake_api::routes::v1::studio::Kind, field: &str) -> String {
    if kind.urls.contains(&field) {
        format!("https://cdn.example.com/{field}.mp4")
    } else {
        format!("the {field} the customer wrote")
    }
}

/// The minimal body the docs say is enough: every required field and nothing else. Endpoints with
/// no required fields take a `prompt`, as `api-spec.ts` shows.
fn minimal_body(kind: &looptake_api::routes::v1::studio::Kind) -> serde_json::Value {
    if kind.required.is_empty() {
        return serde_json::json!({ "prompt": "Four ways a shelf goes empty" });
    }
    let mut body = serde_json::Map::new();
    for field in kind.required {
        body.insert(
            (*field).to_owned(),
            serde_json::Value::String(value_for(kind, field)),
        );
    }
    serde_json::Value::Object(body)
}

#[test]
fn every_required_studio_field_reaches_the_render_job() {
    assert_eq!(KINDS.len(), 14, "the fourteen studio endpoints");

    for kind in KINDS {
        let body = minimal_body(kind);
        let spec = spec_for(kind.slug(), &body).unwrap_or_else(|error| {
            panic!(
                "`{}` is documented as accepting this body and the renderer refused it: {error}\n\
                 body: {body}",
                kind.slug()
            )
        });

        // `Debug` rather than a per-variant match, so a new variant is covered the day it is added.
        let rendered = format!("{spec:?}");
        for field in kind.required {
            let value = value_for(kind, field);
            assert!(
                rendered.contains(&value),
                "`{}` requires `{field}`, and the render job does not carry it.\n\
                 A field the request layer demands and the renderer ignores is a field that is \
                 not required.\n  body: {body}\n  spec: {rendered}",
                kind.slug()
            );
        }
    }
}

#[test]
fn the_three_formats_that_were_wrong_produce_the_job_their_docs_describe() {
    // The invariant above says "the value is in there somewhere". These three say what it is *for*,
    // because each was wrong in a way that a looser assertion could be talked into accepting.

    // "Present in front of an app screen": the presenter speaks, the screenshot is behind them.
    let spec = spec_for(
        "green-screen-mobile",
        &serde_json::json!({
            "appScreenshot": "https://cdn.example.com/screen.png",
            "presenterImage": "https://cdn.example.com/mara.jpg",
            "script": "This is the reorder screen.",
        }),
    )
    .expect("green-screen-mobile renders");
    assert_eq!(
        spec,
        VideoJobSpec::TalkingHead {
            image_url: "https://cdn.example.com/mara.jpg".to_owned(),
            script: "This is the reorder screen.".to_owned(),
            voice_id: "default".to_owned(),
            language: "en".to_owned(),
            background_url: Some("https://cdn.example.com/screen.png".to_owned()),
            duration_s: 15,
        }
    );

    // "Presenter over your demo footage": a talking head with the demo behind it, not a motion
    // clone of the demo, so the presenter speaks the customer's script.
    let spec = spec_for(
        "talking-head-green-screen",
        &serde_json::json!({
            "script": "Watch the stock drop.",
            "avatarImageUrl": "https://cdn.example.com/mara.jpg",
            "demoVideoUrl": "https://cdn.example.com/demo.mp4",
        }),
    )
    .expect("talking-head-green-screen renders");
    assert_eq!(
        spec,
        VideoJobSpec::TalkingHead {
            image_url: "https://cdn.example.com/mara.jpg".to_owned(),
            script: "Watch the stock drop.".to_owned(),
            voice_id: "default".to_owned(),
            language: "en".to_owned(),
            background_url: Some("https://cdn.example.com/demo.mp4".to_owned()),
            duration_s: 15,
        }
    );

    // "A three-second hook stitched onto real footage", in that order.
    let spec = spec_for(
        "hook-demo",
        &serde_json::json!({
            "hookVideoUrl": "https://cdn.example.com/hook.mp4",
            "demoVideoUrl": "https://cdn.example.com/demo.mp4",
        }),
    )
    .expect("hook-demo renders");
    assert_eq!(
        spec,
        VideoJobSpec::Stitch {
            clips: vec![
                "https://cdn.example.com/hook.mp4".to_owned(),
                "https://cdn.example.com/demo.mp4".to_owned(),
            ],
            ratio: looptake_core::Ratio::R9x16,
            duration_s: 15,
        }
    );

    // The customer's own footage beats the optional caption rather than being replaced by it.
    let with_caption = spec_for(
        "hook-demo",
        &serde_json::json!({
            "hookVideoUrl": "https://cdn.example.com/hook.mp4",
            "demoVideoUrl": "https://cdn.example.com/demo.mp4",
            "caption": "I found out the expensive way",
        }),
    )
    .expect("hook-demo renders");
    assert_eq!(with_caption, spec);
}

#[test]
fn the_formats_that_were_right_are_untouched() {
    // The script check runs before the motion-clone check; this asserts the formats that really
    // are motion clones have no `script` field, so that order is safe.
    for (slug, body) in [
        (
            "character-swap",
            serde_json::json!({
                "videoUrl": "https://cdn.example.com/trend.mp4",
                "characterImageUrl": "https://cdn.example.com/mara.jpg",
            }),
        ),
        (
            "clone-video",
            serde_json::json!({
                "imageUrl": "https://cdn.example.com/mara.jpg",
                "videoUrl": "https://cdn.example.com/trend.mp4",
            }),
        ),
    ] {
        let spec = spec_for(slug, &body).expect("renders");
        assert!(
            matches!(spec, VideoJobSpec::MotionClone { .. }),
            "`{slug}` is still a motion clone, got {spec:?}"
        );
    }

    // A talking head with a portrait and no background stays a bare presenter: the new field did
    // not start picking something up by accident.
    let spec = spec_for(
        "talking-head",
        &serde_json::json!({
            "script": "A line to read.",
            "avatarImageUrl": "https://cdn.example.com/mara.jpg",
        }),
    )
    .expect("renders");
    assert_eq!(
        spec,
        VideoJobSpec::TalkingHead {
            image_url: "https://cdn.example.com/mara.jpg".to_owned(),
            script: "A line to read.".to_owned(),
            voice_id: "default".to_owned(),
            language: "en".to_owned(),
            background_url: None,
            duration_s: 15,
        }
    );

    // And with no portrait at all it is still the generated presenter it always was — the branch
    // whose whole point is that six endpoints describe a presenter instead of supplying one.
    let spec = spec_for(
        "talking-head",
        &serde_json::json!({ "script": "A line to read." }),
    )
    .expect("renders");
    assert!(
        matches!(spec, VideoJobSpec::TextToClip { .. }),
        "a talking head with no portrait is a generated presenter, got {spec:?}"
    );
}

// ─────────────── every field the Studio *documents*, not only the ones it demands ───────────────

/// The published body of every studio endpoint, read off the generated registry (the same file
/// `apps/cli`'s registry test reads). Errors are `String`s naming which step broke: the path, the
/// marker or the JSON.
fn published_studio_bodies() -> Result<Vec<(String, Vec<(String, String, bool)>)>, String> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../packages/cli/src/api-spec.gen.mjs"
    );
    let source = std::fs::read_to_string(path)
        .map_err(|err| format!("the published registry must be readable at {path}: {err}"))?;
    let marker = "export const ENDPOINTS = ";
    let start = source
        .find(marker)
        .ok_or_else(|| format!("`{marker}` is no longer in {path}"))?
        + marker.len();
    let tail = &source[start..];
    let end = tail
        .find("\n];")
        .ok_or_else(|| format!("the ENDPOINTS array in {path} does not end"))?;
    let endpoints: serde_json::Value = serde_json::from_str(&tail[..=end + 1])
        .map_err(|err| format!("ENDPOINTS is no longer plain JSON: {err}"))?;

    let mut out = Vec::new();
    for endpoint in endpoints
        .as_array()
        .ok_or_else(|| "ENDPOINTS is not an array".to_owned())?
    {
        let id = endpoint["id"].as_str().unwrap_or_default();
        let Some(slug) = id.strip_prefix("post-content-") else {
            continue;
        };
        let fields = endpoint["body"].as_array().map_or_default(|body| {
            body.iter()
                .map(|field| {
                    (
                        field["name"].as_str().unwrap_or_default().to_owned(),
                        field["type"].as_str().unwrap_or("string").to_owned(),
                        field["required"].as_bool().unwrap_or(false),
                    )
                })
                .collect()
        });
        out.push((slug.to_owned(), fields));
    }
    Ok(out)
}

/// A probe value of the published type, distinct enough that it cannot arrive by coincidence.
fn probe(field: &str, kind: &str) -> serde_json::Value {
    match kind {
        "integer" | "number" => serde_json::json!(77),
        "boolean" => serde_json::json!(false),
        "array" => serde_json::json!(["https://cdn.example.com/probe-array.jpg"]),
        _ if field.ends_with("Url")
            || field.ends_with("Image")
            || field.ends_with("Images")
            || field.ends_with("Thumb")
            || field.ends_with("Screenshot") =>
        {
            format!("https://cdn.example.com/probe-{field}.mp4").into()
        }
        _ => format!("probe {field} value").into(),
    }
}

/// `(endpoint, field)` pairs the renderer accepts and does not act on when added to that endpoint's
/// documented minimal body. The test asserts this set exactly: honour a field and it must leave the
/// list; stop honouring one and the build fails. (`product-spokesperson`'s `productImage` is read,
/// but only once the body also names a presenter.)
///
/// * `influencerId`, `name`, `workspaceId`: not the renderer's business; `apps/api` consumes them.
/// * `mentionBusiness`, `prompt` on `hook-demo`: the customer's own media beats a prompt.
/// * `captionOverlay`, `keepSourceAudio`, `portrait`, `layout`, `avatarPosition`, `scene`,
///   `instruction`, `demoThumb`, `hookThumb`, `referenceImages`: `VideoJobSpec` cannot carry them.
/// * `mode` on `talking-head`: published with no closed set of values yet.
/// * Known defects: `language` with no face, `fade-in-video`'s `imageUrl`, `split-screen`'s
///   `caption`. `TextToClip` carries only a prompt, ratio and length; each needs a spec field and a
///   provider that honours it.
const NOT_HONOURED: &[(&str, &str)] = &[
    ("character-swap", "scene"),
    ("character-swap", "keepSourceAudio"),
    ("character-swap", "influencerId"),
    ("character-swap", "name"),
    ("character-swap", "workspaceId"),
    ("green-screen-mobile", "captionOverlay"),
    ("green-screen-mobile", "influencerId"),
    ("green-screen-mobile", "name"),
    ("green-screen-mobile", "workspaceId"),
    ("clone-video", "influencerId"),
    ("clone-video", "name"),
    ("clone-video", "workspaceId"),
    ("talking-head", "language"),
    ("talking-head", "mode"),
    ("talking-head", "referenceImages"),
    ("talking-head", "captionOverlay"),
    ("talking-head", "influencerId"),
    ("talking-head", "name"),
    ("talking-head", "workspaceId"),
    ("talking-head-green-screen", "demoThumb"),
    ("talking-head-green-screen", "avatarPosition"),
    ("talking-head-green-screen", "captionOverlay"),
    ("talking-head-green-screen", "influencerId"),
    ("talking-head-green-screen", "name"),
    ("talking-head-green-screen", "workspaceId"),
    ("interview", "language"),
    ("interview", "captionOverlay"),
    ("interview", "influencerId"),
    ("interview", "name"),
    ("interview", "workspaceId"),
    ("product-spokesperson", "language"),
    ("product-spokesperson", "productImage"),
    ("product-spokesperson", "instruction"),
    ("product-spokesperson", "captionOverlay"),
    ("product-spokesperson", "influencerId"),
    ("product-spokesperson", "name"),
    ("product-spokesperson", "workspaceId"),
    ("grid-video", "mentionBusiness"),
    ("grid-video", "portrait"),
    ("grid-video", "influencerId"),
    ("grid-video", "name"),
    ("grid-video", "workspaceId"),
    ("listicle", "mentionBusiness"),
    ("listicle", "layout"),
    ("listicle", "influencerId"),
    ("listicle", "name"),
    ("listicle", "workspaceId"),
    ("ask-me-anything", "mentionBusiness"),
    ("ask-me-anything", "influencerId"),
    ("ask-me-anything", "name"),
    ("ask-me-anything", "workspaceId"),
    ("ranking", "mentionBusiness"),
    ("ranking", "influencerId"),
    ("ranking", "name"),
    ("ranking", "workspaceId"),
    ("split-screen", "caption"),
    ("split-screen", "mentionBusiness"),
    ("split-screen", "influencerId"),
    ("split-screen", "name"),
    ("split-screen", "workspaceId"),
    ("fade-in-video", "imageUrl"),
    ("fade-in-video", "mentionBusiness"),
    ("fade-in-video", "influencerId"),
    ("fade-in-video", "name"),
    ("fade-in-video", "workspaceId"),
    ("hook-demo", "caption"),
    ("hook-demo", "prompt"),
    ("hook-demo", "hookThumb"),
    ("hook-demo", "mentionBusiness"),
    ("hook-demo", "influencerId"),
    ("hook-demo", "name"),
    ("hook-demo", "workspaceId"),
];

#[test]
fn the_documented_fields_the_renderer_ignores_are_exactly_the_ones_declared() {
    // Detection by difference: send the minimal body, then again with one more documented field,
    // and compare the jobs. Works for any value type, including `captionOverlay: false`. Required
    // fields are covered by value by the first test in this file.
    let published = published_studio_bodies().unwrap_or_else(|why| panic!("{why}"));
    assert_eq!(published.len(), 14, "the fourteen studio endpoints");

    let mut ignored: Vec<(String, String)> = Vec::new();
    let mut honoured = 0_usize;
    let mut probed = 0_usize;
    for (slug, fields) in &published {
        let kind = KINDS
            .iter()
            .find(|kind| kind.slug() == slug)
            .unwrap_or_else(|| {
                panic!("`{slug}` is published and this build has no handler for it")
            });
        let base = minimal_body(kind);
        let baseline = format!(
            "{:?}",
            spec_for(slug, &base).unwrap_or_else(|error| panic!("`{slug}` minimal body: {error}"))
        );

        for (field, kind_name, required) in fields {
            if *required {
                continue;
            }
            probed += 1;
            let mut body = base.clone();
            body[field] = probe(field, kind_name);
            let with_field = format!(
                "{:?}",
                spec_for(slug, &body)
                    .unwrap_or_else(|error| panic!("`{slug}` with `{field}`: {error}"))
            );
            if with_field == baseline {
                ignored.push((slug.clone(), field.clone()));
            } else {
                honoured += 1;
            }
        }
    }

    // Floors, so a probe that stops working fails instead of passing vacuously. The first catches
    // a registry that stopped parsing (98 optional fields today); the second a `spec_for` that
    // ignores everything (26 of the 98 move the job today).
    assert!(
        probed >= 60,
        "only {probed} optional fields were probed; the registry parse is broken"
    );
    assert!(
        honoured >= 20,
        "only {honoured} documented optional fields reach the render job; the probe is broken or \
         the renderer regressed"
    );

    let declared: std::collections::BTreeSet<(String, String)> = NOT_HONOURED
        .iter()
        .map(|(slug, field)| ((*slug).to_owned(), (*field).to_owned()))
        .collect();
    let found: std::collections::BTreeSet<(String, String)> = ignored.into_iter().collect();

    let newly_ignored: Vec<_> = found.difference(&declared).collect();
    assert!(
        newly_ignored.is_empty(),
        "the renderer stopped honouring documented fields, or they were published without a \
         reader: {newly_ignored:?}"
    );
    let now_honoured: Vec<_> = declared.difference(&found).collect();
    assert!(
        now_honoured.is_empty(),
        "these are honoured now and must be deleted from NOT_HONOURED, so the list stays a \
         statement about this build rather than a note about an old one: {now_honoured:?}"
    );
}
