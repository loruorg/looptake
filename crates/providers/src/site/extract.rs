//! Turning a page of HTML into the facts a brand context is built from.
//!
//! A hand-written, lenient, forward-only scanner: real pages are malformed and the input is
//! hostile, so every loop is bounded, every buffer capped, and there is no recursion. Visible text
//! drops `script`, `style` etc.; block boundaries become line breaks (`crates/agent` splits
//! sentences on them). The palette comes from CSS custom properties.

use std::collections::{BTreeMap, BTreeSet};

use url::Url;

/// The most visible body text we keep from one page (about two thousand tokens).
pub const MAX_BODY_TEXT_CHARS: usize = 8_000;

/// The most links we return from one page, so a large footer cannot dominate the frontier.
pub const MAX_LINKS_PER_PAGE: usize = 120;

/// The most headings we keep.
pub const MAX_HEADINGS: usize = 60;

/// The most CSS custom properties we read from one page.
pub const MAX_CSS_VARIABLES: usize = 64;

/// The deepest tag nesting we track. Past this the scanner stops counting instead of growing state.
const MAX_TAG_DEPTH: usize = 512;

/// The longest single attribute value we keep.
const MAX_ATTR_CHARS: usize = 2_048;

/// One heading, with the level that gives it weight.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Heading {
    /// 1 for `<h1>`, through 6.
    pub level: u8,
    /// The heading's text, whitespace-collapsed.
    pub text: String,
}

/// Everything one page yielded. [`BTreeMap`] so the serialised prompt is byte-stable and
/// cacheable.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageExtract {
    /// `<title>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// `<meta name="description">`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// `og:*` and `twitter:*` metadata, keyed with the prefix (`og:title` is `"og:title"`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub meta: BTreeMap<String, String>,
    /// Headings in document order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headings: Vec<Heading>,
    /// Visible prose, whitespace-collapsed and capped at [`MAX_BODY_TEXT_CHARS`].
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// CSS custom properties whose value looks like a colour, in declaration order by name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub css_variables: BTreeMap<String, String>,
    /// The best logo candidate found, already absolute.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo_url: Option<String>,
    /// Every `href`, resolved against the page URL and de-duplicated, in document order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<String>,
    /// Whether the page asked robots not to index it (checkout steps, thank-you pages), so it can
    /// be kept out of the brand context.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub noindex: bool,
    /// Whether the page asked robots not to follow its links.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub nofollow: bool,
}

impl PageExtract {
    /// The page's best one-line summary: `og:title`, then `<title>`, then the first `<h1>`.
    #[must_use]
    pub fn headline(&self) -> Option<&str> {
        self.meta
            .get("og:title")
            .map(String::as_str)
            .or(self.title.as_deref())
            .or_else(|| {
                self.headings
                    .iter()
                    .find(|h| h.level == 1)
                    .map(|heading| heading.text.as_str())
            })
    }

    /// The page's best summary paragraph.
    #[must_use]
    pub fn summary(&self) -> Option<&str> {
        self.description
            .as_deref()
            .or_else(|| self.meta.get("og:description").map(String::as_str))
    }
}

