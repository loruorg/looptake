//! What a crawl means to this crate: sentences, and whether a model's quote is one of them.
//!
//! Fetching and HTML extraction belong to [`looptake_providers::site`] (which owns the SSRF
//! guard); this module only splits page text into sentences for [`SiteEvidence::supports`]. The
//! unit is a sentence so a quote cannot match part of a word or span two sentences. Comparison
//! uses [`normalise`] on both sides; quotes shorter than [`MIN_QUOTE_CHARS`] are refused.

use std::collections::{BTreeMap, BTreeSet};

use looptake_core::Palette;
use looptake_providers::{CrawledPage, SiteSnapshot};

/// How much extracted text one analysis keeps, in characters. Caps the cost of the brand call.
pub const MAX_CORPUS_CHARS: usize = 40_000;

/// Shortest run of text kept as a sentence. Shorter runs are navigation, not claims.
pub const MIN_SENTENCE_CHARS: usize = 28;

/// Fewest words a run needs before it counts as a claim rather than a button label.
pub const MIN_SENTENCE_WORDS: usize = 4;

/// Shortest quote the grounding check will accept as evidence (about a clause). A very short
/// quote matches somewhere on every website.
pub const MIN_QUOTE_CHARS: usize = 30;

/// The separator between sentences in the folded corpus. It cannot appear in normalised text, so
/// a quote never matches across a sentence boundary.
const SENTENCE_BREAK: &str = " \u{1} ";

/// Everything this crate needs from a crawl, derived once.
///
/// Keeps the folded form alongside the sentences so [`Self::supports`] is one substring search per
/// claim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiteEvidence {
    root_url: String,
    title: String,
    page_urls: Vec<String>,
    sentences: Vec<String>,
    normalised: String,
    /// Folded page text, in reading order, for locating which page a quote came from.
    pages: Vec<(String, String)>,
    colour_hints: Vec<String>,
    palette: Palette,
    logo_url: Option<String>,
}

impl SiteEvidence {
    /// Fold a crawl into its sentences.
    #[must_use]
    pub fn from_snapshot(snapshot: &SiteSnapshot) -> Self {
        let mut seen: BTreeSet<String> = BTreeSet::new();
        let mut sentences: Vec<String> = Vec::new();
        let mut kept = 0_usize;
        let mut pages: Vec<(String, String)> = Vec::new();

        for page in &snapshot.pages {
            let text = readable_text(page);
            pages.push((page.url.clone(), normalise(&text)));
            for sentence in self::sentences(&text) {
                // Headers and footers repeat on every page; duplicates skew the model toward the
                // navigation and cost input tokens.
                if !seen.insert(sentence.clone()) {
                    continue;
                }
                let len = sentence.chars().count();
                if kept + len > MAX_CORPUS_CHARS {
                    continue;
                }
                kept += len;
                sentences.push(sentence);
            }
        }

        let normalised = sentences
            .iter()
            .map(|s| normalise(s))
            .collect::<Vec<_>>()
            .join(SENTENCE_BREAK);

        Self {
            root_url: snapshot.seed_url.clone(),
            title: snapshot
                .home()
                .and_then(|page| page.extract.headline())
                .unwrap_or_default()
                .to_owned(),
            page_urls: snapshot.pages.iter().map(|page| page.url.clone()).collect(),
            sentences,
            normalised,
            pages,
            colour_hints: colour_hints(&snapshot.colour_variables()),
            palette: snapshot.suggest_palette(),
            logo_url: snapshot.logo_url().map(ToOwned::to_owned),
        }
    }

    /// The URL the customer gave us, after normalisation.
    #[must_use]
    pub fn root_url(&self) -> &str {
        &self.root_url
    }

    /// The seed page's own one-line description of the company.
    #[must_use]
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Every page that was read, in reading order.
    #[must_use]
    pub fn page_urls(&self) -> &[String] {
        &self.page_urls
    }

    /// Every sentence, deduplicated, in reading order.
    #[must_use]
    pub fn sentences(&self) -> &[String] {
        &self.sentences
    }

