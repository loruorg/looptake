//! Elements: model sheets, and the model calls that make and check elements.
//!
//! [`sheet_prompt`] writes the studio model sheet an image model renders. The prompts read photos
//! and rank them for an identity pack ([`RankPhotos`]), compare a take with an identity
//! ([`CheckLikeness`]), write an element from a sentence ([`WriteElement`]), and pull the cast,
//! places and props out of a script ([`ExtractCast`]). Choosing views from a ranking is code:
//! [`pick_views`].

use looptake_core::element::{ElementImage, ElementKind, Handle, View};
use looptake_core::{ChatTask, element::MAX_DESCRIPTION, element::MAX_NAME, element::MAX_PERSONA};
use looptake_providers::ChatProvider;
use serde_json::{Value, json};

use crate::error::AgentError;
use crate::prompt::{Prompt, integer, list, object, parse_reply, text};

/// The aspect ratio every sheet renders at: wide, for a row of views over a row of details.
pub const SHEET_ASPECT: &str = "16:9";

/// The most photos one identity pack reads.
pub const MAX_PHOTOS: usize = 20;

/// The most images an identity pack keeps: the best view of each angle, then the best of the rest.
pub const MAX_PACK: usize = 8;

/// The most elements a script yields of each kind.
pub const MAX_PER_KIND: usize = 12;

fn line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn clipped(text: &str, most: usize) -> String {
    line(text).chars().take(most).collect()
}

// ── sheets ──────────────────────────────────────────────────────────────────

/// The layout of a kind's sheet, or `None` for a voice, which has no picture.
const fn layout(kind: ElementKind) -> Option<&'static str> {
    match kind {
        ElementKind::Character => Some(
            "A professional character model sheet, as an animation studio makes one. Top row: \
             four full-body views on one shared ground line, at the same scale: front, \
             three-quarter, side profile, back. Bottom row: four head-and-shoulders expressions: \
             happy, surprised, angry, sad. The same design in every view: same face, hair, \
             clothes, colours and proportions.",
        ),
        ElementKind::Location => Some(
            "A location design sheet. Top: one wide establishing view of the empty place at eye \
             level. Bottom row: three more views of the same place: the reverse angle, a \
             close-up of one telling detail, and a top-down plan. No people. The same place, \
             light and time of day in every view.",
        ),
        ElementKind::Prop | ElementKind::Product => Some(
            "A product model sheet. Top row: front, three-quarter, side and back views at the \
             same scale. Bottom row: a top-down view and two close-ups of details: the label or \
             print, and the material. The exact shape, materials, colours and printed text in \
             every view.",
        ),
        ElementKind::Outfit => Some(
            "A costume design sheet. Top row: the outfit on a plain grey mannequin from the \
             front, side and back. Bottom row: three close-ups: the fabric, the fastenings, and \
             the accessories. The same outfit in every view.",
        ),
        ElementKind::Style => Some(
            "A mood board: a grid of nine frames of different subjects, all in this one visual \
             style, with a strip of its five main colours along the bottom.",
        ),
        ElementKind::Voice => None,
    }
}

/// The prompt for an element's model sheet. `style` is the render style's words; `references`
/// is how many pictures of the element go with it. `None` for a voice.
#[must_use]
pub fn sheet_prompt(
    kind: ElementKind,
    name: &str,
    description: &str,
    style: Option<&str>,
    references: usize,
) -> Option<String> {
    let layout = layout(kind)?;
    let mut parts = vec![
        format!(
            "{layout} At the top, the name \"{}\" in clean bold lettering, spelled exactly.",
            line(name)
        ),
        "Flat light-grey background, even studio light, soft floor shadows. No other text, no \
         labels, no watermark, no logos."
            .to_owned(),
    ];
    let mut description = line(description);
    if !description.is_empty() {
        if !description.ends_with(['.', '!', '?']) {
            description.push('.');
        }
        parts.push(format!("{}: {description}", capitalised(kind.noun())));
    }
    if let Some(style) = style {
        parts.push(format!("Style: {}.", line(style)));
    }
    match references {
        0 => {}
        1 => parts.push("Match the attached reference image exactly.".to_owned()),
        _ => parts.push("Match the attached reference images exactly.".to_owned()),
    }
    Some(parts.join(" "))
}

