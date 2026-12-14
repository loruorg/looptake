//! Deriving a brand context from a website, and proving the model did not make any of it up.
//!
//! The model returns each value proposition with the crawl sentence it came from, and
//! [`analyze_crawl`] keeps a claim only if that sentence is really on the site; dropped claims are
//! listed in [`BrandAnalysis::dropped`]. Inferred competitors are not grounded (sites rarely name
//! them), so they may steer keywords and angles but never appear in on-screen copy.

use chrono::{DateTime, Utc};
use looptake_core::{BrandContext, Clock, ContentAngle, Palette, WorkspaceId, is_hex_color};
use looptake_providers::{ChatProvider, SiteSource};
use looptake_render::color::parse_hex;
use serde_json::Value;

use crate::error::{AgentError, clip};
use crate::grounding::SiteEvidence;
use crate::prompt::{GROUNDING_RULE, Prompt, ask, list, object, text};
use looptake_core::ChatTask;

/// How much crawled text one extraction call is given, in characters: about the home, about and
/// pricing pages. This call runs on every workspace creation and monthly refresh.
pub const EXTRACTION_CORPUS_CHARS: usize = 12_000;

/// The most value propositions kept, however many the model returns. A longer list is a feature
/// table, not "most compelling first".
pub const MAX_VALUE_PROPS: usize = 5;

/// The most content angles kept.
pub const MAX_ANGLES: usize = 8;

/// One claim, with the sentence that supports it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroundedClaim {
    /// The claim, as the model phrased it.
    pub claim: String,
    /// The sentence from the crawl it came from, verbatim.
    pub source: String,
    /// Which page that sentence was on, when it could be located.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_url: Option<String>,
}

/// A derived brand context and the evidence behind it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrandAnalysis {
    /// The context itself. Already passed `BrandContext::validate`.
    pub context: BrandContext,
    /// Every kept claim with its citation, for the review screen and the audit trail.
    pub evidence: Vec<GroundedClaim>,
    /// Claims that cited something not on the site, and were therefore thrown away.
    pub dropped: Vec<GroundedClaim>,
    /// Fields the model said it could not fill from the text.
    pub omitted: Vec<String>,
    /// How many pages the crawl actually read.
    pub pages_read: usize,
}

impl BrandAnalysis {
    /// Whether anything was discarded for citing something absent. Logged as a metric.
    #[must_use]
    pub fn had_fabrications(&self) -> bool {
        !self.dropped.is_empty()
    }
}

/// Crawl a site and derive a brand context from it.
///
/// # Errors
///
/// [`AgentError::Crawl`] if the site cannot be read, [`AgentError::NothingToRead`] if it is empty
/// to a crawler, [`AgentError::Provider`] or [`AgentError::Schema`] if the model failed, or
/// [`AgentError::Brand`] if the result is not usable for generation.
pub async fn analyze_site(
    chat: &dyn ChatProvider,
    site: &dyn SiteSource,
    workspace_id: WorkspaceId,
    url: &str,
    clock: &dyn Clock,
) -> Result<BrandAnalysis, AgentError> {
    let snapshot = site.crawl(url).await?;
    let evidence = SiteEvidence::from_snapshot(&snapshot);
    if !evidence.is_readable() {
        return Err(AgentError::NothingToRead { url: clip(url, 96) });
    }
    let draft = ask(chat, &BrandExtractionPrompt::new(&evidence)).await?;
    analyze_crawl(&evidence, draft, workspace_id, clock.now())
}