/// Read a page. `base` resolves relative links. Never fails: an unparseable page (e.g. a
/// JavaScript shell) yields an empty extract.
#[must_use]
pub fn extract(html: &str, base: &Url) -> PageExtract {
    let mut out = PageExtract::default();
    let mut text = TextSink::new(MAX_BODY_TEXT_CHARS);
    let mut links: Vec<String> = Vec::new();
    let mut seen_links: BTreeSet<String> = BTreeSet::new();
    let mut logo = LogoPicker::default();

    // `heading` is a stack depth, not a bool, because `<h1><span>x</span></h1>` is ordinary.
    let mut heading: Option<(u8, String)> = None;
    let mut suppress_depth = 0_usize;
    let mut in_style = false;
    let mut in_title = false;
    let mut title = String::new();

    for token in Tokens::new(html) {
        match token {
            Token::Text(raw) => {
                if in_title {
                    push_capped(&mut title, &decode_entities(raw), 512);
                    continue;
                }
                if in_style {
                    read_css_variables(raw, &mut out.css_variables);
                    continue;
                }
                if suppress_depth > 0 {
                    continue;
                }
                let decoded = decode_entities(raw);
                if let Some((_, buffer)) = heading.as_mut() {
                    push_capped(buffer, &decoded, 400);
                }
                text.push(&decoded);
            }
            Token::Open {
                name,
                attrs,
                self_closing,
            } => {
                match name.as_str() {
                    // `head` is not suppressed whole: `<meta>` and `<title>` live there.
                    "script" | "style" | "noscript" | "template" | "svg" | "iframe" | "canvas" => {
                        if name == "style" {
                            in_style = true;
                        }
                        if !self_closing {
                            suppress_depth = suppress_depth.saturating_add(1).min(MAX_TAG_DEPTH);
                        }
                    }
                    "title" if !self_closing => in_title = true,
                    "meta" => read_meta(&attrs, &mut out),
                    "link" => logo.consider_link(&attrs, base),
                    "img" => logo.consider_img(&attrs, base),
                    "br" | "hr" | "li" | "p" | "div" | "section" | "tr" | "td" | "th"
                    | "article" | "aside" | "blockquote" | "footer" | "header" | "main" | "nav"
                    | "ul" | "ol" | "dl" | "dt" | "dd" | "figure" | "figcaption" | "table" => {
                        // A block boundary is a line break, not a space, so the sentence splitter
                        // can separate unpunctuated blocks.
                        text.break_line();
                    }
                    "a" => {
                        if let Some(href) = attrs.get("href")
                            && let Some(resolved) = resolve(base, href)
                            && links.len() < MAX_LINKS_PER_PAGE
                            && seen_links.insert(resolved.clone())
                        {
                            links.push(resolved);
                        }
                        text.push(" ");
                    }
                    _ => {}
                }

                if let Some(level) = heading_level(&name)
                    && !self_closing
                    && heading.is_none()
                {
                    heading = Some((level, String::new()));
                    text.break_line();
                }

                // Server-rendered themes put the palette in `style="--brand: #fff"`.
                if let Some(inline) = attrs.get("style") {
                    read_css_variables(inline, &mut out.css_variables);
                }
            }
            Token::Close { name } => match name.as_str() {
                "script" | "style" | "noscript" | "template" | "svg" | "iframe" | "canvas" => {
                    if name == "style" {
                        in_style = false;
                    }
                    suppress_depth = suppress_depth.saturating_sub(1);
                }
                "title" => in_title = false,
                other => {
                    if heading_level(other).is_some()
                        && let Some((level, buffer)) = heading.take()
                    {
                        let collapsed = collapse(&buffer);
                        if !collapsed.is_empty() && out.headings.len() < MAX_HEADINGS {
                            out.headings.push(Heading {
                                level,
                                text: collapsed,
                            });
                        }
                    }
                    // Closing any element ends a run of words; whether it ends a line is decided by
                    // the next opening tag.
                    text.push(" ");
                }
            },
        }
    }

    let title = collapse(&title);
    if !title.is_empty() {
        out.title = Some(title);
    }
    out.text = text.finish();
    out.links = links;
    // A marked-up `<img class="logo">` beats the social card (often a screenshot); with no
    // marked-up logo, the card beats nothing.
    let social = ["og:image", "twitter:image"]
        .iter()
        .find_map(|key| out.meta.get(*key))
        .and_then(|value| resolve(base, value));
    out.logo_url = logo.best().or(social);
    out
}

/// Read one `<meta>` element.
fn read_meta(attrs: &Attrs, out: &mut PageExtract) {
    let Some(content) = attrs.get("content") else {
        return;
    };
    let content = collapse(&decode_entities(content));
    if content.is_empty() {
        return;
    }

    // `name` for the standard set, `property` for OpenGraph; sites mix them, so read both.
    let key = attrs
        .get("property")
        .or_else(|| attrs.get("name"))
        .map_or("", String::as_str);
    let key = key.trim().to_ascii_lowercase();

    match key.as_str() {
        "description" => {
            if out.description.is_none() {
                out.description = Some(content);
            }
        }
        "robots" | "googlebot" => {
            let lower = content.to_ascii_lowercase();
            out.noindex |= lower.contains("noindex") || lower.contains("none");
            out.nofollow |= lower.contains("nofollow") || lower.contains("none");
        }
        other
            if (other.starts_with("og:") || other.starts_with("twitter:"))
                && out.meta.len() < MAX_CSS_VARIABLES =>
        {
            out.meta.entry(other.to_owned()).or_insert(content);
        }
        _ => {}
    }
}