fn capitalised(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

// ── photos to an identity pack ──────────────────────────────────────────────

/// What a ranking says of one photo.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhotoScore {
    /// The photo's number, from 1, in the order sent.
    pub index: usize,
    /// `front`, `three_quarter`, `side`, `back`, `face`, `detail`, `wide` or `other`.
    pub view: String,
    /// 0 (blurred) to 10 (sharp).
    pub sharpness: u8,
    /// 0 (nothing in the way) to 10 (mostly hidden).
    pub occlusion: u8,
    /// Whether the subject alone is in it, with no second person or product.
    pub one_subject: bool,
    pub note: String,
}

impl PhotoScore {
    /// Higher is better: sharp, unobstructed, the subject alone.
    #[must_use]
    pub fn quality(&self) -> i32 {
        let alone = if self.one_subject { 6 } else { 0 };
        2 * i32::from(self.sharpness.min(10)) - 2 * i32::from(self.occlusion.min(10)) + alone
    }

    /// The view, or `None` for one the pack does not use.
    #[must_use]
    pub fn view(&self) -> Option<View> {
        View::parse(&self.view).ok().filter(|view| {
            matches!(
                view,
                View::Front
                    | View::ThreeQuarter
                    | View::Side
                    | View::Back
                    | View::Face
                    | View::Detail
                    | View::Wide
            )
        })
    }
}

/// The ranking and the description the photos support.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhotoRanking {
    pub photos: Vec<PhotoScore>,
    /// What the subject looks like, for a prompt. Appearance only.
    pub description: String,
}

/// Rank photos of one subject for an identity pack.
#[derive(Debug, Clone)]
pub struct RankPhotos<'a> {
    pub kind: ElementKind,
    pub photos: &'a [String],
}

impl Prompt for RankPhotos<'_> {
    type Output = PhotoRanking;
    const TASK: ChatTask = ChatTask::ScriptWriting;
    const SCHEMA_NAME: &'static str = "element_photos_v1";

    fn schema(&self) -> Value {
        let views = json!({
            "type": "string",
            "enum": ["front", "three_quarter", "side", "back", "face", "detail", "wide", "other"],
        });
        object(vec![
            (
                "photos",
                list(
                    "One entry per photo, in the order sent.",
                    object(vec![
                        ("index", integer("The photo's number, from 1.", 1, 20)),
                        ("view", views),
                        ("sharpness", integer("0 is blurred, 10 is sharp.", 0, 10)),
                        (
                            "occlusion",
                            integer(
                                "How much of the subject is hidden by hands, hair, objects, \
                                 crop or shadow. 0 is nothing, 10 is most of it.",
                                0,
                                10,
                            ),
                        ),
                        (
                            "oneSubject",
                            json!({
                                "type": "boolean",
                                "description": "True when the subject is the only person or \
                                                product in the photo.",
                            }),
                        ),
                        (
                            "note",
                            text("What is wrong with it, in a few words, or empty."),
                        ),
                    ]),
                    1,
                    MAX_PHOTOS,
                ),
            ),
            (
                "description",
                text(
                    "What the subject looks like, in two to four plain sentences a prompt can \
                     use: shape, colours, materials, clothes, hair. Appearance only.",
                ),
            ),
        ])
    }

    fn system(&self) -> String {
        format!(
            "You check photos for a {kind} reference pack. For each photo say which view it is, \
             how sharp it is, how much of the {kind} is hidden, and whether it is alone in the \
             frame. Then describe how it looks. Describe appearance only: never guess a name, \
             an age, an ethnicity, a job or anything else that is not visible.",
            kind = self.kind.noun()
        )
    }

    fn user(&self) -> String {
        format!(
            "{} photos of one {}, numbered from 1 in the order attached.",
            self.photos.len(),
            self.kind.noun()
        )
    }
}

/// Rank photos with a vision model.
///
/// # Errors
///
/// [`AgentError`] from the call or the reply.
pub async fn rank_photos(
    chat: &dyn ChatProvider,
    kind: ElementKind,
    photos: &[String],
) -> Result<PhotoRanking, AgentError> {
    let prompt = RankPhotos { kind, photos };
    let mut request = prompt.request();
    for photo in photos {
        request = request.with_image(photo.clone());
    }
    let reply = chat.complete_json(&request).await?;
    let mut ranking = parse_reply::<RankPhotos<'_>>(&reply.value)?;
    ranking.description = clipped(&ranking.description, MAX_DESCRIPTION);
    Ok(ranking)
}