/// Verify a model's draft against the crawl and assemble the context. Public so the grounding
/// rules can be tested without a provider or fetcher.
///
/// # Errors
///
/// [`AgentError::UngroundedClaim`] if every value proposition cited something absent (the caller
/// retries). [`AgentError::Brand`] if the assembled context is not usable.
pub fn analyze_crawl(
    crawl: &SiteEvidence,
    draft: BrandDraft,
    workspace_id: WorkspaceId,
    now: DateTime<Utc>,
) -> Result<BrandAnalysis, AgentError> {
    let mut evidence = Vec::new();
    let mut dropped = Vec::new();

    let mut value_props = Vec::new();
    for claim in draft.value_props {
        let grounded = GroundedClaim {
            source_url: crawl.source_url(&claim.source).map(ToOwned::to_owned),
            claim: claim.text.trim().to_owned(),
            source: claim.source.trim().to_owned(),
        };
        if grounded.claim.is_empty() {
            continue;
        }
        if crawl.supports(&grounded.source) {
            value_props.push(grounded.claim.clone());
            evidence.push(grounded);
        } else {
            dropped.push(grounded);
        }
        if value_props.len() >= MAX_VALUE_PROPS {
            break;
        }
    }

    if value_props.is_empty() && !dropped.is_empty() {
        let first = dropped
            .first()
            .map_or(String::new(), |claim| clip(&claim.claim, 96));
        return Err(AgentError::UngroundedClaim { claim: first });
    }

    let mut content_angles = Vec::new();
    for angle in draft.content_angles {
        let candidate = ContentAngle {
            title: angle.title.trim().to_owned(),
            premise: angle.premise.trim().to_owned(),
            proof: angle.proof.trim().to_owned(),
            audience_pain: angle.audience_pain.trim().to_owned(),
        };
        // An angle's `proof` goes on screen, so it is held to the same standard as a value prop.
        // An incomplete angle is dropped: one would make `BrandContext::validate` refuse the context.
        let proof_grounded = crawl.supports(&angle.proof_source);
        if candidate.is_complete() && proof_grounded {
            evidence.push(GroundedClaim {
                source_url: crawl.source_url(&angle.proof_source).map(ToOwned::to_owned),
                claim: candidate.proof.clone(),
                source: angle.proof_source.trim().to_owned(),
            });
            content_angles.push(candidate);
        } else if !candidate.proof.is_empty() && !proof_grounded {
            dropped.push(GroundedClaim {
                claim: candidate.proof.clone(),
                source: angle.proof_source.trim().to_owned(),
                source_url: None,
            });
        }
        if content_angles.len() >= MAX_ANGLES {
            break;
        }
    }

    let context = BrandContext {
        workspace_id,
        identity: draft.identity.trim().to_owned(),
        audience: draft.audience.trim().to_owned(),
        tone: draft.tone.trim().to_owned(),
        value_props,
        content_angles,
        keywords: clean_list(draft.keywords, 12),
        // Not grounded, on purpose — see the module header. Never allowed into on-screen copy.
        competitors: clean_list(draft.competitors, 8),
        palette: resolve_palette(draft.palette.as_ref(), crawl.palette()),
        logo_url: crawl.logo_url().map(ToOwned::to_owned),
        source_url: crawl.root_url().to_owned(),
        refreshed_at: now,
    };
    context.validate()?;

    Ok(BrandAnalysis {
        context,
        evidence,
        dropped,
        omitted: clean_list(draft.omitted, 12),
        pages_read: crawl.page_urls().len(),
    })
}

fn clean_list(values: Vec<String>, max: usize) -> Vec<String> {
    let mut seen = std::collections::BTreeSet::new();
    values
        .into_iter()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty() && seen.insert(value.to_lowercase()))
        .take(max)
        .collect()
}

/// Pick the palette: the model's reading of the site's CSS when legible, else the crawler's
/// [`suggest_palette`](looptake_providers::SiteSnapshot::suggest_palette), which prefers a named
/// brand variable over the most frequent colour.
fn resolve_palette(proposed: Option<&PaletteDraft>, scraped: &Palette) -> Palette {
    if let Some(draft) = proposed {
        let palette = Palette {
            bg: draft.bg.trim().to_ascii_lowercase(),
            fg: draft.fg.trim().to_ascii_lowercase(),
            accent: draft.accent.trim().to_ascii_lowercase(),
        };
        if palette.validate().is_ok() && has_readable_contrast(&palette) {
            return palette;
        }
    }
    if has_readable_contrast(scraped) {
        scraped.clone()
    } else {
        Palette::looptake()
    }
}

/// Whether type in `fg` is legible on `bg`. A crude luma gap, not WCAG contrast: it catches a
/// model setting `bg` and `fg` to the same brand colour.
fn has_readable_contrast(palette: &Palette) -> bool {
    let (Some(bg), Some(fg)) = (parse_hex(&palette.bg), parse_hex(&palette.fg)) else {
        return false;
    };
    bg.luminance().abs_diff(fg.luminance()) >= 90
}