/// Pull `--name: value` declarations that look like colours out of a CSS blob. Non-colour values
/// (spacing, radii, fonts) are dropped here, while the name is still known.
fn read_css_variables(css: &str, out: &mut BTreeMap<String, String>) {
    let bytes = css.as_bytes();
    let mut index = 0;
    while index + 2 < bytes.len() {
        if bytes[index] != b'-' || bytes[index + 1] != b'-' {
            index += 1;
            continue;
        }
        let name_start = index;
        let mut cursor = index + 2;
        while cursor < bytes.len()
            && (bytes[cursor].is_ascii_alphanumeric()
                || bytes[cursor] == b'-'
                || bytes[cursor] == b'_')
        {
            cursor += 1;
        }
        let name = &css[name_start..cursor];
        // Require a colon after whitespace: `var(--foo)` is a use, not a declaration.
        let mut after = cursor;
        while after < bytes.len() && bytes[after].is_ascii_whitespace() {
            after += 1;
        }
        if after >= bytes.len() || bytes[after] != b':' {
            index = cursor.max(index + 1);
            continue;
        }
        let value_start = after + 1;
        let value_end = css[value_start..]
            .find([';', '}'])
            .map_or(css.len(), |offset| value_start + offset);
        let value = css[value_start..value_end].trim();

        if out.len() < MAX_CSS_VARIABLES
            && name.len() <= 64
            && let Some(colour) = normalise_colour(value)
        {
            // First declaration wins; later ones are usually dark-theme overrides.
            out.entry(name.to_owned()).or_insert(colour);
        }
        index = value_end.max(index + 1);
    }
}

/// A CSS colour value as a `#rrggbb` string, or `None` if it is not one. Handles `#rgb`,
/// `#rgba`, `#rrggbb`, `#rrggbbaa` and the `rgb()` family. Named colours are not resolved.
#[must_use]
pub fn normalise_colour(value: &str) -> Option<String> {
    let value = value.trim();
    if let Some(hex) = value.strip_prefix('#') {
        let hex: String = hex.chars().take_while(char::is_ascii_hexdigit).collect();
        return match hex.len() {
            3 | 4 => {
                let mut out = String::from("#");
                for c in hex.chars().take(3) {
                    out.push(c.to_ascii_lowercase());
                    out.push(c.to_ascii_lowercase());
                }
                Some(out)
            }
            6 | 8 => Some(format!("#{}", hex[..6].to_ascii_lowercase())),
            _ => None,
        };
    }

    let lower = value.to_ascii_lowercase();
    if !(lower.starts_with("rgb(") || lower.starts_with("rgba(")) {
        return None;
    }
    let inner = lower.split_once('(')?.1.trim_end_matches(')');
    let mut channels = inner
        .split([',', ' ', '/'])
        .filter(|part| !part.trim().is_empty())
        .take(3)
        .map(|part| part.trim().trim_end_matches('%').parse::<i64>().ok());
    let r = channels.next()??;
    let g = channels.next()??;
    let b = channels.next()??;
    if !(0..=255).contains(&r) || !(0..=255).contains(&g) || !(0..=255).contains(&b) {
        return None;
    }
    Some(format!("#{r:02x}{g:02x}{b:02x}"))
}

/// Picks the best logo candidate seen on a page. Scored, not first-match: the first `<img>` is
/// usually a hero illustration.
#[derive(Debug, Default)]
struct LogoPicker {
    best: Option<(u32, String)>,
}

impl LogoPicker {
    fn offer(&mut self, score: u32, url: String) {
        if score == 0 {
            return;
        }
        // Strictly greater, so the first candidate at a given score wins (header before footer).
        if self.best.as_ref().is_none_or(|(best, _)| score > *best) {
            self.best = Some((score, url));
        }
    }

    fn consider_link(&mut self, attrs: &Attrs, base: &Url) {
        let Some(rel) = attrs.get("rel") else { return };
        let rel = rel.to_ascii_lowercase();
        let Some(href) = attrs.get("href").and_then(|href| resolve(base, href)) else {
            return;
        };
        // `apple-touch-icon` (180×180) beats `favicon` (often 16×16); both beat nothing.
        let score = if rel.contains("apple-touch-icon") {
            30
        } else if rel.contains("icon") {
            20
        } else {
            0
        };
        self.offer(score, href);
    }

    fn consider_img(&mut self, attrs: &Attrs, base: &Url) {
        let Some(src) = attrs.get("src").and_then(|src| resolve(base, src)) else {
            return;
        };
        let haystack = format!(
            "{} {} {} {}",
            attrs.get("class").map_or("", String::as_str),
            attrs.get("id").map_or("", String::as_str),
            attrs.get("alt").map_or("", String::as_str),
            src
        )
        .to_ascii_lowercase();

        let mut score: u32 = 0;
        if haystack.contains("logo") {
            score += 60;
        }
        if haystack.contains("brand") || haystack.contains("wordmark") {
            score += 20;
        }
        // A data URI cannot be re-hosted by `crates/storage`, so it scores lower.
        if src.starts_with("data:") {
            score = score.saturating_sub(50);
        }
        self.offer(score, src);
    }