/// The views an identity pack wants, in order: one photo for each.
const fn wanted(kind: ElementKind) -> &'static [View] {
    match kind {
        ElementKind::Character | ElementKind::Outfit => &[
            View::Front,
            View::ThreeQuarter,
            View::Face,
            View::Side,
            View::Back,
        ],
        ElementKind::Location => &[View::Wide, View::Detail],
        _ => &[
            View::Front,
            View::ThreeQuarter,
            View::Side,
            View::Back,
            View::Detail,
        ],
    }
}

/// Choose the pack from a ranking: the best photo of each wanted view, then the best of the rest
/// as source photos, at most [`MAX_PACK`]. A photo that scores below zero (blurred, hidden or
/// crowded) is left out, as are numbers the ranking invents.
#[must_use]
pub fn pick_views(
    kind: ElementKind,
    photos: &[String],
    ranking: &PhotoRanking,
) -> Vec<ElementImage> {
    let mut scores: Vec<&PhotoScore> = ranking
        .photos
        .iter()
        .filter(|score| (1..=photos.len()).contains(&score.index))
        .collect();
    scores.sort_by_key(|score| (std::cmp::Reverse(score.quality()), score.index));
    let mut used: Vec<usize> = Vec::new();
    let mut pack: Vec<ElementImage> = Vec::new();
    for view in wanted(kind) {
        if let Some(best) = scores.iter().find(|score| {
            score.view() == Some(*view) && score.quality() >= 0 && !used.contains(&score.index)
        }) {
            used.push(best.index);
            pack.push(ElementImage {
                url: photos[best.index - 1].clone(),
                view: *view,
                label: None,
            });
        }
    }
    for score in &scores {
        if pack.len() >= MAX_PACK {
            break;
        }
        if used.contains(&score.index) || score.quality() < 0 {
            continue;
        }
        used.push(score.index);
        pack.push(ElementImage {
            url: photos[score.index - 1].clone(),
            view: View::Photo,
            label: None,
        });
    }
    pack
}

// ── likeness check ──────────────────────────────────────────────────────────

/// How close a take is to an identity.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Likeness {
    /// 0 (someone else) to 100 (the same in every detail).
    pub score: u8,
    /// What differs, most visible first.
    pub differences: Vec<String>,
}

/// Compare a take with an element's identity images.
#[derive(Debug, Clone)]
pub struct CheckLikeness<'a> {
    pub kind: ElementKind,
    pub name: &'a str,
    /// How many identity images come first; the take is the last image.
    pub identity: usize,
}

impl Prompt for CheckLikeness<'_> {
    type Output = Likeness;
    const TASK: ChatTask = ChatTask::ScriptWriting;
    const SCHEMA_NAME: &'static str = "element_likeness_v1";

    fn schema(&self) -> Value {
        object(vec![
            (
                "score",
                integer(
                    "0 is clearly someone or something else, 50 is unsure, 100 is the same in \
                     every visible detail.",
                    0,
                    100,
                ),
            ),
            (
                "differences",
                list(
                    "What differs, most visible first. Empty when nothing does.",
                    text("One difference, in a few words."),
                    0,
                    6,
                ),
            ),
        ])
    }

    fn system(&self) -> String {
        format!(
            "You check that a generated image keeps a {kind}'s design. Compare the last image \
             with the reference images: shape, face, hair, colours, clothes, materials, \
             markings. Ignore pose, framing, light and background.",
            kind = self.kind.noun()
        )
    }

    fn user(&self) -> String {
        format!(
            "Images 1 to {} show {}. Image {} is the take to check.",
            self.identity,
            line(self.name),
            self.identity + 1
        )
    }
}

