//! `@mentions`: find them in a prompt, and turn them into prompt text and reference images.
//!
//! The one parser and resolver every surface uses: the Lab, the Director, apps, productions, the
//! API and MCP. [`mentions`] finds `@handle` (not inside an email or a URL; `\@` writes a literal
//! `@`). [`compose`] replaces each mention with the element's name, adds a block that describes
//! every element mentioned, and picks the reference images the model can take: the most useful
//! views first, one element at a time, so every element gets its best view before any gets a
//! second.

use std::ops::Range;

use crate::catalog::{CatalogModel, ModelKind};
use crate::consent::{ConsentStatus, permits_new_render};
use crate::ids::ElementId;

use super::{ElementBody, ElementKind, Handle, View, is_handle};

/// The most views of one element a run receives: more of one face crowds out the others.
pub const MAX_VIEWS_PER_ELEMENT: usize = 3;

/// One `@handle` in a text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mention {
    /// The handle, lowercase, without its `@`.
    pub handle: String,
    /// Where `@handle` is, in bytes.
    pub range: Range<usize>,
}

/// A piece of a text: as written, or a mention.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Piece<'a> {
    Text(&'a str),
    Mention(Mention),
}

/// Characters that, right before an `@`, make it part of a word, an address or a path.
fn joins(previous: char) -> bool {
    previous.is_alphanumeric() || matches!(previous, '_' | '/' | '.' | '@' | '-' | '+' | '=' | '&')
}

/// Split a text into plain runs and mentions. `\@` is a literal `@`: its backslash is dropped.
fn pieces(text: &str) -> Vec<Piece<'_>> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut previous: Option<char> = None;
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        if c == '\\' && chars.peek().is_some_and(|&(_, next)| next == '@') {
            out.push(Piece::Text(&text[start..at]));
            start = at + 1;
            chars.next();
            previous = Some('@');
            continue;
        }
        if c == '@' && !previous.is_some_and(joins) {
            let rest = &text[at + 1..];
            let len = rest
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(rest.len());
            let word = rest[..len].to_ascii_lowercase();
            let ends_cleanly = !rest[len..].starts_with(char::is_alphanumeric);
            if is_handle(&word) && ends_cleanly {
                out.push(Piece::Text(&text[start..at]));
                let end = at + 1 + len;
                out.push(Piece::Mention(Mention {
                    handle: word,
                    range: at..end,
                }));
                start = end;
                // Skip the handle's characters.
                while chars.peek().is_some_and(|&(index, _)| index < end) {
                    chars.next();
                }
                previous = text[..end].chars().next_back();
                continue;
            }
        }
        previous = Some(c);
    }
    out.push(Piece::Text(&text[start..]));
    out.retain(|piece| !matches!(piece, Piece::Text("")));
    out
}

/// Every mention in a text, in order.
#[must_use]
pub fn mentions(text: &str) -> Vec<Mention> {
    pieces(text)
        .into_iter()
        .filter_map(|piece| match piece {
            Piece::Mention(mention) => Some(mention),
            Piece::Text(_) => None,
        })
        .collect()
}

/// The distinct handles a text mentions, in order of first mention.
#[must_use]
pub fn handles(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for mention in mentions(text) {
        if !out.contains(&mention.handle) {
            out.push(mention.handle);
        }
    }
    out
}

/// What a model makes, for choosing views.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Medium {
    /// A still: a full model sheet carries every view in one reference.
    Image,
    /// A clip: separate front and three-quarter views hold a face through motion.
    Video,
    /// Sound or text: no pictures.
    Sound,
}

impl Medium {
    /// The medium of a catalog kind.
    #[must_use]
    pub const fn of(kind: ModelKind) -> Self {
        match kind {
            ModelKind::Image => Self::Image,
            ModelKind::Video | ModelKind::Edit | ModelKind::Avatar | ModelKind::Upscale => {
                Self::Video
            }
            ModelKind::Speech | ModelKind::Transcription | ModelKind::Music => Self::Sound,
        }
    }
}

/// The pictures a run may still attach, and what it makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target {
    pub medium: Medium,
    /// Reference images the run's models all take, at most.
    pub max_references: usize,
    /// References the caller attached already; they come first and count against the limit.
    pub taken: usize,
}

