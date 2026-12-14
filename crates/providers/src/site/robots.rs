//! `robots.txt`, parsed the way major crawlers parse it. We obey it so one customer cannot get our
//! shared egress addresses blocked for everyone.
//!
//! Longest match wins and `Allow` breaks ties; the most specific user-agent group wins (no
//! union); `*` and `$` are supported. An unreachable file is decided by the caller with
//! [`RobotsTxt::allow_all`] (`404`) or [`RobotsTxt::deny_all`] (`5xx`, timeout).

use percent_encoding::percent_decode_str;

/// The longest `robots.txt` we read (Google's limit is 500 KiB). The excess is ignored, not an
/// error.
pub const MAX_ROBOTS_BYTES: usize = 512 * 1024;

/// One `Allow` or `Disallow` rule.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Rule {
    /// The path pattern, still carrying any `*` and trailing `$`.
    pattern: String,
    /// Whether a match permits the fetch.
    allow: bool,
}

impl Rule {
    /// How specific this rule is, for the longest-match comparison: the pattern's length in bytes,
    /// as the de-facto standard specifies.
    fn specificity(&self) -> usize {
        self.pattern.len()
    }
}

/// The rules that apply to us.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RobotsTxt {
    rules: Vec<Rule>,
    crawl_delay_ms: Option<u64>,
    sitemaps: Vec<String>,
}

impl RobotsTxt {
    /// No rules: everything is crawlable. What a `404` on `/robots.txt` means.
    #[must_use]
    pub fn allow_all() -> Self {
        Self::default()
    }

    /// Everything is refused. What a `5xx` or a timeout on `/robots.txt` means.
    #[must_use]
    pub fn deny_all() -> Self {
        Self {
            rules: vec![Rule {
                pattern: "/".to_owned(),
                allow: false,
            }],
            crawl_delay_ms: None,
            sitemaps: Vec::new(),
        }
    }