/// Score a take against identity images.
///
/// # Errors
///
/// [`AgentError`] from the call or the reply.
pub async fn check_likeness(
    chat: &dyn ChatProvider,
    kind: ElementKind,
    name: &str,
    identity: &[String],
    take: &str,
) -> Result<Likeness, AgentError> {
    let prompt = CheckLikeness {
        kind,
        name,
        identity: identity.len(),
    };
    let mut request = prompt.request();
    for url in identity {
        request = request.with_image(url.clone());
    }
    let reply = chat.complete_json(&request.with_image(take)).await?;
    let mut likeness = parse_reply::<CheckLikeness<'_>>(&reply.value)?;
    likeness.score = likeness.score.min(100);
    Ok(likeness)
}

// ── an element from a sentence ──────────────────────────────────────────────

/// An element as a model wrote it, before it is checked and saved.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    pub kind: String,
    pub name: String,
    pub description: String,
    pub persona: String,
    pub tags: Vec<String>,
}

impl Draft {
    /// The kind, or `fallback` when the model wrote one that is not.
    #[must_use]
    pub fn kind_or(&self, fallback: ElementKind) -> ElementKind {
        ElementKind::parse(&self.kind)
            .ok()
            .filter(|kind| kind.is_visual())
            .unwrap_or(fallback)
    }

    /// Fit every field to the element limits.
    #[must_use]
    pub fn clipped(mut self) -> Self {
        self.name = clipped(&self.name, MAX_NAME);
        self.description = clipped(&self.description, MAX_DESCRIPTION);
        self.persona = clipped(&self.persona, MAX_PERSONA);
        self.tags = self
            .tags
            .iter()
            .map(|tag| clipped(tag, looptake_core::element::MAX_TAG).to_lowercase())
            .filter(|tag| !tag.is_empty())
            .take(looptake_core::element::MAX_TAGS)
            .collect();
        self
    }
}

fn draft_schema(kinds: &[&str]) -> Value {
    object(vec![
        ("kind", json!({ "type": "string", "enum": kinds })),
        (
            "name",
            text("A short name, as the cast list would print it."),
        ),
        (
            "description",
            text(
                "What it looks like, in two to four plain sentences a prompt can use: shape, \
                 colours, materials, clothes, hair, setting. No story.",
            ),
        ),
        (
            "persona",
            text(
                "For a character: how they talk and behave, and one running joke, in two \
                 sentences. Empty for anything else.",
            ),
        ),
        (
            "tags",
            list("Up to five one-word tags.", text("A tag."), 0, 5),
        ),
    ])
}

const DRAFT_KINDS: [&str; 6] = [
    "character",
    "location",
    "prop",
    "product",
    "outfit",
    "style",
];

/// Write one element from a sentence.
#[derive(Debug, Clone)]
pub struct WriteElement<'a> {
    pub idea: &'a str,
    /// The kind asked for, if the caller chose one.
    pub kind: Option<ElementKind>,
}

impl Prompt for WriteElement<'_> {
    type Output = Draft;
    const TASK: ChatTask = ChatTask::ScriptWriting;
    const SCHEMA_NAME: &'static str = "element_draft_v1";

    fn schema(&self) -> Value {
        draft_schema(&DRAFT_KINDS)
    }

    fn system(&self) -> String {
        "You design one original element for an AI video: a character, location, prop, \
         product, outfit or style. Make it specific enough that every shot of it looks the \
         same. Never copy a known character, mascot, logo or real person; invent your own."
            .to_owned()
    }

    fn user(&self) -> String {
        match self.kind {
            Some(kind) => format!("Kind: {}.\nIdea: {}", kind.noun(), line(self.idea)),
            None => format!("Idea: {}", line(self.idea)),
        }
    }
}

/// Write an element from an idea.
///
/// # Errors
///
/// [`AgentError`] from the call or the reply; [`AgentError::Invalid`] for an empty draft.
pub async fn write_element(
    chat: &dyn ChatProvider,
    idea: &str,
    kind: Option<ElementKind>,
) -> Result<Draft, AgentError> {
    let reply = chat
        .complete_json(&WriteElement { idea, kind }.request())
        .await?;
    let draft = parse_reply::<WriteElement<'_>>(&reply.value)?.clipped();
    if draft.name.is_empty() {
        return Err(AgentError::Invalid("the element came back without a name"));
    }
    Ok(draft)
}

// ── the cast of a script ────────────────────────────────────────────────────

/// What a script needs, as a model read it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScriptCast {
    pub characters: Vec<Draft>,
    pub locations: Vec<Draft>,
    pub props: Vec<Draft>,
}