// ---------------------------------------------------------------------------------------------
// The prompt.
// ---------------------------------------------------------------------------------------------

/// What the extraction call returns.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrandDraft {
    /// What the company is, in its own words.
    pub identity: String,
    /// Who it sells to.
    pub audience: String,
    /// How it speaks.
    pub tone: String,
    /// Reasons to buy, each with its citation.
    pub value_props: Vec<ClaimDraft>,
    /// Angles, each with a citation for its proof.
    pub content_angles: Vec<AngleDraft>,
    /// Terms the brand uses about itself.
    pub keywords: Vec<String>,
    /// Inferred competitors. Not grounded, and never allowed on screen.
    pub competitors: Vec<String>,
    /// The site's own colours, if the model could read them.
    #[serde(default)]
    pub palette: Option<PaletteDraft>,
    /// Fields the model could not fill from the text.
    #[serde(default)]
    pub omitted: Vec<String>,
}

/// One claim and the sentence behind it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaimDraft {
    /// The claim.
    pub text: String,
    /// The sentence from the supplied text it came from, verbatim.
    pub source: String,
}

/// One angle. `proof` is what ends up on screen, so it carries its own citation.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AngleDraft {
    /// The angle in a few words.
    pub title: String,
    /// The claim being made.
    pub premise: String,
    /// Why a viewer should believe it.
    pub proof: String,
    /// The sentence `proof` came from, verbatim.
    pub proof_source: String,
    /// The problem the viewer already has.
    pub audience_pain: String,
}

/// Three colours read off the site.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaletteDraft {
    /// Ground.
    pub bg: String,
    /// Type.
    pub fg: String,
    /// The one signal colour.
    pub accent: String,
}

/// Read a crawl and derive a brand context.
#[derive(Debug, Clone)]
pub struct BrandExtractionPrompt {
    url: String,
    title: String,
    corpus: String,
    colour_hints: Vec<String>,
    pages: Vec<String>,
}

impl BrandExtractionPrompt {
    /// Build the prompt from a crawl.
    #[must_use]
    pub fn new(crawl: &SiteEvidence) -> Self {
        Self {
            url: crawl.root_url().to_owned(),
            title: crawl.title().to_owned(),
            corpus: crawl.corpus(EXTRACTION_CORPUS_CHARS),
            colour_hints: crawl.colour_hints().to_vec(),
            pages: crawl.page_urls().to_vec(),
        }
    }
}

impl Prompt for BrandExtractionPrompt {
    type Output = BrandDraft;
    const TASK: ChatTask = ChatTask::BrandExtraction;
    const SCHEMA_NAME: &'static str = "brand_context_v1";

    fn schema(&self) -> Value {
        let claim = object(vec![
            (
                "text",
                text("The claim, in the brand's own voice, at most 14 words."),
            ),
            (
                "source",
                text(
                    "One sentence copied character for character from SITE TEXT that states this.",
                ),
            ),
        ]);
        let angle = object(vec![
            ("title", text("The angle in at most 8 words.")),
            ("premise", text("The claim this angle makes.")),
            (
                "proof",
                text("The evidence: a number, a named customer, a demonstrable behaviour."),
            ),
            (
                "proofSource",
                text(
                    "One sentence copied character for character from SITE TEXT that states the proof.",
                ),
            ),
            (
                "audiencePain",
                text("The problem the viewer already has, in their words."),
            ),
        ]);

        object(vec![
            (
                "identity",
                text("What this company is and does, one sentence, no adjectives."),
            ),
            (
                "audience",
                text("Who it sells to, specifically enough to picture one of them."),
            ),
            (
                "tone",
                text("How the site speaks: register, sentence length, what it never does."),
            ),
            (
                "valueProps",
                list("Reasons to buy, most compelling first.", claim, 1, 6),
            ),
            (
                "contentAngles",
                list("Angles worth making videos about.", angle, 1, 8),
            ),
            (
                "keywords",
                list("Terms the site itself uses.", text("A term."), 0, 12),
            ),
            (
                "competitors",
                list(
                    "Products a buyer would compare this to. Inference is allowed here and only here.",
                    text("A product name."),
                    0,
                    8,
                ),
            ),
            (
                "palette",
                object(vec![
                    ("bg", text("Ground colour as #rrggbb.")),
                    ("fg", text("Text colour as #rrggbb, legible on bg.")),
                    ("accent", text("The single signal colour as #rrggbb.")),
                ]),
            ),
            (
                "omitted",
                list(
                    "Field names you left empty because SITE TEXT did not support them.",
                    text("A field name."),
                    0,
                    12,
                ),
            ),
        ])
    }