    /// The site's own CSS custom properties that hold a colour, as `--name: #value`.
    #[must_use]
    pub fn colour_hints(&self) -> &[String] {
        &self.colour_hints
    }

    /// The palette the crawl suggests, already validated by the provider.
    #[must_use]
    pub const fn palette(&self) -> &Palette {
        &self.palette
    }

    /// The best logo candidate across every page read.
    #[must_use]
    pub fn logo_url(&self) -> Option<&str> {
        self.logo_url.as_deref()
    }

    /// The text handed to the model, capped at `max_chars` on a sentence boundary, so the model
    /// never completes a half-sentence from its own knowledge.
    #[must_use]
    pub fn corpus(&self, max_chars: usize) -> String {
        let mut out = String::new();
        for sentence in &self.sentences {
            if out.chars().count() + sentence.chars().count() + 1 > max_chars {
                break;
            }
            out.push_str(sentence);
            out.push('\n');
        }
        out
    }

    /// Whether `quote` really appears in what was crawled.
    #[must_use]
    pub fn supports(&self, quote: &str) -> bool {
        let needle = normalise(quote);
        needle.chars().count() >= MIN_QUOTE_CHARS && self.normalised.contains(&needle)
    }

    /// Which page a quote came from, when it can be located. Searches each page's folded text, so
    /// a quote spanning two sentences on one page still resolves.
    #[must_use]
    pub fn source_url(&self, quote: &str) -> Option<&str> {
        let needle = normalise(quote);
        if needle.chars().count() < MIN_QUOTE_CHARS {
            return None;
        }
        self.pages
            .iter()
            .find(|(_, text)| text.contains(&needle))
            .map(|(url, _)| url.as_str())
    }

    /// Whether the crawl found enough text (three sentences) to derive anything from.
    #[must_use]
    pub fn is_readable(&self) -> bool {
        self.sentences.len() >= 3
    }
}

/// Everything on a page that counts as the site's own words: body text plus `<title>` and meta
/// description, so a model citing the title is not refused.
fn readable_text(page: &CrawledPage) -> String {
    let mut out = String::new();
    for part in [
        page.extract.title.as_deref(),
        page.extract.description.as_deref(),
    ]
    .into_iter()
    .flatten()
    {
        out.push_str(part);
        out.push('\n');
    }
    out.push_str(&page.extract.text);
    out
}

/// Render the site's colour variables as prompt hints. Names are included because they tell the
/// model which colour is the brand's.
fn colour_hints(variables: &BTreeMap<String, (String, usize)>) -> Vec<String> {
    variables
        .iter()
        .take(8)
        .map(|(name, (value, _))| format!("{name}: {value}"))
        .collect()
}

/// Split extracted page text into things long enough to be claims.
///
/// Input is [`looptake_providers::PageExtract::text`]: a line break ends a block (and a sentence
/// without punctuation); a wrapped paragraph stays one sentence, so minified HTML gives the same
/// result.
#[must_use]
pub fn sentences(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.split('\n') {
        let mut current = String::new();
        let mut chars = line.chars().peekable();
        while let Some(ch) = chars.next() {
            current.push(ch);
            let terminal = matches!(ch, '.' | '!' | '?');
            let boundary = chars.peek().is_none_or(|next| next.is_whitespace());
            // Require whitespace after a full stop so `3.5x` and `looptake.com` are not split.
            if terminal && boundary {
                push_sentence(&mut out, &current);
                current.clear();
            }
        }
        push_sentence(&mut out, &current);
    }
    out
}

fn push_sentence(out: &mut Vec<String>, candidate: &str) {
    let trimmed = candidate.trim();
    if trimmed.chars().count() < MIN_SENTENCE_CHARS {
        return;
    }
    // Fewer than four words is a heading or a button label. Both are frequent, neither is a claim,
    // and a model handed a hundred of them starts writing captions out of the navigation bar.
    if trimmed.split_whitespace().count() < MIN_SENTENCE_WORDS {
        return;
    }
    out.push(trimmed.to_owned());
}