impl ScriptCast {
    /// Every draft with its kind, characters first, at most [`MAX_PER_KIND`] of each.
    #[must_use]
    pub fn drafts(self) -> Vec<(ElementKind, Draft)> {
        let tag = |kind: ElementKind, drafts: Vec<Draft>| {
            drafts
                .into_iter()
                .take(MAX_PER_KIND)
                .map(move |draft| (kind, draft.clipped()))
        };
        tag(ElementKind::Character, self.characters)
            .chain(tag(ElementKind::Location, self.locations))
            .chain(tag(ElementKind::Prop, self.props))
            .filter(|(_, draft)| !draft.name.is_empty())
            .collect()
    }
}

/// Pull the characters, locations and props out of a script.
#[derive(Debug, Clone)]
pub struct ExtractCast<'a> {
    pub script: &'a str,
}

impl Prompt for ExtractCast<'_> {
    type Output = ScriptCast;
    const TASK: ChatTask = ChatTask::ScriptWriting;
    const SCHEMA_NAME: &'static str = "element_script_cast_v1";

    fn schema(&self) -> Value {
        let entry = |kind: &str| draft_schema(&[kind]);
        object(vec![
            (
                "characters",
                list(
                    "Every character who appears or speaks, once each.",
                    entry("character"),
                    0,
                    MAX_PER_KIND,
                ),
            ),
            (
                "locations",
                list(
                    "Every place a scene happens, once each.",
                    entry("location"),
                    0,
                    MAX_PER_KIND,
                ),
            ),
            (
                "props",
                list(
                    "Objects the story needs to look the same in every shot: things held, used \
                     or shown more than once. Not furniture or background.",
                    entry("prop"),
                    0,
                    MAX_PER_KIND,
                ),
            ),
        ])
    }

    fn system(&self) -> String {
        "You read a script and list what must look the same in every shot: its characters, \
         its locations and its key props. Use what the script says about each. Where it says \
         nothing of looks, invent a plain look that fits, and keep it consistent. Use the \
         script's own names."
            .to_owned()
    }

    fn user(&self) -> String {
        format!("Script:\n{}", self.script.trim())
    }
}