    fn best(self) -> Option<String> {
        self.best.map(|(_, url)| url)
    }
}

/// Resolve a possibly-relative URL, dropping the fragment (`/pricing#faq` is `/pricing`).
fn resolve(base: &Url, href: &str) -> Option<String> {
    let href = decode_entities(href);
    let href = href.trim();
    if href.is_empty() || href.starts_with('#') {
        return None;
    }
    let lower = href.to_ascii_lowercase();
    // Refused here as well as in the guard: a `javascript:` URL in the link list would be a
    // stored payload.
    if lower.starts_with("javascript:")
        || lower.starts_with("data:")
        || lower.starts_with("mailto:")
        || lower.starts_with("tel:")
    {
        return None;
    }
    let mut resolved = base.join(href).ok()?;
    resolved.set_fragment(None);
    Some(resolved.into())
}

/// `h1`–`h6` → the level.
fn heading_level(name: &str) -> Option<u8> {
    let rest = name.strip_prefix('h')?;
    match rest {
        "1" => Some(1),
        "2" => Some(2),
        "3" => Some(3),
        "4" => Some(4),
        "5" => Some(5),
        "6" => Some(6),
        _ => None,
    }
}

/// A capped, whitespace-collapsing text accumulator. Collapses as it goes, so indentation cannot
/// fill the cap.
#[derive(Debug)]
struct TextSink {
    buffer: String,
    /// Characters written, counted so the cap check is O(1).
    written: usize,
    limit: usize,
    pending_space: bool,
    /// A block boundary is waiting to be written. Stronger than `pending_space`, and sticky:
    /// `</p> <div>` produces one break.
    pending_break: bool,
}

impl TextSink {
    fn new(limit: usize) -> Self {
        Self {
            buffer: String::new(),
            written: 0,
            limit,
            pending_space: false,
            pending_break: false,
        }
    }

    fn push(&mut self, text: &str) {
        for c in text.chars() {
            if c.is_whitespace() {
                self.pending_space = !self.buffer.is_empty();
                continue;
            }
            // Checked before each write, separator included, so the cap is exact.
            if self.written >= self.limit {
                return;
            }
            if self.pending_break || self.pending_space {
                self.buffer
                    .push(if self.pending_break { '\n' } else { ' ' });
                self.written += 1;
                self.pending_break = false;
                self.pending_space = false;
                if self.written >= self.limit {
                    return;
                }
            }
            self.buffer.push(c);
            self.written += 1;
        }
    }

    /// End the current line. Separate from [`Self::push`], whose newlines are source wrapping, not
    /// paragraph ends.
    fn break_line(&mut self) {
        self.pending_break = !self.buffer.is_empty();
    }

    fn finish(self) -> String {
        self.buffer
    }
}

/// Append to a capped buffer.
fn push_capped(buffer: &mut String, text: &str, limit: usize) {
    for c in text.chars() {
        if buffer.chars().count() >= limit {
            return;
        }
        buffer.push(c);
    }
}

/// Collapse runs of whitespace and trim.
fn collapse(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for word in text.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

/// The attributes of one tag.
type Attrs = BTreeMap<String, String>;

/// One thing the scanner found.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Token<'a> {
    /// Character data between tags, still entity-encoded.
    Text(&'a str),
    /// A start tag.
    Open {
        /// Lowercase tag name.
        name: String,
        /// Lowercase attribute names to their raw values.
        attrs: Attrs,
        /// Whether it closed itself (`<br/>`) or is void by definition.
        self_closing: bool,
    },
    /// An end tag.
    Close {
        /// Lowercase tag name.
        name: String,
    },
}

/// Void elements, which never have a matching close tag.
const VOID_ELEMENTS: [&str; 14] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

/// A forward-only HTML scanner. Borrows text runs instead of allocating.
#[derive(Debug)]
struct Tokens<'a> {
    input: &'a str,
    cursor: usize,
}

impl<'a> Tokens<'a> {
    fn new(input: &'a str) -> Self {
        Self { input, cursor: 0 }
    }
}

impl<'a> Iterator for Tokens<'a> {
    type Item = Token<'a>;

    fn next(&mut self) -> Option<Token<'a>> {
        let bytes = self.input.as_bytes();
        if self.cursor >= bytes.len() {
            return None;
        }