/// Fold a string to the form the grounding check compares on: lowercase, letters and digits only,
/// single spaces.
#[must_use]
pub fn normalise(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut pending_space = false;
    for ch in text.chars() {
        if ch.is_alphanumeric() {
            if pending_space && !out.is_empty() {
                out.push(' ');
            }
            pending_space = false;
            out.extend(ch.to_lowercase());
        } else {
            pending_space = true;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use looptake_providers::{FakeSite, SiteSource};

    const HOME: &str = r#"<!doctype html><html><head>
  <title>Looptake — marketing that ships while you build</title>
  <meta property="og:image" content="/og/home.png">
  <style>:root{--brand-accent:#5b5bff;--brand-bg:#0a0a0c;--brand-text:#f4f4f6}</style>
  <script>const analytics = {"id": "deadbeef"};</script>
</head><body>
  <nav><a href="/login">Log in</a><a href="/pricing">Pricing</a><a href="/about">About</a></nav>
  <h1>Add your website. Looptake turns it into a daily content engine.</h1>
  <p>Looptake reads your site and publishes short-form video to TikTok, Instagram and YouTube every
     day, with no editor to open.</p>
  <p>Customers publish 30 posts a month without touching a timeline.</p>
  <footer><a href="/privacy">Privacy</a></footer>
</body></html>"#;

    fn site() -> FakeSite {
        FakeSite::new()
            .page("https://looptake.com/", HOME)
            .page(
                "https://looptake.com/about",
                "<h1>About</h1><p>We started Looptake after shipping four products nobody heard \
                 about. The gap was never the product.</p>",
            )
            .page(
                "https://looptake.com/pricing",
                "<h1>Pricing</h1><p>Plans start at twenty-four dollars a month and include all \
                 eighteen formats.</p>",
            )
    }

    async fn evidence() -> SiteEvidence {
        let snapshot = site().crawl("https://looptake.com").await.expect("crawl");
        SiteEvidence::from_snapshot(&snapshot)
    }

    #[tokio::test]
    async fn a_quote_that_is_on_the_site_is_supported_and_one_that_is_not_is_refused() {
        let evidence = evidence().await;
        assert!(
            evidence.supports("Customers publish 30 posts a month without touching a timeline.")
        );
        // Same words, different typography: must still match.
        assert!(
            evidence.supports("customers publish 30 posts a month, without touching a timeline")
        );
        // A plausible-sounding fabrication.
        assert!(!evidence.supports("Trusted by more than 4,000 marketing teams worldwide today."));
    }

    #[tokio::test]
    async fn a_quote_too_short_to_mean_anything_is_refused_even_though_it_appears() {
        // Short strings match everywhere, so accepting them makes the grounding check pass for
        // claims that cite nothing at all.
        let evidence = evidence().await;
        assert!(evidence.sentences().iter().any(|s| s.contains("Looptake")));
        assert!(!evidence.supports("Looptake"));
        assert_eq!(evidence.source_url("Looptake"), None);
    }

    #[tokio::test]
    async fn a_quote_cannot_match_across_two_sentences() {
        // Without a separator the folded corpus is one string, and two unrelated claims become
        // evidence for a third that was never written.
        let evidence = evidence().await;
        let first = &evidence.sentences()[0];
        let second = &evidence.sentences()[1];
        let spliced = format!("{} {}", &first[first.len() - 20..], &second[..20]);
        assert!(
            !evidence.supports(&spliced),
            "`{spliced}` is not on the site"
        );
    }

    #[tokio::test]
    async fn every_kept_claim_can_be_traced_back_to_a_page() {
        // "Where did this sentence come from" is the first question a customer asks about a
        // suggestion they disagree with, and the answer has to be a link.
        let evidence = evidence().await;
        assert_eq!(
            evidence.source_url("Customers publish 30 posts a month without touching a timeline."),
            Some("https://looptake.com/")
        );
        assert_eq!(
            evidence
                .source_url("We started Looptake after shipping four products nobody heard about."),
            Some("https://looptake.com/about")
        );
    }

    #[tokio::test]
    async fn navigation_labels_are_not_mistaken_for_claims() {
        // A model handed a hundred button labels starts writing captions out of the nav bar.
        let evidence = evidence().await;
        assert!(
            evidence
                .sentences()
                .iter()
                .all(|s| s != "Log in" && s != "Pricing")
        );
        assert!(
            evidence
                .sentences()
                .iter()
                .any(|s| s.contains("Customers publish 30 posts a month")),
            "{:?}",
            evidence.sentences()
        );
    }

    #[test]
    fn a_heading_and_the_paragraph_under_it_are_two_sentences() {
        // They arrive separated by the block break the extractor writes. Glued together, the
        // heading joins the first claim and a model quoting either fails the check.
        let found = sentences(
            "Marketing that ships while you build\nMarketing takes a person, not another tool.",
        );
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(found[0], "Marketing that ships while you build");
    }

    #[test]
    fn a_full_stop_with_no_space_after_it_does_not_split_a_sentence() {
        // `3.5x` and `looptake.com` both contain one, and splitting there produces fragments that
        // match nothing when a quote is checked.
        let found =
            sentences("Renders 3.5x faster than looptake.com did last year, measured cold.");
        assert_eq!(found.len(), 1, "{found:?}");
    }

    #[tokio::test]
    async fn a_tagline_repeated_on_every_page_is_kept_once() {
        // Eight copies shift the model's sense of what matters toward the navigation, and cost
        // eight times the input tokens for it.
        let repeated = FakeSite::new()
            .page(
                "https://x.example/",
                "<p>The tagline that appears on every single page here.</p><a href=\"/a\">a</a>",
            )
            .page(
                "https://x.example/a",
                "<p>The tagline that appears on every single page here.</p>",
            );
        let snapshot = repeated.crawl("https://x.example").await.expect("crawl");
        let evidence = SiteEvidence::from_snapshot(&snapshot);
        assert_eq!(evidence.sentences().len(), 1, "{:?}", evidence.sentences());
    }

    #[tokio::test]
    async fn the_corpus_is_cut_on_a_sentence_boundary_not_mid_word() {
        // A half-sentence invites the model to complete it from its own knowledge, and the
        // completion passes a naive quote check because its prefix really is on the site.
        let evidence = evidence().await;
        let corpus = evidence.corpus(80);
        assert!(corpus.chars().count() <= 81, "{corpus:?}");
        for line in corpus.lines() {
            assert!(
                evidence.sentences().iter().any(|s| s == line),
                "`{line}` is not a whole sentence"
            );
        }
    }

    #[tokio::test]
    async fn a_site_a_crawler_sees_as_empty_is_not_readable() {
        let empty = FakeSite::new().page("https://spa.example/", "<div id=\"root\"></div>");
        let snapshot = empty.crawl("https://spa.example").await.expect("crawl");
        assert!(!SiteEvidence::from_snapshot(&snapshot).is_readable());
    }

    #[tokio::test]
    async fn the_palette_and_the_colour_hints_come_from_the_sites_own_variables() {
        let evidence = evidence().await;
        assert_eq!(evidence.palette().accent, "#5b5bff");
        assert!(
            evidence
                .colour_hints()
                .iter()
                .any(|hint| hint.contains("--brand-accent: #5b5bff")),
            "{:?}",
            evidence.colour_hints()
        );
        assert_eq!(
            evidence.title(),
            "Looptake — marketing that ships while you build"
        );
        // And the title is evidence, not just metadata: a model that cites the one line the
        // site's author wrote for a search result is quoting the site.
        assert!(evidence.supports("Looptake — marketing that ships while you build"));
        assert_eq!(
            evidence.logo_url(),
            Some("https://looptake.com/og/home.png")
        );
        assert_eq!(evidence.root_url(), "https://looptake.com/");
        assert_eq!(evidence.page_urls().len(), 3);
    }

    #[test]
    fn folding_drops_typography_and_keeps_words() {
        assert_eq!(normalise("Don't  — *stop*!"), "don t stop");
        assert_eq!(normalise("30 posts/month"), "30 posts month");
        assert_eq!(normalise("   "), "");
    }
}
