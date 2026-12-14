//! Render a deck or a composition to an MP4 and a poster PNG on this machine.
//!
//! The same path a render job takes ([`render_deck`] into [`FfmpegEncoder`], media through
//! [`DirectoryMedia`], sound levelled by the encoder), with no database, queue or storage. For
//! showcase videos, and for watching a renderer change before it ships. Needs `ffmpeg` on `PATH`.
//!
//! ```sh
//! # A composition: a format and its copy as JSON.
//! cargo run --release -p looptake-render --example render -- \
//!     --format statvideo --input crates/render/examples/statvideo.json --out /tmp/stat.mp4
//!
//! # A stored deck with its media, narration, burned-in captions and a music bed.
//! cargo run --release -p looptake-render --example render -- \
//!     --deck deck.json --media ./media --voice voice.wav --words words.json \
//!     --music bed.mp3 --out /tmp/deck.mp4
//!
//! # A composition with a cutaway: footage.mp4 behind the deck from 2.5 s to 5 s.
//! cargo run --release -p looptake-render --example render -- \
//!     --format listicle --input crates/render/examples/listicle.json --media ./media \
//!     --clip footage.mp4@2.5-5 --out /tmp/listicle.mp4
//! ```
//!
//! - `--deck FILE`: a deck as JSON. Or, instead:
//! - `--format NAME --input FILE`: a composition, as the format name (`listicle`, `statvideo`,
//!   `slideshow`, …) and its copy as JSON (the format's `Input`);
//!   - `--theme FILE`: the palette, `{"bg": "#…", "fg": "#…", "accent": "#…"}`. Default: house;
//!   - `--still NAME`: a file in the media directory to put behind the composition, pushed in.
//!     Repeat it to give each slide its own still, in slide order; slides past the last still
//!     show the background.
//! - `--clip NAME@START-END`: a clip in the media directory laid behind the deck from `START` to
//!   `END` seconds (`2.5`), as a B-roll cutaway is: from half a second into the clip, under a
//!   scrim, splitting the slides it starts or ends inside. Repeat it for more. With `--words`, the
//!   times are after the deck is anchored to them.
//! - `--media DIR`: where the deck's media sources are, as paths relative to `DIR`. Images and
//!   clips alike; a clip's frames are decoded by `ffmpeg`. Default: `.`.
//! - `--voice FILE`: narration, levelled to dialog loudness.
//! - `--music FILE`: a music bed, looped to the deck and set under the voice.
//! - `--words FILE`: word timings, `[{"text": "Ship", "startMs": 0, "endMs": 320}, …]`, burned
//!   in as captions. A composition is also anchored to them as a render job anchors it to its
//!   voice-over: slides and delayed boxes land on the words that name them, and the deck ends just
//!   after the last word. Without it a composition has no captions and keeps its reading-rate
//!   timing.
//! - `--no-sfx`: no sound effects. A composition has them on; a deck has them as it says.
//! - `--scale N`: percent of the native resolution, for a quick look. Default: 100.
//! - `--save-deck FILE`: also write the deck as JSON, to edit it (slide times, media) and render it
//!   again with `--deck`.
//! - `--out FILE`: the MP4. The poster goes next to it, as the same name with `.png`.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::str::FromStr as _;

use looptake_core::deck::{Background, Deck, Fit, Media, Motion};
use looptake_core::speech::{TimingError, WordTiming};
use looptake_core::{Format, Palette};
use looptake_render::assets::referenced_sources;
use looptake_render::compose::{
    ComposeError, Composition, Cutaway, Options, Theme, anchor_to_speech, place_cutaway,
};
use looptake_render::{
    AudioInput, AudioKind, CaptionScript, ClipError, ClipTool as _, DirectoryMedia, FfmpegClipTool,
    FfmpegEncoder, FfmpegFootage, FontError, FontSet, RenderAssets, RenderError, render_deck,
};

const USAGE: &str = "usage: render (--deck FILE | --format NAME --input FILE [--theme FILE] \
                     [--still NAME]...) [--clip NAME@START-END]... [--media DIR] [--voice FILE] \
                     [--music FILE] [--words FILE] [--no-sfx] [--scale N] [--save-deck FILE] --out FILE";