    fn system(&self) -> String {
        format!(
            "You extract a brand's positioning from the text of its own website. The result drives \
             video that will be published automatically to that brand's own audience, under their \
             logo, without anyone reviewing it first.\n\n\
             {GROUNDING_RULE}\n\n\
             HOW TO READ THE SITE\n\
             - `identity` is what the company does, not what it says about itself. Strip the \
             adjectives and keep the verb.\n\
             - `audience` must be specific enough to picture one person. `businesses` is a failure.\n\
             - `tone` describes the writing, not the mood: sentence length, register, whether it \
             uses `we` or `you`, what it never does.\n\
             - `valueProps` are ordered by how much they would make a stranger act, not by how \
             prominent they are on the page.\n\
             - `contentAngles` need a proof that is on the site. An angle whose proof you would \
             have to supply yourself is not an angle, it is an advertisement.\n\
             - `competitors` is the one field where inference is expected: a site rarely names its \
             rivals. Name products a buyer would actually compare this to.\n\
             - `palette` should come from the colours listed below. Ground dark or light as the \
             site is, and make sure `fg` is legible on `bg`."
        )
    }

    fn user(&self) -> String {
        let colours = if self.colour_hints.is_empty() {
            "none found".to_owned()
        } else {
            // Names as well as values: `--brand-accent` tells the model which of six greys the
            // brand actually chose, which is the judgement this field exists to inform.
            self.colour_hints.join("; ")
        };
        format!(
            "URL: {url}\nPAGE TITLE: {title}\nPAGES READ: {pages}\nCSS COLOURS FOUND: {colours}\n\n\
             SITE TEXT — every sentence below was taken verbatim from those pages. Your citations \
             must be copied from here.\n\
             ---\n{corpus}---",
            url = self.url,
            title = self.title,
            pages = self.pages.join(", "),
            colours = colours,
            corpus = self.corpus,
        )
    }
}