/// Read a script's cast.
///
/// # Errors
///
/// [`AgentError`] from the call or the reply.
pub async fn extract_cast(
    chat: &dyn ChatProvider,
    script: &str,
) -> Result<Vec<(ElementKind, Draft)>, AgentError> {
    let reply = chat
        .complete_json(&ExtractCast { script }.request())
        .await?;
    Ok(parse_reply::<ExtractCast<'_>>(&reply.value)?.drafts())
}

/// A handle for `name` that is not in `taken`: `mina`, else `mina_2`, `mina_3`.
#[must_use]
pub fn free_handle(name: &str, taken: &[String]) -> Handle {
    let base = Handle::suggest(name);
    let mut handle = base.clone();
    let mut n = 1;
    while taken.iter().any(|known| known == handle.as_str()) {
        n += 1;
        handle = base.numbered(n);
    }
    handle
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prompt::transcript;

    fn score(index: usize, view: &str, sharpness: u8, occlusion: u8) -> PhotoScore {
        PhotoScore {
            index,
            view: view.to_owned(),
            sharpness,
            occlusion,
            one_subject: true,
            note: String::new(),
        }
    }

    fn photos(n: usize) -> Vec<String> {
        (1..=n)
            .map(|i| format!("https://cdn.example.com/p{i}.jpg"))
            .collect()
    }

    #[test]
    fn the_sheet_prompts_are_studio_model_sheets() {
        let rendered = [
            sheet_prompt(
                ElementKind::Character,
                "Mina",
                "a tall woman in a yellow raincoat",
                Some("photoreal studio photography"),
                2,
            ),
            sheet_prompt(
                ElementKind::Location,
                "The laundromat",
                "a 24-hour laundromat at 3am",
                None,
                0,
            ),
            sheet_prompt(
                ElementKind::Product,
                "Thermos",
                "a matte black thermos",
                None,
                1,
            ),
            sheet_prompt(
                ElementKind::Outfit,
                "Raincoat",
                "a yellow raincoat",
                None,
                0,
            ),
            sheet_prompt(ElementKind::Style, "Noir ink", "heavy blacks", None, 0),
        ]
        .into_iter()
        .map(|prompt| prompt.expect("a visual kind has a sheet"))
        .collect::<Vec<_>>()
        .join("\n\n");
        insta::assert_snapshot!("sheet_prompts", rendered);
        assert_eq!(sheet_prompt(ElementKind::Voice, "V", "", None, 0), None);
    }

    #[test]
    fn the_pack_takes_the_best_photo_of_each_view_then_the_rest() {
        let ranking = PhotoRanking {
            photos: vec![
                score(1, "front", 4, 6),
                score(2, "front", 9, 0),
                score(3, "three_quarter", 8, 1),
                score(4, "other", 9, 0),
                score(5, "back", 2, 9),
                score(9, "side", 10, 0),
            ],
            description: "A woman in a yellow raincoat.".to_owned(),
        };
        let pack = pick_views(ElementKind::Character, &photos(5), &ranking);
        let got: Vec<(View, &str)> = pack
            .iter()
            .map(|image| (image.view, image.url.as_str()))
            .collect();
        assert_eq!(
            got,
            [
                (View::Front, "https://cdn.example.com/p2.jpg"),
                (View::ThreeQuarter, "https://cdn.example.com/p3.jpg"),
                (View::Photo, "https://cdn.example.com/p4.jpg"),
                (View::Photo, "https://cdn.example.com/p1.jpg"),
            ]
        );
    }

    #[test]
    fn a_pack_never_holds_more_than_its_limit() {
        let ranking = PhotoRanking {
            photos: (1..=20).map(|i| score(i, "other", 9, 0)).collect(),
            description: String::new(),
        };
        assert_eq!(
            pick_views(ElementKind::Product, &photos(20), &ranking).len(),
            MAX_PACK
        );
    }

    #[test]
    fn the_prompts_are_snapshotted() {
        let urls = photos(3);
        let ranked = RankPhotos {
            kind: ElementKind::Character,
            photos: &urls,
        }
        .request();
        insta::assert_snapshot!("rank_photos_prompt", transcript(&ranked));
        let check = CheckLikeness {
            kind: ElementKind::Character,
            name: "Mina",
            identity: 2,
        }
        .request();
        insta::assert_snapshot!("check_likeness_prompt", transcript(&check));
        let write = WriteElement {
            idea: "a grumpy lighthouse keeper cat",
            kind: Some(ElementKind::Character),
        }
        .request();
        insta::assert_snapshot!("write_element_prompt", transcript(&write));
        let cast = ExtractCast {
            script: "INT. KITCHEN - NIGHT\nMINA pours tea into the RED MUG.",
        }
        .request();
        insta::assert_snapshot!("extract_cast_prompt", transcript(&cast));
    }

    #[test]
    fn a_script_cast_is_clipped_and_kinded() {
        let draft = |name: &str| Draft {
            kind: "character".to_owned(),
            name: name.to_owned(),
            description: "x".repeat(MAX_DESCRIPTION + 50),
            persona: String::new(),
            tags: vec!["Hero".to_owned(); 20],
        };
        let cast = ScriptCast {
            characters: vec![draft("Mina"), draft("  ")],
            locations: vec![draft("Kitchen")],
            props: (0..20).map(|i| draft(&format!("Mug {i}"))).collect(),
        };
        let drafts = cast.drafts();
        assert_eq!(drafts.len(), 1 + 1 + MAX_PER_KIND);
        assert_eq!(drafts[0].0, ElementKind::Character);
        assert_eq!(drafts[1].0, ElementKind::Location);
        assert_eq!(drafts[0].1.description.chars().count(), MAX_DESCRIPTION);
        assert_eq!(drafts[0].1.tags.len(), looptake_core::element::MAX_TAGS);
        assert_eq!(
            Draft {
                kind: "voice".to_owned(),
                ..draft("x")
            }
            .kind_or(ElementKind::Prop),
            ElementKind::Prop
        );
    }

    #[test]
    fn a_free_handle_is_numbered_past_the_taken_ones() {
        let taken = vec!["mina".to_owned(), "mina_2".to_owned()];
        assert_eq!(free_handle("Mina", &taken).as_str(), "mina_3");
        assert_eq!(free_handle("Kitchen", &taken).as_str(), "kitchen");
    }
}