impl Target {
    /// The target for a run on `models`: the smallest reference limit among them, zero when one
    /// takes no references. The medium is the first model's.
    #[must_use]
    pub fn for_models(models: &[&CatalogModel], taken: usize) -> Self {
        let medium = models
            .first()
            .map_or(Medium::Sound, |model| Medium::of(model.kind));
        let max_references = models
            .iter()
            .map(|model| {
                if model.accepts("reference") {
                    model.max_references as usize
                } else {
                    0
                }
            })
            .min()
            .unwrap_or(0);
        Self {
            medium,
            max_references,
            taken,
        }
    }
}

/// What the composer knows of one element: the version to use and whether it may be rendered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cast {
    pub id: ElementId,
    pub handle: Handle,
    pub kind: ElementKind,
    pub version: i32,
    pub body: ElementBody,
    /// `None` for an element with no likeness to consent to.
    pub consent: Option<ConsentStatus>,
}

/// One reference image the composer attached.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Attached {
    /// Its number among the run's references, from 1, counting those the caller attached.
    pub index: usize,
    pub view: View,
    pub url: String,
}

/// One element a prompt used.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Used {
    pub id: ElementId,
    pub handle: String,
    pub name: String,
    pub kind: ElementKind,
    pub version: i32,
    pub references: Vec<Attached>,
    /// Useful views left out, because the models take no more references.
    pub left_out: usize,
}

/// A composed prompt.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Composition {
    /// The text to send.
    pub prompt: String,
    /// The reference URLs to attach after the caller's own, in order.
    pub references: Vec<String>,
    /// Every element mentioned, in order of first mention.
    pub elements: Vec<Used>,
    /// Handles with no element: left in the text as written.
    pub unknown: Vec<String>,
}

/// Why a prompt cannot be composed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ComposeError {
    /// A mentioned element is the likeness of a real person whose consent was withdrawn or
    /// refused.
    #[error("@{0} may not be used: consent to this likeness was withdrawn or refused.")]
    Consent(String),
}

/// The views worth attaching for an element of `kind`, most useful first. A view not listed is
/// never attached: a back view does not help a location.
#[must_use]
pub const fn preference(kind: ElementKind, medium: Medium) -> &'static [View] {
    use View::{
        Back, Detail, Expression, Face, Front, Mood, Photo, Sheet, Side, ThreeQuarter, Wide,
    };
    match (kind, medium) {
        (_, Medium::Sound) | (ElementKind::Voice, _) => &[],
        (ElementKind::Character | ElementKind::Outfit, Medium::Video) => &[
            Front,
            ThreeQuarter,
            Face,
            Side,
            Photo,
            Sheet,
            Back,
            Expression,
        ],
        (ElementKind::Character | ElementKind::Outfit, Medium::Image) => &[
            Sheet,
            Front,
            Face,
            ThreeQuarter,
            Photo,
            Side,
            Back,
            Expression,
        ],
        (ElementKind::Location, _) => &[Wide, Sheet, Photo, Front, Detail, ThreeQuarter, Side],
        (ElementKind::Prop | ElementKind::Product, _) => {
            &[Front, ThreeQuarter, Sheet, Photo, Detail, Side, Back]
        }
        (ElementKind::Style, _) => &[Mood, Sheet, Photo, Detail, Wide],
    }
}

/// One element's images in the order they should be attached.
fn ranked(cast: &Cast, medium: Medium) -> Vec<&super::ElementImage> {
    let order = preference(cast.kind, medium);
    let mut images: Vec<(usize, usize, &super::ElementImage)> = cast
        .body
        .images
        .iter()
        .enumerate()
        .filter_map(|(at, image)| {
            order
                .iter()
                .position(|view| *view == image.view)
                .map(|rank| (rank, at, image))
        })
        .collect();
    images.sort_by_key(|(rank, at, _)| (*rank, *at));
    let mut seen: Vec<&str> = Vec::new();
    images
        .into_iter()
        .map(|(_, _, image)| image)
        .filter(|image| {
            let fresh = !seen.contains(&image.url.as_str());
            seen.push(&image.url);
            fresh
        })
        .take(MAX_VIEWS_PER_ELEMENT)
        .collect()
}

