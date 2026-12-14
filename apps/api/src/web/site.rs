//! The built web app (`apps/web/dist`) and the rules it ships for its host: `_headers` (security
//! and cache headers per path) and `_redirects` (token-in-path pages served by one shell). The
//! same files configure the Cloudflare worker that serves Looptake Cloud, so one copy of each rule
//! serves both.

use std::path::{Component, Path, PathBuf};

use axum::http::{HeaderMap, HeaderName, HeaderValue};

/// Where the built app is, relative to the working directory. The image puts it there.
pub const SITE_DIR: &str = "apps/web/dist";

/// One `_headers` block: a path pattern, the headers it detaches (`! Name`) and those it sets.
#[derive(Debug, Clone, PartialEq, Eq)]
struct HeaderRule {
    pattern: String,
    detach: Vec<HeaderName>,
    set: Vec<(HeaderName, HeaderValue)>,
}

/// One `_redirects` line with status 200: the page at `from` is served from `to`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Rewrite {
    from: String,
    to: String,
}

/// The built app and its rules.
#[derive(Debug, Clone)]
pub struct Site {
    root: PathBuf,
    headers: Vec<HeaderRule>,
    rewrites: Vec<Rewrite>,
    /// Origins outside this one that pages load media from or upload to: the bucket and the CDN.
    media_origins: Vec<String>,
}

impl Site {
    /// Read the rules from `root`. A missing site serves nothing; the API still works.
    #[must_use]
    pub fn load(root: PathBuf, media_origins: Vec<String>) -> Self {
        let read = |name: &str| std::fs::read_to_string(root.join(name)).unwrap_or_default();
        if !root.join("index.html").is_file() {
            tracing::warn!(root = %root.display(), "no built web app; only the API is served");
        }
        Self {
            headers: parse_headers(&read("_headers")),
            rewrites: parse_rewrites(&read("_redirects")),
            media_origins,
            root,
        }
    }

    /// The file for a request path, or `None`. `/a` is `a.html` or `a/index.html` (the build
    /// writes one file per page); a path with `..` or a dot segment never resolves.
    #[must_use]
    pub fn resolve(&self, path: &str) -> Option<PathBuf> {
        let path = self.rewrite(path);
        let relative = Path::new(path.trim_start_matches('/'));
        if relative
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
            || path.split('/').any(|segment| segment.starts_with('.'))
        {
            return None;
        }
        let base = self.root.join(relative);
        let candidates = [
            base.clone(),
            base.with_added_extension("html"),
            base.join("index.html"),
        ];
        candidates.into_iter().find(|candidate| candidate.is_file())
    }

    /// The 404 page.
    #[must_use]
    pub fn not_found_page(&self) -> PathBuf {
        self.root.join("404.html")
    }

    /// A file of the site, read whole (the share shells).
    pub async fn read(&self, name: &str) -> std::io::Result<String> {
        tokio::fs::read_to_string(self.root.join(name)).await
    }

    /// The headers `_headers` gives `path`, with the media origins added to the content policy.
    pub fn apply(&self, path: &str, headers: &mut HeaderMap) {
        for rule in self
            .headers
            .iter()
            .filter(|rule| matches(&rule.pattern, path))
        {
            for name in &rule.detach {
                headers.remove(name);
            }
            for (name, value) in &rule.set {
                headers.append(name.clone(), value.clone());
            }
        }
        if !self.media_origins.is_empty()
            && let Some(policy) = headers
                .get(axum::http::header::CONTENT_SECURITY_POLICY)
                .and_then(|value| value.to_str().ok())
                .map(|policy| widen(policy, &self.media_origins))
                .and_then(|policy| HeaderValue::from_str(&policy).ok())
        {
            headers.insert(axum::http::header::CONTENT_SECURITY_POLICY, policy);
        }
    }

    fn rewrite<'a>(&'a self, path: &'a str) -> &'a str {
        self.rewrites
            .iter()
            .find(|rule| matches(&rule.from, path))
            .map_or(path, |rule| rule.to.as_str())
    }
}

/// Add `origins` to the directives a page loads media and uploads through.
fn widen(policy: &str, origins: &[String]) -> String {
    policy
        .split(';')
        .map(|directive| {
            let directive = directive.trim();
            let name = directive.split_whitespace().next().unwrap_or_default();
            if matches!(name, "img-src" | "media-src" | "connect-src") {
                format!("{directive} {}", origins.join(" "))
            } else {
                directive.to_owned()
            }
        })
        .filter(|directive| !directive.is_empty())
        .collect::<Vec<_>>()
        .join("; ")
}