        if bytes[self.cursor] != b'<' {
            let end = self.input[self.cursor..]
                .find('<')
                .map_or(bytes.len(), |offset| self.cursor + offset);
            let text = &self.input[self.cursor..end];
            self.cursor = end;
            return Some(Token::Text(text));
        }

        // A `<` that does not begin a tag is prose (`5 < 10 and rising`).
        let next = bytes.get(self.cursor + 1).copied();
        if !next.is_some_and(|c| c.is_ascii_alphabetic() || matches!(c, b'/' | b'!' | b'?')) {
            self.cursor += 1;
            return Some(Token::Text(&self.input[self.cursor - 1..self.cursor]));
        }

        // A comment, CDATA block or doctype is skipped whole: it may contain `<` and `>`, and a
        // commented-out `<script>` must not suppress the rest of the page.
        if self.input[self.cursor..].starts_with("<!--") {
            let end = self.input[self.cursor + 4..]
                .find("-->")
                .map_or(bytes.len(), |offset| self.cursor + 4 + offset + 3);
            self.cursor = end;
            return self.next();
        }
        if self.input[self.cursor..].starts_with("<!")
            || self.input[self.cursor..].starts_with("<?")
        {
            let end = self.input[self.cursor..]
                .find('>')
                .map_or(bytes.len(), |offset| self.cursor + offset + 1);
            self.cursor = end;
            return self.next();
        }

        let closing = self.input[self.cursor..].starts_with("</");
        let name_start = self.cursor + if closing { 2 } else { 1 };
        let tag_end = self.input[name_start..]
            .find('>')
            .map_or(bytes.len(), |offset| name_start + offset);
        let inner = self.input.get(name_start..tag_end).unwrap_or_default();
        self.cursor = (tag_end + 1).min(bytes.len());

        let inner_trimmed = inner.trim();
        if inner_trimmed.is_empty() {
            // A bare `<>` in prose: no token.
            return self.next();
        }

        let self_closing = inner_trimmed.ends_with('/');
        let body = inner_trimmed.trim_end_matches('/');
        let (name, rest) = match body.find(|c: char| c.is_whitespace()) {
            Some(index) => (&body[..index], &body[index..]),
            None => (body, ""),
        };
        let name = name.trim().to_ascii_lowercase();
        if name.is_empty() || !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
            return self.next();
        }

        if closing {
            return Some(Token::Close { name });
        }
        let void = VOID_ELEMENTS.contains(&name.as_str());
        Some(Token::Open {
            name,
            attrs: parse_attrs(rest),
            self_closing: self_closing || void,
        })
    }
}

/// Parse `key="value" key2=value2 key3` into a map. Unquoted and unvalued attributes are accepted,
/// as real pages use both.
fn parse_attrs(input: &str) -> Attrs {
    let mut attrs = Attrs::new();
    let bytes = input.as_bytes();
    let mut index = 0;

    while index < bytes.len() {
        while index < bytes.len() && (bytes[index].is_ascii_whitespace() || bytes[index] == b'/') {
            index += 1;
        }
        if index >= bytes.len() {
            break;
        }
        let name_start = index;
        while index < bytes.len()
            && !bytes[index].is_ascii_whitespace()
            && bytes[index] != b'='
            && bytes[index] != b'/'
        {
            index += 1;
        }
        let name = input[name_start..index].trim().to_ascii_lowercase();
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }

        let mut value = String::new();
        if index < bytes.len() && bytes[index] == b'=' {
            index += 1;
            while index < bytes.len() && bytes[index].is_ascii_whitespace() {
                index += 1;
            }
            if index < bytes.len() && (bytes[index] == b'"' || bytes[index] == b'\'') {
                let quote = bytes[index];
                index += 1;
                let value_start = index;
                while index < bytes.len() && bytes[index] != quote {
                    index += 1;
                }
                input[value_start..index.min(bytes.len())].clone_into(&mut value);
                index = (index + 1).min(bytes.len());
            } else {
                let value_start = index;
                while index < bytes.len() && !bytes[index].is_ascii_whitespace() {
                    index += 1;
                }
                input[value_start..index].clone_into(&mut value);
            }
        }

        if !name.is_empty() {
            value.truncate(
                (0..=value.len().min(MAX_ATTR_CHARS))
                    .rev()
                    .find(|i| value.is_char_boundary(*i))
                    .unwrap_or(0),
            );
            attrs.entry(name).or_insert(value);
        }
    }
    attrs
}