/// Whether a colour string is one the deck model accepts. Re-exported for the API's validation of
/// a palette a customer edited by hand.
#[must_use]
pub fn is_usable_colour(value: &str) -> bool {
    is_hex_color(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prompt::{schema_of, system_of};
    use looptake_core::FixedClock;
    use looptake_providers::{FakeChatProvider, FakeSite};

    const HOME: &str = "\
<!doctype html><html><head><title>Looptake — marketing that ships while you build</title>
<style>:root{--brand-bg:#101820;--brand-text:#f7f7f7;--brand-accent:#ff5470}</style></head><body>
<h1>Add your website. Looptake turns it into a daily content engine.</h1>
<p>Looptake reads your site once and publishes short-form video to TikTok, Instagram and YouTube
every day, with no editor to open.</p>
<p>Customers publish 30 posts a month without touching a timeline.</p>
<p>Setup takes under four minutes and the first batch is ready before you finish your coffee.</p>
<p>Founders postpone marketing because it needs a person, not another tool to learn.</p>
<a href=\"/about\">About</a></body></html>";

    const ABOUT: &str = "<h1>About</h1><p>We built Looptake after shipping four products nobody \
        ever heard about. The gap was never the product itself.</p>";

    fn site() -> FakeSite {
        FakeSite::new()
            .page("https://looptake.com/", HOME)
            .page("https://looptake.com/about", ABOUT)
    }

    async fn crawl() -> SiteEvidence {
        let snapshot = site().crawl("https://looptake.com").await.expect("crawl");
        SiteEvidence::from_snapshot(&snapshot)
    }

    fn honest_draft() -> BrandDraft {
        BrandDraft {
            identity: "Looptake turns a website into daily short-form video.".to_owned(),
            audience: "Founders who ship faster than they market.".to_owned(),
            tone: "Direct, short sentences, second person, no hype.".to_owned(),
            value_props: vec![
                ClaimDraft {
                    text: "Publishes to three platforms with no editor to open.".to_owned(),
                    source: "Looptake reads your site once and publishes short-form video to TikTok, Instagram and YouTube every day, with no editor to open.".to_owned(),
                },
                ClaimDraft {
                    text: "30 posts a month without touching a timeline.".to_owned(),
                    source: "Customers publish 30 posts a month without touching a timeline.".to_owned(),
                },
            ],
            content_angles: vec![AngleDraft {
                title: "Marketing that ships while you build".to_owned(),
                premise: "Marketing stalls because it needs a person, not a tool.".to_owned(),
                proof: "Setup takes under four minutes.".to_owned(),
                proof_source: "Setup takes under four minutes and the first batch is ready before you finish your coffee.".to_owned(),
                audience_pain: "The product is done and nobody has heard of it.".to_owned(),
            }],
            keywords: vec!["short-form video".to_owned(), "tiktok automation".to_owned()],
            competitors: vec!["clipforge".to_owned(), "HeyGen".to_owned()],
            palette: Some(PaletteDraft {
                bg: "#0a0a0c".to_owned(),
                fg: "#f4f4f6".to_owned(),
                accent: "#5b5bff".to_owned(),
            }),
            omitted: Vec::new(),
        }
    }

    fn at(rfc3339: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(rfc3339)
            .expect("instant")
            .with_timezone(&Utc)
    }

    #[tokio::test]
    async fn an_honest_draft_produces_a_context_that_validates() {
        let crawl = crawl().await;
        let analysis = analyze_crawl(
            &crawl,
            honest_draft(),
            WorkspaceId::nil(),
            at("2026-08-12T09:00:00Z"),
        )
        .expect("analyse");

        analysis
            .context
            .validate()
            .expect("the derived context must be usable");
        assert_eq!(analysis.context.value_props.len(), 2);
        assert_eq!(analysis.context.content_angles.len(), 1);
        assert!(!analysis.had_fabrications());
        assert_eq!(analysis.context.source_url, "https://looptake.com/");
        assert_eq!(analysis.pages_read, 2);
    }

    #[tokio::test]
    async fn a_claim_citing_a_sentence_that_is_not_on_the_site_is_thrown_away() {
        // A model's most likely addition to a thin landing page: a false claim under the
        // customer's logo.
        let crawl = crawl().await;
        let mut draft = honest_draft();
        draft.value_props.push(ClaimDraft {
            text: "Trusted by more than 4,000 marketing teams.".to_owned(),
            source: "Trusted by more than 4,000 marketing teams worldwide.".to_owned(),
        });

        let analysis = analyze_crawl(
            &crawl,
            draft,
            WorkspaceId::nil(),
            at("2026-08-12T09:00:00Z"),
        )
        .expect("analyse");

        assert!(analysis.had_fabrications());
        assert_eq!(analysis.dropped.len(), 1);
        assert!(analysis.dropped[0].claim.contains("4,000"));
        assert!(
            !analysis
                .context
                .value_props
                .iter()
                .any(|prop| prop.contains("4,000")),
            "{:?}",
            analysis.context.value_props
        );
    }

    #[tokio::test]
    async fn a_draft_in_which_nothing_is_grounded_is_refused_rather_than_stored() {
        // A model that invented every claim will invent a different set next time, so the caller
        // retries rather than storing an empty context.
        let crawl = crawl().await;
        let mut draft = honest_draft();
        draft.value_props = vec![ClaimDraft {
            text: "SOC 2 Type II certified since 2023.".to_owned(),
            source: "Looptake has been SOC 2 Type II certified since 2023 and audited annually."
                .to_owned(),
        }];

        let error = analyze_crawl(
            &crawl,
            draft,
            WorkspaceId::nil(),
            at("2026-08-12T09:00:00Z"),
        )
        .expect_err("must refuse");
        assert!(
            matches!(error, AgentError::UngroundedClaim { .. }),
            "{error:?}"
        );
        assert!(error.is_retriable());
    }

    #[tokio::test]
    async fn an_angle_whose_proof_is_invented_is_dropped_rather_than_half_kept() {
        // `BrandContext::validate` refuses the whole context for one incomplete angle, so keeping
        // a grounded premise with an invented proof would make the workspace unusable.
        let crawl = crawl().await;
        let mut draft = honest_draft();
        draft.content_angles.push(AngleDraft {
            title: "Used by the Fortune 500".to_owned(),
            premise: "Large companies rely on it.".to_owned(),
            proof: "Forty of the Fortune 500 publish with Looptake.".to_owned(),
            proof_source: "Forty of the Fortune 500 publish with Looptake every week.".to_owned(),
            audience_pain: "Nobody wants to be first.".to_owned(),
        });

        let analysis = analyze_crawl(
            &crawl,
            draft,
            WorkspaceId::nil(),
            at("2026-08-12T09:00:00Z"),
        )
        .expect("analyse");
        assert_eq!(analysis.context.content_angles.len(), 1);
        assert!(
            analysis
                .dropped
                .iter()
                .any(|claim| claim.claim.contains("Fortune 500"))
        );
        analysis.context.validate().expect("still usable");
    }

    #[tokio::test]
    async fn competitors_are_kept_without_a_citation_because_a_site_never_names_them() {
        // Requiring a citation would empty this field on every honest crawl. They are inference,
        // and nothing in `suggest` is allowed to put them on screen.
        let crawl = crawl().await;
        let analysis = analyze_crawl(
            &crawl,
            honest_draft(),
            WorkspaceId::nil(),
            at("2026-08-12T09:00:00Z"),
        )
        .expect("analyse");
        assert_eq!(analysis.context.competitors, vec!["clipforge", "HeyGen"]);
        assert!(!crawl.supports("clipforge"));
    }

    #[tokio::test]
    async fn every_kept_claim_carries_the_page_it_came_from() {
        // "Where did this sentence come from" is the first question a customer asks about a
        // suggestion they disagree with, and the answer has to be a link.
        let crawl = crawl().await;
        let analysis = analyze_crawl(
            &crawl,
            honest_draft(),
            WorkspaceId::nil(),
            at("2026-08-12T09:00:00Z"),
        )
        .expect("analyse");
        assert!(!analysis.evidence.is_empty());
        for claim in &analysis.evidence {
            assert_eq!(
                claim.source_url.as_deref(),
                Some("https://looptake.com/"),
                "{claim:?} lost its page"
            );
        }
    }

    #[tokio::test]
    async fn a_palette_with_invisible_text_is_refused_and_the_site_colours_are_used_instead() {
        // A model returning the same blue for `bg` and `fg` produces a video of invisible text
        // that renders, publishes, and reads to a viewer as a broken player.
        let crawl = crawl().await;
        let mut draft = honest_draft();
        draft.palette = Some(PaletteDraft {
            bg: "#5b5bff".to_owned(),
            fg: "#5b5bff".to_owned(),
            accent: "#5b5bff".to_owned(),
        });
        let analysis = analyze_crawl(
            &crawl,
            draft,
            WorkspaceId::nil(),
            at("2026-08-12T09:00:00Z"),
        )
        .expect("analyse");
        assert_ne!(analysis.context.palette.bg, analysis.context.palette.fg);
        analysis.context.palette.validate().expect("usable palette");
    }

    #[tokio::test]
    async fn an_unparseable_palette_falls_back_to_the_colours_found_in_the_markup() {
        // A scraped palette is as likely to hold `var(--brand)` as a hex value.
        let crawl = crawl().await;
        let mut draft = honest_draft();
        draft.palette = Some(PaletteDraft {
            bg: "var(--ground)".to_owned(),
            fg: "white".to_owned(),
            accent: "rgb(91 91 255)".to_owned(),
        });
        let analysis = analyze_crawl(
            &crawl,
            draft,
            WorkspaceId::nil(),
            at("2026-08-12T09:00:00Z"),
        )
        .expect("analyse");
        // The crawl's own reading of `:root { --brand-* }`, which is where every design system
        // built in the last five years puts the palette.
        assert_eq!(analysis.context.palette.bg, "#101820");
        assert_eq!(analysis.context.palette.fg, "#f7f7f7");
        assert_eq!(analysis.context.palette.accent, "#ff5470");
    }

    #[test]
    fn a_scraped_palette_nobody_could_read_gets_the_house_colours_instead() {
        // Two shades of mid-grey are worse than a palette the customer did not choose: one is a
        // video nobody can read, the other is a video in the wrong colours.
        let grey = Palette {
            bg: "#777777".to_owned(),
            fg: "#888888".to_owned(),
            accent: "#999999".to_owned(),
        };
        assert_eq!(resolve_palette(None, &grey), Palette::looptake());
        assert_eq!(
            resolve_palette(None, &Palette::looptake()),
            Palette::looptake()
        );
    }

    #[tokio::test]
    async fn value_propositions_are_capped_so_a_feature_table_does_not_become_the_brand() {
        // A list of fifteen is a feature table, not a ranked list.
        let crawl = crawl().await;
        let mut draft = honest_draft();
        for _ in 0..10 {
            draft.value_props.push(ClaimDraft {
                text: "Publishes daily.".to_owned(),
                source: "Customers publish 30 posts a month without touching a timeline."
                    .to_owned(),
            });
        }
        let analysis = analyze_crawl(
            &crawl,
            draft,
            WorkspaceId::nil(),
            at("2026-08-12T09:00:00Z"),
        )
        .expect("analyse");
        assert_eq!(analysis.context.value_props.len(), MAX_VALUE_PROPS);
    }

    #[tokio::test]
    async fn a_site_a_crawler_sees_as_empty_is_reported_rather_than_summarised() {
        // A client-rendered page with no server-side copy looks exactly like this. "We could not
        // read your site" is actionable; a brand context derived from a nav bar is not.
        let empty = FakeSite::new().page("https://spa.example/", "<div id=\"root\"></div>");
        let chat = FakeChatProvider::new();
        let clock = FixedClock::new(at("2026-08-12T09:00:00Z"));
        let error = analyze_site(
            &chat,
            &empty,
            WorkspaceId::nil(),
            "https://spa.example",
            &clock,
        )
        .await
        .expect_err("must refuse");
        assert!(
            matches!(error, AgentError::NothingToRead { .. }),
            "{error:?}"
        );
        assert_eq!(
            chat.call_count(),
            0,
            "no model call should have been paid for"
        );
    }

    #[tokio::test]
    async fn the_whole_path_runs_end_to_end_against_a_scripted_model() {
        let chat = FakeChatProvider::new();
        chat.push_json_from(ChatTask::BrandExtraction, &honest_draft());
        let clock = FixedClock::new(at("2026-08-12T09:00:00Z"));
        let analysis = analyze_site(
            &chat,
            &site(),
            WorkspaceId::nil(),
            "https://looptake.com",
            &clock,
        )
        .await
        .expect("analyse");

        assert_eq!(analysis.context.refreshed_at, at("2026-08-12T09:00:00Z"));
        assert!(!analysis.context.needs_refresh(&clock));
        assert_eq!(chat.call_count(), 1);
    }

    #[tokio::test]
    async fn the_extraction_prompt_is_what_it_says_it_is() {
        let crawl = crawl().await;
        let rendered = crate::prompt::transcript(&BrandExtractionPrompt::new(&crawl).request());
        insta::assert_snapshot!("brand_extraction_prompt", rendered);
    }

    #[tokio::test]
    async fn the_prompt_carries_the_grounding_rule_and_the_verbatim_corpus() {
        // The snapshot above would also catch this, but it would catch it as "the snapshot
        // changed" rather than as "the safety rule is gone".
        let crawl = crawl().await;
        let request = BrandExtractionPrompt::new(&crawl).request();
        let system = system_of(&request);
        assert!(
            system.contains(GROUNDING_RULE),
            "the grounding rule was dropped"
        );

        let user = &request.messages[0].content;
        assert!(user.contains("Customers publish 30 posts a month without touching a timeline."));
        assert!(
            user.contains("--brand-accent: #ff5470"),
            "the CSS colours must reach the model"
        );
        assert_eq!(
            schema_of(&request)["properties"]["valueProps"]["items"]["required"][1],
            "source"
        );
    }
}