/// Whether `path` matches a pattern where `*` stands for any run of characters.
fn matches(pattern: &str, path: &str) -> bool {
    let mut parts = pattern.split('*');
    let Some(first) = parts.next() else {
        return false;
    };
    let Some(mut rest) = path.strip_prefix(first) else {
        return false;
    };
    let parts: Vec<&str> = parts.collect();
    let Some((last, middle)) = parts.split_last() else {
        return rest.is_empty();
    };
    for part in middle {
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    rest.ends_with(last)
}

/// `_headers`: a line starting with `/` opens a block; indented `Name: value` lines set a header
/// and `! Name` detaches one set by an earlier block. `#` starts a comment.
fn parse_headers(text: &str) -> Vec<HeaderRule> {
    let mut rules: Vec<HeaderRule> = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if !line.starts_with(char::is_whitespace) {
            rules.push(HeaderRule {
                pattern: trimmed.to_owned(),
                detach: Vec::new(),
                set: Vec::new(),
            });
            continue;
        }
        let Some(rule) = rules.last_mut() else {
            continue;
        };
        if let Some(name) = trimmed.strip_prefix('!') {
            if let Ok(name) = HeaderName::try_from(name.trim()) {
                rule.detach.push(name);
            }
        } else if let Some((name, value)) = trimmed.split_once(':')
            && let (Ok(name), Ok(value)) = (
                HeaderName::try_from(name.trim()),
                HeaderValue::from_str(value.trim()),
            )
        {
            rule.set.push((name, value));
        }
    }
    rules
}

/// `_redirects`: `from to status`. Only status 200 (serve `to` at `from`) is used by the site.
fn parse_rewrites(text: &str) -> Vec<Rewrite> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            match fields.as_slice() {
                [from, to, "200"] => Some(Rewrite {
                    from: (*from).to_owned(),
                    to: (*to).to_owned(),
                }),
                _ => None,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADERS: &str = "\
# comment
/*
  X-Content-Type-Options: nosniff
  Content-Security-Policy: img-src 'self'; connect-src 'self'; frame-ancestors 'none'

/embed
  ! Content-Security-Policy
  Content-Security-Policy: frame-ancestors *; media-src 'self' https:

/_astro/*
  Cache-Control: public, max-age=31536000, immutable
";

    fn site(origins: Vec<String>) -> Site {
        Site {
            root: PathBuf::from("/nowhere"),
            headers: parse_headers(HEADERS),
            rewrites: parse_rewrites("# x\n/review/*  /review  200\n/old /new 301\n"),
            media_origins: origins,
        }
    }

    fn header(headers: &HeaderMap, name: &str) -> Option<String> {
        headers
            .get(name)
            .map(|value| value.to_str().expect("text").to_owned())
    }

    #[test]
    fn every_matching_block_applies_in_order_and_a_detach_drops_the_inherited_header() {
        let site = site(Vec::new());
        let mut page = HeaderMap::new();
        site.apply("/app/posts", &mut page);
        assert_eq!(
            header(&page, "x-content-type-options").as_deref(),
            Some("nosniff")
        );
        assert!(header(&page, "cache-control").is_none());

        let mut player = HeaderMap::new();
        site.apply("/embed", &mut player);
        assert_eq!(
            player.get_all("content-security-policy").iter().count(),
            1,
            "the player has its own policy only"
        );
        assert!(
            header(&player, "content-security-policy")
                .expect("csp")
                .contains("frame-ancestors *")
        );

        let mut asset = HeaderMap::new();
        site.apply("/_astro/app.js", &mut asset);
        assert!(
            header(&asset, "cache-control")
                .expect("cache")
                .contains("immutable")
        );
    }

    #[test]
    fn the_media_origins_join_the_directives_that_load_media() {
        let site = site(vec!["https://bucket.example".to_owned()]);
        let mut page = HeaderMap::new();
        site.apply("/app", &mut page);
        let policy = header(&page, "content-security-policy").expect("csp");
        assert!(
            policy.contains("img-src 'self' https://bucket.example"),
            "{policy}"
        );
        assert!(
            policy.contains("connect-src 'self' https://bucket.example"),
            "{policy}"
        );
        assert!(policy.contains("frame-ancestors 'none'"), "{policy}");
        assert!(!policy.contains("frame-ancestors 'none' https"), "{policy}");
    }

    #[test]
    fn patterns_match_a_whole_path_with_a_splat() {
        assert!(matches("/*", "/"));
        assert!(matches("/_astro/*", "/_astro/a.js"));
        assert!(!matches("/_astro/*", "/_astr"));
        assert!(matches("/s", "/s"));
        assert!(!matches("/s", "/s/x"));
        assert!(matches("/a/*/b", "/a/x/y/b"));
    }

    #[test]
    fn a_token_page_is_served_by_its_shell_and_other_redirects_are_ignored() {
        let site = site(Vec::new());
        assert_eq!(site.rewrite("/review/abc"), "/review");
        assert_eq!(site.rewrite("/old"), "/old");
    }

    #[test]
    fn no_path_escapes_the_site() {
        let site = site(Vec::new());
        assert_eq!(site.resolve("/../etc/passwd"), None);
        assert_eq!(site.resolve("/.env"), None);
        assert_eq!(site.resolve("/a/./b"), None);
    }
}