/// `image 3`, `images 1 and 2`, `images 1, 2 and 3`.
fn numbered(indices: &[usize]) -> String {
    match indices {
        [] => String::new(),
        [one] => format!("reference image {one}"),
        [init @ .., last] => {
            let init: Vec<String> = init.iter().map(ToString::to_string).collect();
            format!("reference images {} and {last}", init.join(", "))
        }
    }
}

/// Compose a prompt: mentions become names, a block describes each element, and the most useful
/// views are attached within the target's limit.
///
/// `cast` holds the elements the caller found for the text's handles; a handle with none stays as
/// written and is listed in [`Composition::unknown`].
///
/// # Errors
///
/// [`ComposeError::Consent`] when a mentioned element's likeness may not be rendered.
pub fn compose(text: &str, cast: &[Cast], target: Target) -> Result<Composition, ComposeError> {
    let pieces = pieces(text);
    let mut order: Vec<&Cast> = Vec::new();
    let mut unknown: Vec<String> = Vec::new();
    let mut prompt = String::with_capacity(text.len());
    for piece in &pieces {
        match piece {
            Piece::Text(text) => prompt.push_str(text),
            Piece::Mention(mention) => {
                if let Some(found) = cast.iter().find(|c| c.handle.as_str() == mention.handle) {
                    if !permits_new_render(found.consent) {
                        return Err(ComposeError::Consent(mention.handle.clone()));
                    }
                    prompt.push_str(&found.body.name);
                    if !order.iter().any(|seen| seen.id == found.id) {
                        order.push(found);
                    }
                } else {
                    prompt.push('@');
                    prompt.push_str(&mention.handle);
                    if !unknown.contains(&mention.handle) {
                        unknown.push(mention.handle.clone());
                    }
                }
            }
        }
    }

    // Round robin: every element's best view, then every element's second, within the budget.
    let candidates: Vec<Vec<&super::ElementImage>> =
        order.iter().map(|c| ranked(c, target.medium)).collect();
    let mut budget = target.max_references.saturating_sub(target.taken);
    let mut chosen: Vec<Vec<Attached>> = vec![Vec::new(); order.len()];
    let mut references: Vec<String> = Vec::new();
    let rounds = candidates.iter().map(Vec::len).max().unwrap_or(0);
    'rounds: for round in 0..rounds {
        for (slot, images) in candidates.iter().enumerate() {
            let Some(image) = images.get(round) else {
                continue;
            };
            if budget == 0 {
                break 'rounds;
            }
            if references.contains(&image.url) {
                continue;
            }
            references.push(image.url.clone());
            chosen[slot].push(Attached {
                index: target.taken + references.len(),
                view: image.view,
                url: image.url.clone(),
            });
            budget -= 1;
        }
    }

    let mut lines: Vec<String> = Vec::new();
    let mut elements: Vec<Used> = Vec::new();
    for ((element, attached), candidates) in order.iter().zip(chosen).zip(&candidates) {
        let indices: Vec<usize> = attached.iter().map(|a| a.index).collect();
        let mut head = format!("{} ({}", element.body.name, element.kind.noun());
        if !indices.is_empty() {
            head.push_str(", ");
            head.push_str(&numbered(&indices));
        }
        head.push(')');
        let mut body = element
            .body
            .description
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if !element.body.palette.is_empty() {
            if !body.is_empty() && !body.ends_with('.') {
                body.push('.');
            }
            if !body.is_empty() {
                body.push(' ');
            }
            body.push_str("Palette: ");
            body.push_str(&element.body.palette.join(", "));
            body.push('.');
        }
        lines.push(if body.is_empty() {
            format!("- {head}")
        } else {
            format!("- {head}: {body}")
        });
        elements.push(Used {
            id: element.id,
            handle: element.handle.as_str().to_owned(),
            name: element.body.name.clone(),
            kind: element.kind,
            version: element.version,
            left_out: candidates.len() - attached.len(),
            references: attached,
        });
    }
    let mut prompt = prompt.trim().to_owned();
    if !lines.is_empty() {
        prompt.push_str("\n\nElements:\n");
        prompt.push_str(&lines.join("\n"));
    }
    Ok(Composition {
        prompt,
        references,
        elements,
        unknown,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::element::ElementImage;
    use pretty_assertions::assert_eq;

    fn image(view: View, url: &str) -> ElementImage {
        ElementImage {
            url: format!("https://cdn.example.com/{url}.png"),
            view,
            label: None,
        }
    }

    fn element(handle: &str, kind: ElementKind, name: &str, images: Vec<ElementImage>) -> Cast {
        Cast {
            id: ElementId::from_uuid(crate::stable_uuid("test", handle)),
            handle: Handle::parse(handle).expect("handle"),
            kind,
            version: 1,
            body: ElementBody {
                name: name.to_owned(),
                description: format!("{name}, as described."),
                images,
                ..ElementBody::default()
            },
            consent: None,
        }
    }

    fn mina() -> Cast {
        element(
            "mina",
            ElementKind::Character,
            "Mina",
            vec![
                image(View::Sheet, "mina-sheet"),
                image(View::Back, "mina-back"),
                image(View::ThreeQuarter, "mina-34"),
                image(View::Front, "mina-front"),
                image(View::Face, "mina-face"),
            ],
        )
    }

    fn kitchen() -> Cast {
        element(
            "kitchen",
            ElementKind::Location,
            "The kitchen",
            vec![
                image(View::Wide, "kitchen-wide"),
                image(View::Detail, "kitchen-tiles"),
            ],
        )
    }

    fn mug() -> Cast {
        element(
            "mug",
            ElementKind::Prop,
            "The red mug",
            vec![image(View::Front, "mug")],
        )
    }

    fn handles_of(text: &str) -> Vec<String> {
        mentions(text).into_iter().map(|m| m.handle).collect()
    }

    #[test]
    fn mentions_are_found_and_addresses_are_not() {
        assert_eq!(
            handles_of("@Mina in @kitchen, holding @mug."),
            ["mina", "kitchen", "mug"]
        );
        assert_eq!(handles_of("(@mina) and \"@mug\""), ["mina", "mug"]);
        for none in [
            "mail mina@example.com",
            "https://example.com/@mina",
            "@m alone",
            "@1mina",
            "@minaé",
            "a@@mina",
            "\\@mina is literal",
            "",
        ] {
            assert_eq!(handles_of(none), Vec::<String>::new(), "{none}");
        }
        assert_eq!(handles(" @mina @Mina @mug"), ["mina", "mug"]);
        let ranges: Vec<Range<usize>> =
            mentions("hi @mina!").into_iter().map(|m| m.range).collect();
        assert_eq!(ranges.len(), 1);
        assert_eq!(ranges[0], 3..8);
    }

    #[test]
    fn a_mention_after_unicode_text_keeps_its_byte_range() {
        let text = "café @mina";
        let found = mentions(text);
        assert_eq!(found.len(), 1);
        assert_eq!(&text[found[0].range.clone()], "@mina");
    }

    #[test]
    fn a_prompt_is_composed_with_names_a_block_and_references() {
        let target = Target {
            medium: Medium::Video,
            max_references: 4,
            taken: 0,
        };
        let composed = compose(
            "@mina in @kitchen holding @mug, \\@home",
            &[mina(), kitchen(), mug()],
            target,
        )
        .expect("composed");
        assert_eq!(
            composed.prompt,
            "Mina in The kitchen holding The red mug, @home\n\nElements:\n\
             - Mina (character, reference images 1 and 4): Mina, as described.\n\
             - The kitchen (location, reference image 2): The kitchen, as described.\n\
             - The red mug (prop, reference image 3): The red mug, as described."
        );
        assert_eq!(
            composed.references,
            [
                "https://cdn.example.com/mina-front.png",
                "https://cdn.example.com/kitchen-wide.png",
                "https://cdn.example.com/mug.png",
                "https://cdn.example.com/mina-34.png",
            ]
        );
        assert_eq!(composed.elements[0].left_out, 1);
        assert_eq!(composed.elements[1].left_out, 1);
        assert!(composed.unknown.is_empty());
    }

    #[test]
    fn a_video_model_gets_front_and_three_quarter_and_an_image_model_the_sheet() {
        let video = compose(
            "@mina waves",
            &[mina()],
            Target {
                medium: Medium::Video,
                max_references: 2,
                taken: 0,
            },
        )
        .expect("video");
        let views: Vec<View> = video.elements[0]
            .references
            .iter()
            .map(|a| a.view)
            .collect();
        assert_eq!(views, [View::Front, View::ThreeQuarter]);

        let still = compose(
            "@mina waves",
            &[mina()],
            Target {
                medium: Medium::Image,
                max_references: 1,
                taken: 0,
            },
        )
        .expect("image");
        assert_eq!(still.elements[0].references[0].view, View::Sheet);
    }

    #[test]
    fn the_limit_counts_the_callers_own_references_and_never_goes_over() {
        for (max, taken, expected) in [(4, 3, 1), (4, 4, 0), (0, 0, 0), (2, 5, 0), (14, 0, 3)] {
            let composed = compose(
                "@mina",
                &[mina()],
                Target {
                    medium: Medium::Video,
                    max_references: max,
                    taken,
                },
            )
            .expect("composed");
            assert_eq!(
                composed.references.len(),
                expected,
                "max {max}, taken {taken}"
            );
            if let Some(first) = composed.elements[0].references.first() {
                assert_eq!(first.index, taken + 1);
            }
        }
    }

    #[test]
    fn unknown_handles_stay_as_written_and_are_reported() {
        let composed = compose(
            "@ghost meets @mina and @ghost",
            &[mina()],
            Target {
                medium: Medium::Sound,
                max_references: 0,
                taken: 0,
            },
        )
        .expect("composed");
        assert!(composed.prompt.starts_with("@ghost meets Mina and @ghost"));
        assert_eq!(composed.unknown, ["ghost"]);
        assert!(composed.references.is_empty());
    }

    #[test]
    fn a_withdrawn_likeness_is_refused() {
        let mut real = mina();
        real.consent = Some(ConsentStatus::Withdrawn);
        assert_eq!(
            compose(
                "@mina",
                &[real.clone()],
                Target {
                    medium: Medium::Image,
                    max_references: 1,
                    taken: 0
                }
            ),
            Err(ComposeError::Consent("mina".to_owned()))
        );
        real.consent = Some(ConsentStatus::Attested);
        assert!(
            compose(
                "@mina",
                &[real],
                Target {
                    medium: Medium::Image,
                    max_references: 1,
                    taken: 0
                }
            )
            .is_ok()
        );
    }

    #[test]
    fn a_style_carries_its_palette_and_a_text_without_mentions_is_unchanged() {
        let mut style = element("noir", ElementKind::Style, "Noir ink", vec![]);
        style.body.palette = vec!["#000000".to_owned(), "#ffffff".to_owned()];
        let composed = compose(
            "A street, @noir",
            &[style],
            Target {
                medium: Medium::Image,
                max_references: 2,
                taken: 0,
            },
        )
        .expect("composed");
        assert!(
            composed.prompt.ends_with(
                "- Noir ink (style): Noir ink, as described. Palette: #000000, #ffffff."
            )
        );
        let plain = compose(
            "  A street at night  ",
            &[],
            Target {
                medium: Medium::Image,
                max_references: 2,
                taken: 0,
            },
        )
        .expect("plain");
        assert_eq!(plain.prompt, "A street at night");
        assert!(plain.elements.is_empty());
    }

    #[test]
    fn the_target_takes_the_smallest_limit_of_the_runs_models() {
        let catalog = crate::Catalog::get();
        let models: Vec<&CatalogModel> = catalog
            .of_kind(ModelKind::Video)
            .filter(|model| model.accepts("reference"))
            .take(3)
            .collect();
        let target = Target::for_models(&models, 1);
        let least = models
            .iter()
            .map(|m| m.max_references as usize)
            .min()
            .unwrap_or(0);
        assert_eq!(target.max_references, least);
        assert_eq!(target.medium, Medium::Video);
        assert_eq!(target.taken, 1);
        assert_eq!(Target::for_models(&[], 0).max_references, 0);
    }
}