/// Decode the HTML entities that appear in prose: a short named list plus numeric forms. An
/// unrecognised entity is left as written, not deleted.
#[must_use]
pub fn decode_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_owned();
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;

    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        // A `&` with no `;` within a few characters is an ampersand in prose, not an entity.
        let Some(end) = tail[1..].find(';').filter(|offset| *offset <= 10) else {
            out.push('&');
            rest = &tail[1..];
            continue;
        };
        let name = &tail[1..=end];
        let decoded = match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" | "#39" => Some('\''),
            "nbsp" | "#160" => Some(' '),
            "mdash" => Some('—'),
            "ndash" => Some('–'),
            "hellip" => Some('…'),
            "copy" => Some('©'),
            "reg" => Some('®'),
            "trade" => Some('™'),
            "rsquo" => Some('\u{2019}'),
            "lsquo" => Some('\u{2018}'),
            "ldquo" => Some('\u{201c}'),
            "rdquo" => Some('\u{201d}'),
            other => other
                .strip_prefix('#')
                .and_then(|digits| match digits.strip_prefix(['x', 'X']) {
                    Some(hex) => u32::from_str_radix(hex, 16).ok(),
                    None => digits.parse::<u32>().ok(),
                })
                .and_then(char::from_u32),
        };
        match decoded {
            Some(c) => out.push(c),
            None => out.push_str(&tail[..=end + 1]),
        }
        rest = &tail[end + 2..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Url {
        Url::parse("https://brand.example/pricing").expect("valid base")
    }

    const PAGE: &str = r#"<!DOCTYPE html>
<html lang="en">
<head>
  <title>Pricing &mdash; Brand</title>
  <meta name="description" content="Plans from $24. Cancel anytime.">
  <meta property="og:title" content="Brand pricing">
  <meta property="og:image" content="/og/pricing.png">
  <link rel="apple-touch-icon" href="/icons/touch.png">
  <style>:root { --brand: #5b5bff; --ground: rgb(10, 10, 12); --radius: 14px; }</style>
</head>
<body>
  <header><img src="/img/logo.svg" alt="Brand logo" class="site-logo"></header>
  <h1>Simple pricing</h1>
  <p>Start free. <strong>Upgrade</strong> when you ship.</p>
  <h2>Plans</h2>
  <script>var tracking = "do not read me";</script>
  <noscript>enable javascript</noscript>
  <a href="/faq">FAQ</a> <a href="https://other.example/">Partner</a>
  <a href="/faq#top">FAQ again</a>
</body>
</html>"#;

    #[test]
    fn the_six_facts_a_brand_context_needs_come_out_of_one_pass() {
        let page = extract(PAGE, &base());
        assert_eq!(page.title.as_deref(), Some("Pricing — Brand"));
        assert_eq!(
            page.description.as_deref(),
            Some("Plans from $24. Cancel anytime.")
        );
        assert_eq!(
            page.meta.get("og:title").map(String::as_str),
            Some("Brand pricing")
        );
        assert_eq!(
            page.headings[0],
            Heading {
                level: 1,
                text: "Simple pricing".to_owned()
            }
        );
        assert_eq!(page.headings[1].level, 2);
        assert_eq!(
            page.logo_url.as_deref(),
            Some("https://brand.example/img/logo.svg")
        );
    }

    #[test]
    fn script_and_style_text_never_becomes_body_copy() {
        // Script and style content must not reach the brand context.
        let page = extract(PAGE, &base());
        assert!(!page.text.contains("do not read me"), "{}", page.text);
        assert!(!page.text.contains("--brand"), "{}", page.text);
        assert!(!page.text.contains("enable javascript"), "{}", page.text);
        assert!(page.text.contains("Start free."), "{}", page.text);
    }

    #[test]
    fn adjacent_blocks_are_separated_by_a_break_rather_than_a_space() {
        // Blocks are separated by a line break, not glued or joined by a space, so the sentence
        // splitter in `crates/agent` can tell a heading from the paragraph under it.
        let page = extract("<p>Ship</p><p>faster</p><li>today</li>", &base());
        assert_eq!(page.text, "Ship\nfaster\ntoday");
    }

    #[test]
    fn a_paragraph_that_wraps_in_the_source_stays_one_line() {
        // A source line break inside a `<p>` must not split the paragraph, or a verbatim quote
        // fails the grounding check. The result must not depend on minification.
        let wrapped = extract(
            "<p>Looptake reads your site\nand posts every day.</p>",
            &base(),
        );
        let minified = extract(
            "<p>Looptake reads your site and posts every day.</p>",
            &base(),
        );
        assert_eq!(wrapped.text, minified.text);
        assert_eq!(
            wrapped.text,
            "Looptake reads your site and posts every day."
        );
    }

    #[test]
    fn the_social_card_is_the_logo_only_when_nothing_better_was_marked_up() {
        // The social card loses to `<img class="logo">` and wins against nothing.
        let card_only = extract(
            r#"<html><head><meta property="og:image" content="/og/home.png"></head>
               <body><p>Nothing here is marked up as a mark.</p></body></html>"#,
            &base(),
        );
        assert_eq!(
            card_only.logo_url.as_deref(),
            Some("https://brand.example/og/home.png")
        );

        let marked_up = extract(
            r#"<html><head><meta property="og:image" content="/og/home.png"></head>
               <body><img class="site-logo" src="/mark.svg"></body></html>"#,
            &base(),
        );
        assert_eq!(
            marked_up.logo_url.as_deref(),
            Some("https://brand.example/mark.svg")
        );
    }

    #[test]
    fn nested_markup_inside_a_heading_is_one_heading() {
        let page = extract("<h1>Marketing <em>that ships</em></h1>", &base());
        assert_eq!(page.headings.len(), 1);
        assert_eq!(page.headings[0].text, "Marketing that ships");
    }

    #[test]
    fn links_are_absolute_deduplicated_and_fragment_free() {
        // `/pricing` and `/pricing#faq` are one page.
        let page = extract(PAGE, &base());
        assert_eq!(
            page.links,
            [
                "https://brand.example/faq".to_owned(),
                "https://other.example/".to_owned(),
            ]
        );
    }

    #[test]
    fn schemes_that_are_not_web_urls_never_reach_the_link_list() {
        // These never reach a fetch, but would reach a rendered brand context.
        let html = r#"<a href="javascript:alert(1)">x</a><a href="mailto:a@b.c">y</a>
                      <a href="data:text/html,<h1>z</h1>">z</a><a href="/ok">ok</a>"#;
        let page = extract(html, &base());
        assert_eq!(page.links, ["https://brand.example/ok".to_owned()]);
    }

    #[test]
    fn css_custom_properties_yield_colours_and_nothing_else() {
        // Only colour-valued properties are kept.
        let page = extract(PAGE, &base());
        assert_eq!(
            page.css_variables.get("--brand").map(String::as_str),
            Some("#5b5bff")
        );
        assert_eq!(
            page.css_variables.get("--ground").map(String::as_str),
            Some("#0a0a0c")
        );
        assert!(!page.css_variables.contains_key("--radius"));
    }

    #[test]
    fn an_inline_style_attribute_is_read_as_well() {
        // A server-rendered theme puts the palette here, invisible to a `<style>`-only scan.
        let page = extract(r#"<div style="--accent:#00e5a0">x</div>"#, &base());
        assert_eq!(
            page.css_variables.get("--accent").map(String::as_str),
            Some("#00e5a0")
        );
    }

    #[test]
    fn a_var_reference_is_not_mistaken_for_a_declaration() {
        let mut out = BTreeMap::new();
        read_css_variables(
            "a { color: var(--brand); } :root { --brand: #123456 }",
            &mut out,
        );
        assert_eq!(out.get("--brand").map(String::as_str), Some("#123456"));
        assert_eq!(out.len(), 1);
    }

    #[test]
    fn the_first_declaration_of_a_property_wins() {
        // The later one is usually a dark-theme override.
        let mut out = BTreeMap::new();
        read_css_variables(
            ":root{--bg:#ffffff} @media (prefers-color-scheme: dark){:root{--bg:#000000}}",
            &mut out,
        );
        assert_eq!(out.get("--bg").map(String::as_str), Some("#ffffff"));
    }

    #[test]
    fn colour_values_normalise_to_six_digit_hex() {
        assert_eq!(normalise_colour("#FFF").as_deref(), Some("#ffffff"));
        assert_eq!(normalise_colour("#5B5BFF").as_deref(), Some("#5b5bff"));
        assert_eq!(normalise_colour("#5b5bffcc").as_deref(), Some("#5b5bff"));
        assert_eq!(
            normalise_colour("rgb(91, 91, 255)").as_deref(),
            Some("#5b5bff")
        );
        assert_eq!(
            normalise_colour("rgba(0 0 0 / 0.5)").as_deref(),
            Some("#000000")
        );
        assert_eq!(normalise_colour("14px"), None);
        assert_eq!(normalise_colour("var(--other)"), None);
        assert_eq!(normalise_colour("rgb(300, 0, 0)"), None);
    }

    #[test]
    fn the_logo_beats_the_hero_image_and_the_favicon() {
        // First-match would pick the hero illustration.
        let html = r#"<img src="/hero.png" alt="A laptop">
                      <link rel="icon" href="/favicon.ico">
                      <img src="/brand-logo.svg" alt="Brand">"#;
        let page = extract(html, &base());
        assert_eq!(
            page.logo_url.as_deref(),
            Some("https://brand.example/brand-logo.svg")
        );
    }

    #[test]
    fn an_icon_is_used_when_there_is_no_logo_image() {
        let page = extract(r#"<link rel="icon" href="/favicon.png">"#, &base());
        assert_eq!(
            page.logo_url.as_deref(),
            Some("https://brand.example/favicon.png")
        );
    }

    #[test]
    fn noindex_is_recorded_so_a_thank_you_page_does_not_become_the_brand() {
        let page = extract(
            r#"<meta name="robots" content="noindex, nofollow">"#,
            &base(),
        );
        assert!(page.noindex);
        assert!(page.nofollow);
        assert!(!extract("<p>x</p>", &base()).noindex);
    }

    #[test]
    fn malformed_markup_still_yields_its_content() {
        // Unclosed tags, unquoted attributes, a stray `<` in prose: all common on real pages.
        let html = "<p class=lead>5 < 10 and rising<p>second<div><span>third</html>";
        let page = extract(html, &base());
        assert!(page.text.contains("rising"), "{}", page.text);
        assert!(page.text.contains("second"), "{}", page.text);
        assert!(page.text.contains("third"), "{}", page.text);
    }

    #[test]
    fn a_comment_containing_markup_does_not_suppress_the_page() {
        // A commented-out `<script>` opening tag would otherwise suppress everything after it.
        let html = "<!-- <script> --><p>visible</p><!-- trailing";
        let page = extract(html, &base());
        assert_eq!(page.text, "visible");
    }

    #[test]
    fn entities_decode_in_text_and_in_attributes() {
        let page = extract(
            r#"<title>A &amp; B</title><p>caf&#233; &rsquo;s &unknownentity;</p>
               <a href="/s?a=1&amp;b=2">x</a>"#,
            &base(),
        );
        assert_eq!(page.title.as_deref(), Some("A & B"));
        assert!(page.text.contains("café"), "{}", page.text);
        assert!(
            page.text.contains("&unknownentity;"),
            "an unknown entity stays visible"
        );
        assert_eq!(page.links, ["https://brand.example/s?a=1&b=2".to_owned()]);
    }

    #[test]
    fn body_text_is_capped_at_a_prompt_sized_budget() {
        let html = format!("<p>{}</p>", "word ".repeat(20_000));
        let page = extract(&html, &base());
        assert!(page.text.chars().count() <= MAX_BODY_TEXT_CHARS);
        assert!(
            page.text.chars().count() > MAX_BODY_TEXT_CHARS - 10,
            "the cap is nearly filled"
        );
    }

    #[test]
    fn a_page_of_pure_whitespace_does_not_fill_the_budget_with_spaces() {
        // Collapsing as we go keeps indentation from consuming the cap.
        let html = format!("<p>{}</p><p>the actual copy</p>", " ".repeat(50_000));
        let page = extract(&html, &base());
        assert_eq!(page.text, "the actual copy");
    }

    #[test]
    fn a_deeply_nested_page_terminates() {
        // No recursion: a depth bomb is a bounded loop, not a stack overflow.
        let html = "<div>".repeat(50_000) + "deep" + &"</div>".repeat(50_000);
        let page = extract(&html, &base());
        assert!(page.text.contains("deep"));
    }

    #[test]
    fn the_headline_prefers_the_line_the_author_wrote_for_sharing() {
        let page = extract(PAGE, &base());
        assert_eq!(page.headline(), Some("Brand pricing"));
        assert_eq!(page.summary(), Some("Plans from $24. Cancel anytime."));

        let bare = extract("<h1>Only a heading</h1>", &base());
        assert_eq!(bare.headline(), Some("Only a heading"));
        assert_eq!(bare.summary(), None);
    }

    #[test]
    fn an_empty_document_is_an_empty_extract_rather_than_a_failure() {
        // One unreadable page must not lose the others.
        let page = extract("", &base());
        assert_eq!(page, PageExtract::default());
        assert!(
            extract("not html at all, just prose", &base())
                .text
                .contains("prose")
        );
    }
}