/// Where in a `--clip` playback starts, as for a generated B-roll clip: its first frames are
/// often still.
const CLIP_TRIM_MS: u32 = 500;

/// Why the tool stopped.
#[derive(Debug, thiserror::Error)]
enum ToolError {
    #[error("{0}\n{USAGE}")]
    Usage(String),
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{path}: {source}")]
    Json {
        path: PathBuf,
        source: serde_json::Error,
    },
    #[error(transparent)]
    Compose(#[from] ComposeError),
    #[error(transparent)]
    Render(#[from] RenderError),
    #[error("the word timings: {0}")]
    Words(#[from] TimingError),
    #[error("the music mix: {0}")]
    Mix(#[from] ClipError),
    #[error(transparent)]
    Fonts(#[from] FontError),
    #[error("`--clip {0}` does not fit the deck")]
    Clip(String),
}

/// Where the deck comes from.
#[derive(Debug)]
enum Source {
    Deck(PathBuf),
    Composition {
        format: Format,
        input: PathBuf,
        theme: Option<PathBuf>,
        stills: Vec<String>,
    },
}

#[derive(Debug)]
struct Args {
    source: Source,
    clips: Vec<Cutaway>,
    media: PathBuf,
    voice: Option<PathBuf>,
    music: Option<PathBuf>,
    words: Option<PathBuf>,
    no_sfx: bool,
    scale: u32,
    save_deck: Option<PathBuf>,
    out: PathBuf,
}

/// Seconds as written (`2`, `2.5`, `2.125`) to milliseconds, without a float.
fn millis(text: &str) -> Option<u32> {
    let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
    if fraction.len() > 3 || !fraction.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let whole: u32 = whole.parse().ok()?;
    let fraction: u32 = format!("{fraction:0<3}").parse().ok()?;
    whole.checked_mul(1_000)?.checked_add(fraction)
}

/// `NAME@START-END`, in seconds.
fn clip(text: &str) -> Result<Cutaway, ToolError> {
    let bad = || ToolError::Usage(format!("`--clip {text}` is not NAME@START-END in seconds"));
    let (name, times) = text.rsplit_once('@').ok_or_else(bad)?;
    let (start, end) = times.split_once('-').ok_or_else(bad)?;
    let (start_ms, end_ms) = millis(start).zip(millis(end)).ok_or_else(bad)?;
    if name.is_empty() || start_ms >= end_ms {
        return Err(bad());
    }
    Ok(Cutaway {
        src: name.to_owned(),
        trim_ms: CLIP_TRIM_MS,
        start_ms,
        end_ms,
    })
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<Args, ToolError> {
    let (mut deck, mut format, mut input, mut theme) = (None, None, None, None);
    let mut stills = Vec::new();
    let mut clips = Vec::new();
    let (mut media, mut voice, mut music, mut words, mut out) = (None, None, None, None, None);
    let mut scale = 100;
    let mut save_deck = None;
    let mut no_sfx = false;
    while let Some(flag) = args.next() {
        let mut value = || {
            args.next()
                .ok_or_else(|| ToolError::Usage(format!("`{flag}` needs a value")))
        };
        match flag.as_str() {
            "--deck" => deck = Some(PathBuf::from(value()?)),
            "--format" => {
                let name = value()?;
                format = Some(
                    Format::from_str(&name)
                        .map_err(|_| ToolError::Usage(format!("no format `{name}`")))?,
                );
            }
            "--input" => input = Some(PathBuf::from(value()?)),
            "--theme" => theme = Some(PathBuf::from(value()?)),
            "--still" => stills.push(value()?),
            "--clip" => clips.push(clip(&value()?)?),
            "--media" => media = Some(PathBuf::from(value()?)),
            "--voice" => voice = Some(PathBuf::from(value()?)),
            "--music" => music = Some(PathBuf::from(value()?)),
            "--words" => words = Some(PathBuf::from(value()?)),
            "--no-sfx" => no_sfx = true,
            "--scale" => {
                let text = value()?;
                scale = text
                    .parse()
                    .ok()
                    .filter(|n| (1..=100).contains(n))
                    .ok_or_else(|| ToolError::Usage(format!("`--scale {text}` is not 1 to 100")))?;
            }
            "--save-deck" => save_deck = Some(PathBuf::from(value()?)),
            "--out" => out = Some(PathBuf::from(value()?)),
            other => return Err(ToolError::Usage(format!("unknown option `{other}`"))),
        }
    }
    let source = match (deck, format, input) {
        (Some(deck), None, None) if theme.is_none() && stills.is_empty() => Source::Deck(deck),
        (None, Some(format), Some(input)) => Source::Composition {
            format,
            input,
            theme,
            stills,
        },
        _ => {
            return Err(ToolError::Usage(
                "give `--deck`, or `--format` with `--input`".to_owned(),
            ));
        }
    };
    Ok(Args {
        source,
        clips,
        media: media.unwrap_or_else(|| PathBuf::from(".")),
        voice,
        music,
        words,
        no_sfx,
        scale,
        save_deck,
        out: out.ok_or_else(|| ToolError::Usage("`--out` is required".to_owned()))?,
    })
}

fn read(path: &Path) -> Result<Vec<u8>, ToolError> {
    std::fs::read(path).map_err(|source| ToolError::Io {
        path: path.to_owned(),
        source,
    })
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), ToolError> {
    std::fs::write(path, bytes).map_err(|source| ToolError::Io {
        path: path.to_owned(),
        source,
    })
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, ToolError> {
    serde_json::from_slice(&read(path)?).map_err(|source| ToolError::Json {
        path: path.to_owned(),
        source,
    })
}

/// The composition for `format`, from its copy.
fn composition(format: Format, input: &Path) -> Result<Composition, ToolError> {
    Ok(match format {
        Format::WallOfText => Composition::WallOfText(read_json(input)?),
        Format::Slideshow => Composition::Slideshow(read_json(input)?),
        Format::GreenScreen => Composition::GreenScreen(read_json(input)?),
        Format::Listicle => Composition::Listicle(read_json(input)?),
        Format::Ranking => Composition::Ranking(read_json(input)?),
        Format::SplitScreen => Composition::SplitScreen(read_json(input)?),
        Format::Grid2x2 => Composition::Grid2x2(read_json(input)?),
        Format::FadeIn => Composition::FadeIn(read_json(input)?),
        Format::AskMeAnything => Composition::AskMeAnything(read_json(input)?),
        Format::StatVideo => Composition::StatVideo(read_json(input)?),
        other => {
            return Err(ToolError::Usage(format!(
                "`{}` is produced by a media provider, not composed",
                other.as_str()
            )));
        }
    })
}

/// The deck to render. A composition is anchored to `words` when there are any.
fn deck(source: &Source, words: Option<&[WordTiming]>) -> Result<Deck, ToolError> {
    match source {
        Source::Deck(path) => read_json(path),
        Source::Composition {
            format,
            input,
            theme,
            stills,
        } => {
            let theme = match theme {
                Some(path) => Theme::from_palette(&read_json::<Palette>(path)?)?,
                None => Theme::looptake(),
            };
            let mut options = Options::for_format(*format);
            if words.is_none() {
                options = options.without_captions();
            }
            let mut deck = composition(*format, input)?.compose(&theme, &options)?;
            match stills.as_slice() {
                [] => {}
                [src] => {
                    deck.background = Background::Image {
                        src: src.clone(),
                        motion: Motion::PushIn,
                    };
                }
                many => {
                    for (slide, src) in deck.slides.iter_mut().zip(many) {
                        slide.media = Media::Image {
                            src: src.clone(),
                            fit: Fit::Cover,
                            motion: Motion::PushIn,
                        };
                    }
                }
            }
            if let Some(words) = words {
                let fitted = anchor_to_speech(&mut deck, words, 0);
                println!("anchored: {fitted:?}");
            }
            Ok(deck)
        }
    }
}

/// A scratch directory of its own, removed when the tool exits.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Result<Self, ToolError> {
        let path = std::env::temp_dir().join(format!("looptake-render-{}", std::process::id()));
        std::fs::create_dir_all(path.join("media")).map_err(|source| ToolError::Io {
            path: path.clone(),
            source,
        })?;
        Ok(Self(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A [`DirectoryMedia`] holding every source the deck names that exists under `dir`.
///
/// It stores files under the hash of their source string, so the plain names under `dir` are
/// copied in under those names. A source with no file is left out; the render reports it.
fn stage_media(deck: &Deck, dir: &Path, scratch: &Scratch) -> Result<DirectoryMedia, ToolError> {
    let media = DirectoryMedia::new(scratch.0.join("media"));
    for src in referenced_sources(deck) {
        let from = dir.join(&src);
        if from.is_file() {
            write(&media.path_for(&src), &read(&from)?)?;
        }
    }
    Ok(media)
}

/// The soundtrack: the voice alone, the music alone, or the music mixed under the voice.
async fn soundtrack(
    args: &Args,
    deck: &Deck,
    scratch: &Scratch,
) -> Result<Option<AudioInput>, ToolError> {
    let Some(music) = &args.music else {
        return Ok(args
            .voice
            .as_ref()
            .map(|voice| AudioInput::new(voice, AudioKind::Tts)));
    };
    let mixed = scratch.0.join("mix.wav");
    FfmpegClipTool::new("ffmpeg", &scratch.0)
        .mix_music(args.voice.as_deref(), music, deck.duration_ms, &mixed)
        .await?;
    let kind = if args.voice.is_some() {
        AudioKind::Mix
    } else {
        AudioKind::Track
    };
    Ok(Some(AudioInput::new(mixed, kind)))
}

async fn run(args: Args) -> Result<(), ToolError> {
    let scratch = Scratch::new()?;
    let words = match &args.words {
        Some(path) => Some(read_json::<Vec<WordTiming>>(path)?),
        None => None,
    };
    let mut deck = deck(&args.source, words.as_deref())?;
    if args.no_sfx {
        deck.sfx = false;
    }
    for cutaway in &args.clips {
        if !place_cutaway(&mut deck, cutaway) {
            return Err(ToolError::Clip(format!(
                "{}@{}-{} ms",
                cutaway.src, cutaway.start_ms, cutaway.end_ms
            )));
        }
    }
    if let Some(path) = &args.save_deck {
        let json = serde_json::to_vec_pretty(&deck).map_err(|source| ToolError::Json {
            path: path.clone(),
            source,
        })?;
        write(path, &json)?;
    }
    let media = stage_media(&deck, &args.media, &scratch)?;
    let fonts = FontSet::embedded()?;
    let script = match words {
        Some(words) => Some(CaptionScript::new(words)?),
        None => None,
    };

    let footage = FfmpegFootage::new("ffmpeg");
    let mut assets = RenderAssets::new(&fonts, &media)
        .with_footage(&footage)
        .at_scale(args.scale);
    if let Some(script) = &script {
        assets = assets.with_captions(script);
    }
    if let Some(audio) = soundtrack(&args, &deck, &scratch).await? {
        assets = assets.with_audio(audio);
    }

    let encoder = FfmpegEncoder::with_work_dir(&scratch.0);
    let started = std::time::Instant::now();
    let output = render_deck(&deck, &assets, &encoder).await?;
    let took = started.elapsed();
    write(&args.out, &output.video.bytes)?;
    let poster = args.out.with_extension("png");
    write(&poster, &output.poster.bytes)?;

    println!(
        "{}: {}x{}, {} frames at {} fps, {} ms",
        args.out.display(),
        output.spec.width,
        output.spec.height,
        output.spec.frame_count,
        output.spec.fps,
        output.video.duration_ms,
    );
    println!("{}: frame {}", poster.display(), output.poster.frame_index);
    println!("rendered in {:.2} s", took.as_secs_f64());
    for warning in &output.warnings {
        println!("warning: {warning}");
    }
    Ok(())
}

#[tokio::main]
async fn main() -> ExitCode {
    let result = match parse(std::env::args().skip(1)) {
        Ok(args) => run(args).await,
        Err(error) => Err(error),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("render: {error}");
            ExitCode::FAILURE
        }
    }
}