    /// Parse a file for `user_agent`, matched case-insensitively as a prefix of the product token.
    #[must_use]
    pub fn parse(body: &str, user_agent: &str) -> Self {
        let body = if body.len() > MAX_ROBOTS_BYTES {
            // Cut on a char boundary: slicing UTF-8 at an arbitrary byte panics.
            let cut = (0..=MAX_ROBOTS_BYTES)
                .rev()
                .find(|i| body.is_char_boundary(*i))
                .unwrap_or(0);
            &body[..cut]
        } else {
            body
        };
        let wanted = product_token(user_agent);

        // Rules that named us, and rules from the wildcard group. The specific group wins outright.
        let mut specific = Group::default();
        let mut wildcard = Group::default();
        let mut current: Vec<Target> = Vec::new();
        // A blank line ends a group, but consecutive `User-agent` lines share the rules that follow.
        let mut collecting_agents = false;
        let mut sitemaps: Vec<String> = Vec::new();

        for raw in body.lines() {
            let line = strip_comment(raw).trim();
            if line.is_empty() {
                current.clear();
                collecting_agents = false;
                continue;
            }
            let Some((field, value)) = split_field(line) else {
                continue;
            };
            let value = value.trim();

            match field.as_str() {
                "user-agent" => {
                    if !collecting_agents {
                        current.clear();
                        collecting_agents = true;
                    }
                    let token = product_token(value);
                    if token == "*" {
                        current.push(Target::Wildcard);
                    } else if wanted.starts_with(&token) && !token.is_empty() {
                        current.push(Target::Specific);
                    }
                }
                "sitemap" => {
                    // Sitemap lines are group-independent by specification.
                    if !value.is_empty() {
                        sitemaps.push(value.to_owned());
                    }
                }
                "allow" | "disallow" => {
                    collecting_agents = false;
                    let allow = field == "allow";
                    // An empty `Disallow:` means "nothing is disallowed", not a match-all rule.
                    if !allow && value.is_empty() {
                        continue;
                    }
                    let rule = Rule {
                        pattern: normalise_pattern(value),
                        allow,
                    };
                    for target in &current {
                        match target {
                            Target::Specific => specific.rules.push(rule.clone()),
                            Target::Wildcard => wildcard.rules.push(rule.clone()),
                        }
                    }
                }
                "crawl-delay" => {
                    collecting_agents = false;
                    if let Some(ms) = parse_delay_ms(value) {
                        for target in &current {
                            match target {
                                Target::Specific => specific.crawl_delay_ms = Some(ms),
                                Target::Wildcard => wildcard.crawl_delay_ms = Some(ms),
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        let group = if specific.is_empty() {
            wildcard
        } else {
            specific
        };
        Self {
            rules: group.rules,
            crawl_delay_ms: group.crawl_delay_ms,
            sitemaps,
        }
    }

    /// Whether `path` may be fetched.
    ///
    /// `path` is the URL path plus query, e.g. `/blog/post?ref=x`.
    #[must_use]
    pub fn allows(&self, path: &str) -> bool {
        let path = if path.starts_with('/') {
            path.to_owned()
        } else {
            format!("/{path}")
        };
        // Percent-decoded so `/%61dmin` cannot slip past `Disallow: /admin`. Lossy, so invalid
        // UTF-8 does not fail the crawl.
        let decoded = percent_decode_str(&path).decode_utf8_lossy().into_owned();

        let mut best: Option<&Rule> = None;
        for rule in &self.rules {
            if !matches_pattern(&rule.pattern, &decoded) {
                continue;
            }
            let better = match best {
                None => true,
                // Longest match wins; on a tie `Allow` wins.
                Some(current) => {
                    rule.specificity() > current.specificity()
                        || (rule.specificity() == current.specificity()
                            && rule.allow
                            && !current.allow)
                }
            };
            if better {
                best = Some(rule);
            }
        }
        best.is_none_or(|rule| rule.allow)
    }

    /// The polite delay between requests, when the site asked for one.
    #[must_use]
    pub const fn crawl_delay_ms(&self) -> Option<u64> {
        self.crawl_delay_ms
    }

    /// Every `Sitemap:` line, in file order.
    #[must_use]
    pub fn sitemaps(&self) -> &[String] {
        &self.sitemaps
    }
}

/// Which group a rule belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    /// A group that named us.
    Specific,
    /// A `User-agent: *` group.
    Wildcard,
}

#[derive(Debug, Default)]
struct Group {
    rules: Vec<Rule>,
    crawl_delay_ms: Option<u64>,
}

impl Group {
    fn is_empty(&self) -> bool {
        self.rules.is_empty() && self.crawl_delay_ms.is_none()
    }
}

/// The lowercase product token of a user agent string: `LooptakeBot/0.1 (+…)` → `looptakebot`.
fn product_token(agent: &str) -> String {
    agent
        .trim()
        .split(['/', ' '])
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
}

/// Drop a `#` comment, which may appear anywhere on a line.
fn strip_comment(line: &str) -> &str {
    line.split('#').next().unwrap_or("")
}

/// Split `field: value`, lowercasing the field.
fn split_field(line: &str) -> Option<(String, &str)> {
    let (field, value) = line.split_once(':')?;
    Some((field.trim().to_ascii_lowercase(), value))
}

/// A `Crawl-delay` in seconds, possibly fractional, as milliseconds. No floating point, so a
/// `NaN` cannot reach a duration constructor and panic.
fn parse_delay_ms(value: &str) -> Option<u64> {
    let value = value.trim();
    let (whole, fraction) = value.split_once('.').unwrap_or((value, ""));
    let seconds: u64 = whole.parse().ok()?;
    let millis: u64 = fraction
        .chars()
        .filter(char::is_ascii_digit)
        .chain("000".chars())
        .take(3)
        .collect::<String>()
        .parse()
        .unwrap_or(0);
    Some(seconds.saturating_mul(1_000).saturating_add(millis))
}

/// Normalise a rule pattern: percent-decoded, leading slash guaranteed.
fn normalise_pattern(value: &str) -> String {
    let decoded = percent_decode_str(value).decode_utf8_lossy().into_owned();
    if decoded.starts_with('/') || decoded.starts_with('*') {
        decoded
    } else {
        format!("/{decoded}")
    }
}

/// Glob match with `*` (any run of characters) and a trailing `$` (end anchor). A backtracking
/// scan, not a regex, so a hostile pattern has no catastrophic case.
fn matches_pattern(pattern: &str, path: &str) -> bool {
    let (pattern, anchored) = match pattern.strip_suffix('$') {
        Some(stripped) => (stripped, true),
        None => (pattern, false),
    };

    let mut segments = pattern.split('*');
    let Some(first) = segments.next() else {
        return true;
    };
    let Some(mut rest) = path.strip_prefix(first) else {
        return false;
    };

    let mut last_segment_empty = true;
    for segment in segments {
        last_segment_empty = segment.is_empty();
        if segment.is_empty() {
            continue;
        }
        match rest.find(segment) {
            Some(index) => rest = &rest[index + segment.len()..],
            None => return false,
        }
    }

    // `$` anchors the end. A pattern ending in `*` consumed everything by definition, so the
    // anchor is satisfied; otherwise the remainder must be empty.
    !anchored || rest.is_empty() || last_segment_empty && pattern.ends_with('*')
}

#[cfg(test)]
mod tests {
    use super::*;

    const AGENT: &str = "LooptakeBot/0.1.0 (+https://looptake.com/bot)";

    #[test]
    fn an_empty_file_allows_everything() {
        let robots = RobotsTxt::parse("", AGENT);
        assert!(robots.allows("/"));
        assert!(robots.allows("/anything/at/all"));
    }

    #[test]
    fn a_wildcard_group_applies_to_us() {
        let robots = RobotsTxt::parse("User-agent: *\nDisallow: /admin\n", AGENT);
        assert!(!robots.allows("/admin"));
        assert!(
            !robots.allows("/admin/users"),
            "a prefix rule covers everything under it"
        );
        assert!(robots.allows("/blog"));
    }

    #[test]
    fn allow_beats_disallow_at_equal_length_and_length_beats_everything() {
        // A first-match parser would refuse the whole site here.
        let robots = RobotsTxt::parse("User-agent: *\nDisallow: /\nAllow: /blog/\n", AGENT);
        assert!(!robots.allows("/"));
        assert!(!robots.allows("/pricing"));
        assert!(robots.allows("/blog/"), "the longer Allow wins");
        assert!(robots.allows("/blog/post-1"));
    }

    #[test]
    fn a_group_naming_us_replaces_the_wildcard_group_rather_than_adding_to_it() {
        // A site that grants us access must not be refused by its own `*` group.
        let file = "User-agent: *\nDisallow: /\n\nUser-agent: LooptakeBot\nDisallow: /private\n";
        let robots = RobotsTxt::parse(file, AGENT);
        assert!(
            robots.allows("/pricing"),
            "our own group says nothing about /pricing"
        );
        assert!(!robots.allows("/private"));

        // A bot that is not us still gets the wildcard group.
        let other = RobotsTxt::parse(file, "SomeOtherBot/1.0");
        assert!(!other.allows("/pricing"));
    }

    #[test]
    fn several_agent_lines_share_one_rule_block() {
        let file = "User-agent: LooptakeBot\nUser-agent: OtherBot\nDisallow: /x\n";
        assert!(!RobotsTxt::parse(file, AGENT).allows("/x"));
        assert!(!RobotsTxt::parse(file, "OtherBot").allows("/x"));
        assert!(RobotsTxt::parse(file, "ThirdBot").allows("/x"));
    }

    #[test]
    fn an_empty_disallow_means_nothing_is_disallowed() {
        // `Disallow:` with no value means "allow everything".
        let robots = RobotsTxt::parse("User-agent: *\nDisallow:\n", AGENT);
        assert!(robots.allows("/"));
        assert!(robots.allows("/anything"));
    }

    #[test]
    fn wildcards_and_end_anchors_are_honoured() {
        let robots = RobotsTxt::parse(
            "User-agent: *\nDisallow: /*.pdf$\nDisallow: /a/*/secret\n",
            AGENT,
        );
        assert!(!robots.allows("/files/report.pdf"));
        assert!(robots.allows("/files/report.pdf.html"), "$ anchors the end");
        assert!(!robots.allows("/a/b/secret"));
        assert!(robots.allows("/a/b/public"));
    }

    #[test]
    fn percent_encoding_cannot_be_used_to_slip_past_a_rule() {
        let robots = RobotsTxt::parse("User-agent: *\nDisallow: /admin\n", AGENT);
        assert!(!robots.allows("/%61dmin"));
        assert!(!robots.allows("/admin?x=1"));
    }

    #[test]
    fn comments_and_odd_casing_parse() {
        let robots = RobotsTxt::parse(
            "# leading comment\nUSER-AGENT: *   # who\nDISALLOW: /tmp  # what\n",
            AGENT,
        );
        assert!(!robots.allows("/tmp/file"));
    }

    #[test]
    fn a_blank_line_ends_a_group() {
        // Without this, the `Disallow` below would attach to the wildcard group above it.
        let file = "User-agent: SomeoneElse\nDisallow: /\n\nUser-agent: *\nAllow: /\n";
        assert!(RobotsTxt::parse(file, AGENT).allows("/pricing"));
    }

    #[test]
    fn sitemaps_and_crawl_delay_are_read() {
        let robots = RobotsTxt::parse(
            "Sitemap: https://brand.example/sitemap.xml\nUser-agent: *\nCrawl-delay: 1.5\n",
            AGENT,
        );
        assert_eq!(robots.sitemaps(), ["https://brand.example/sitemap.xml"]);
        assert_eq!(robots.crawl_delay_ms(), Some(1_500));
    }

    #[test]
    fn a_hostile_crawl_delay_cannot_panic_or_stall_forever() {
        // Value from a stranger's file reaches a sleep; `NaN` must not panic.
        assert_eq!(parse_delay_ms("nan"), None);
        assert_eq!(parse_delay_ms("-5"), None);
        assert_eq!(parse_delay_ms("99999999999999999999"), None);
        assert_eq!(parse_delay_ms("0.25"), Some(250));
        assert_eq!(parse_delay_ms("2"), Some(2_000));
    }

    #[test]
    fn an_unreachable_file_is_a_decision_the_caller_makes() {
        // A 404 means "no rules"; a 500 means "we do not know", so refuse.
        assert!(RobotsTxt::allow_all().allows("/anything"));
        assert!(!RobotsTxt::deny_all().allows("/"));
        assert!(!RobotsTxt::deny_all().allows("/anything"));
    }

    #[test]
    fn an_over_long_file_is_truncated_rather_than_refused() {
        let padding = "# ".to_owned() + &"x".repeat(MAX_ROBOTS_BYTES);
        let file = format!("User-agent: *\nDisallow: /admin\n{padding}\nDisallow: /late\n");
        let robots = RobotsTxt::parse(&file, AGENT);
        assert!(
            !robots.allows("/admin"),
            "the rules before the cut still apply"
        );
        assert!(
            robots.allows("/late"),
            "and the ones past it are simply not read"
        );
    }

    #[test]
    fn truncation_does_not_panic_on_a_multibyte_boundary() {
        // Attacker-influenced input: slicing UTF-8 at an arbitrary byte would panic.
        let file = "é".repeat(MAX_ROBOTS_BYTES);
        let robots = RobotsTxt::parse(&file, AGENT);
        assert!(robots.allows("/"));
    }
}
