//! The brand context: what `crates/agent` derives from a website, and what every generated video
//! is written against.
//!
//! Derived once by crawling the site, then re-read for every suggestion; an empty `identity` yields
//! generic videos, so validation is strict. Staleness is decided by the caller with a [`Clock`].

use chrono::{DateTime, TimeDelta, Utc};

use crate::clock::Clock;
use crate::deck::is_hex_color;
use crate::ids::WorkspaceId;

/// How long a derived brand context stays fresh before the worker re-crawls. Thirty days.
pub const BRAND_CONTEXT_MAX_AGE_DAYS: i64 = 30;

/// The colours a deck is composed in.
///
/// Three only (ground, foreground, one accent), so a video is recognisable and cannot become a
/// gradient soup.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Palette {
    /// Ground colour.
    pub bg: String,
    /// Text and foreground colour.
    pub fg: String,
    /// The single signal colour, used for one thing per frame.
    pub accent: String,
}

impl Palette {
    /// The house palette, used when a crawl finds nothing usable.
    #[must_use]
    pub fn looptake() -> Self {
        Self {
            bg: crate::deck::GROUND_COLOR.to_owned(),
            fg: "#f4f4f6".to_owned(),
            accent: "#5b5bff".to_owned(),
        }
    }

    /// Check every colour is a hex value the renderer accepts.
    ///
    /// # Errors
    ///
    /// [`BrandError::InvalidColor`] naming the offending field. Scraped palettes often hold
    /// `var(--brand)` or `rgb(...)`, which the renderer would draw as black.
    pub fn validate(&self) -> Result<(), BrandError> {
        for (field, value) in [("bg", &self.bg), ("fg", &self.fg), ("accent", &self.accent)] {
            if !is_hex_color(value) {
                return Err(BrandError::InvalidColor {
                    field,
                    value: value.chars().take(32).collect(),
                });
            }
        }
        Ok(())
    }
}

impl Default for Palette {
    fn default() -> Self {
        Self::looptake()
    }
}

/// One angle a piece of content can take.
///
/// Four fields rather than a free-text prompt: given only a title, a model invents the claim,
/// proof and pain, and the invented part is what customers object to.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContentAngle {
    /// The angle in a few words, used as the hook seed.
    pub title: String,
    /// The claim being made.
    pub premise: String,
    /// Why a viewer should believe it — a number, a customer, a demo.
    pub proof: String,
    /// The problem the viewer already has.
    pub audience_pain: String,
}

impl ContentAngle {
    /// Whether every field carries something.
    ///
    /// A blank `proof` yields a confident claim with nothing behind it.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        !self.title.trim().is_empty()
            && !self.premise.trim().is_empty()
            && !self.proof.trim().is_empty()
            && !self.audience_pain.trim().is_empty()
    }
}

/// Everything derived from a customer's website. One per workspace.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrandContext {
    /// The workspace this describes.
    pub workspace_id: WorkspaceId,
    /// What the company is, in its own words.
    pub identity: String,
    /// Who it sells to.
    pub audience: String,
    /// How it speaks.
    pub tone: String,
    /// The reasons to buy, most compelling first.
    pub value_props: Vec<String>,
    /// Angles the generation pipeline draws from.
    pub content_angles: Vec<ContentAngle>,
    /// Terms the brand ranks for or wants to.
    pub keywords: Vec<String>,
    /// Who it is compared against.
    pub competitors: Vec<String>,
    /// The three colours.
    pub palette: Palette,
    /// Logo, if the crawl found one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo_url: Option<String>,
    /// The URL this was derived from.
    pub source_url: String,
    /// When the crawl ran.
    pub refreshed_at: DateTime<Utc>,
}

impl BrandContext {
    /// Check the context is usable for generation.
    ///
    /// # Errors
    ///
    /// The first problem found. Runs before a generation batch, not after.
    pub fn validate(&self) -> Result<(), BrandError> {
        if self.identity.trim().is_empty() {
            return Err(BrandError::MissingField { field: "identity" });
        }
        if self.audience.trim().is_empty() {
            return Err(BrandError::MissingField { field: "audience" });
        }
        if self.source_url.trim().is_empty() {
            return Err(BrandError::MissingField { field: "sourceUrl" });
        }
        if !self.source_url.starts_with("http://") && !self.source_url.starts_with("https://") {
            return Err(BrandError::NotAWebUrl {
                value: self.source_url.chars().take(64).collect(),
            });
        }
        if self.value_props.iter().all(|prop| prop.trim().is_empty()) {
            return Err(BrandError::MissingField {
                field: "valueProps",
            });
        }
        if let Some(index) = self.content_angles.iter().position(|a| !a.is_complete()) {
            return Err(BrandError::IncompleteAngle { index });
        }
        self.palette.validate()
    }

    /// Whether the crawl is old enough to redo.
    ///
    /// Takes the clock so the worker's refresh sweep and tests run the same code.
    #[must_use]
    pub fn is_stale(&self, clock: &dyn Clock, max_age: TimeDelta) -> bool {
        clock.now().signed_duration_since(self.refreshed_at) > max_age
    }

    /// Whether the crawl is older than [`BRAND_CONTEXT_MAX_AGE_DAYS`].
    #[must_use]
    pub fn needs_refresh(&self, clock: &dyn Clock) -> bool {
        self.is_stale(clock, TimeDelta::days(BRAND_CONTEXT_MAX_AGE_DAYS))
    }
}

/// Why a brand context cannot be used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BrandError {
    /// A field the generation pipeline needs is blank.
    #[error("brand context is missing `{field}`")]
    MissingField {
        /// Which field.
        field: &'static str,
    },

    /// `source_url` is not an `http(s)` URL.
    ///
    /// Checked as a scheme prefix: this value goes to a crawler, and a `file://` or `javascript:`
    /// URL would be an SSRF with our credentials.
    #[error("`{value}` is not an http or https URL")]
    NotAWebUrl {
        /// The offending value, truncated.
        value: String,
    },

    /// A content angle is missing one of its four parts.
    #[error("content angle {index} is missing a title, premise, proof or audience pain")]
    IncompleteAngle {
        /// Position in `content_angles`.
        index: usize,
    },

    /// A palette colour is not a hex value.
    #[error("palette.{field}: `{value}` is not a hex colour")]
    InvalidColor {
        /// Which palette slot.
        field: &'static str,
        /// The offending value, truncated.
        value: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::FixedClock;

    fn instant(rfc3339: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(rfc3339)
            .expect("valid instant")
            .with_timezone(&Utc)
    }

    fn context() -> BrandContext {
        BrandContext {
            workspace_id: WorkspaceId::nil(),
            identity: "Looptake turns a website into a daily short-form video engine.".to_owned(),
            audience: "Founders and small marketing teams who ship faster than they market."
                .to_owned(),
            tone: "Direct, technical, no hype.".to_owned(),
            value_props: vec![
                "Paste a URL and get posts, not a blank editor.".to_owned(),
                "Publishing is automatic across three platforms.".to_owned(),
            ],
            content_angles: vec![ContentAngle {
                title: "Marketing that ships while you build".to_owned(),
                premise: "Founders postpone marketing because it needs a person, not a tool."
                    .to_owned(),
                proof: "Customers publish 30 posts a month without opening an editor.".to_owned(),
                audience_pain: "The product is done and nobody has heard of it.".to_owned(),
            }],
            keywords: vec![
                "short form video".to_owned(),
                "tiktok automation".to_owned(),
            ],
            competitors: vec!["clipforge".to_owned(), "heygen".to_owned()],
            palette: Palette::looptake(),
            logo_url: Some("https://looptake.com/logo.svg".to_owned()),
            source_url: "https://looptake.com".to_owned(),
            refreshed_at: instant("2026-08-01T00:00:00Z"),
        }
    }

    #[test]
    fn a_complete_context_validates() {
        context()
            .validate()
            .expect("the reference context must be valid");
    }

    #[test]
    fn a_context_with_no_identity_is_refused_before_it_generates_anything() {
        // An empty identity still produces videos, but generic ones.
        let mut brand = context();
        brand.identity = "   ".to_owned();
        assert_eq!(
            brand.validate(),
            Err(BrandError::MissingField { field: "identity" })
        );
    }

    #[test]
    fn a_context_with_no_value_props_is_refused() {
        let mut brand = context();
        brand.value_props = vec![String::new(), "  ".to_owned()];
        assert_eq!(
            brand.validate(),
            Err(BrandError::MissingField {
                field: "valueProps"
            })
        );
    }

    #[test]
    fn a_source_url_that_is_not_a_web_url_is_refused() {
        // This value goes to a crawler; a `file://` or `javascript:` URL would be an SSRF.
        for hostile in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "looptake.com",
            "//looptake.com",
        ] {
            let mut brand = context();
            brand.source_url = hostile.to_owned();
            assert_eq!(
                brand.validate(),
                Err(BrandError::NotAWebUrl {
                    value: hostile.to_owned()
                }),
                "{hostile} must be refused"
            );
        }
    }

    #[test]
    fn an_angle_missing_its_proof_is_refused() {
        // An angle with no proof generates a confident claim with nothing behind it.
        let mut brand = context();
        brand.content_angles[0].proof = String::new();
        assert_eq!(
            brand.validate(),
            Err(BrandError::IncompleteAngle { index: 0 })
        );
        assert!(!brand.content_angles[0].is_complete());
    }

    #[test]
    fn a_palette_colour_the_renderer_cannot_parse_is_refused() {
        // An unparseable scraped colour would render as a black box in the video.
        for (field, value) in [
            ("bg", "var(--ground)"),
            ("fg", "white"),
            ("accent", "rgb(91 91 255)"),
        ] {
            let mut brand = context();
            match field {
                "bg" => brand.palette.bg = value.to_owned(),
                "fg" => brand.palette.fg = value.to_owned(),
                _ => brand.palette.accent = value.to_owned(),
            }
            assert_eq!(
                brand.validate(),
                Err(BrandError::InvalidColor {
                    field,
                    value: value.to_owned()
                })
            );
        }
        Palette::looptake()
            .validate()
            .expect("the house palette must be valid");
    }

    #[test]
    fn staleness_is_measured_against_an_injected_clock() {
        // The worker's refresh sweep and this test run the same code via the injected clock.
        let brand = context();
        let fresh = FixedClock::new(instant("2026-08-20T00:00:00Z"));
        assert!(!brand.needs_refresh(&fresh));

        let stale = FixedClock::new(instant("2026-09-05T00:00:01Z"));
        assert!(
            brand.needs_refresh(&stale),
            "35 days is past the 30-day ceiling"
        );

        // Exactly at the boundary is still fresh (strict comparison).
        let boundary = FixedClock::new(instant("2026-08-31T00:00:00Z"));
        assert!(!brand.needs_refresh(&boundary));
        assert!(brand.is_stale(&boundary, TimeDelta::days(29)));
    }

    #[test]
    fn a_clock_that_has_gone_backwards_does_not_report_staleness() {
        // Clock skew is real; a context refreshed "in the future" must not loop on re-crawl.
        let brand = context();
        let behind = FixedClock::new(instant("2026-07-01T00:00:00Z"));
        assert!(!brand.needs_refresh(&behind));
    }

    #[test]
    fn the_wire_shape_is_camel_case() {
        // These field names reach the public API and the agent's prompt templates.
        let value = serde_json::to_value(context()).expect("encode");
        let object = value.as_object().expect("an object");
        for key in [
            "workspaceId",
            "identity",
            "audience",
            "tone",
            "valueProps",
            "contentAngles",
            "keywords",
            "competitors",
            "palette",
            "logoUrl",
            "sourceUrl",
            "refreshedAt",
        ] {
            assert!(object.contains_key(key), "missing `{key}` in {value}");
        }
        assert!(
            value["contentAngles"][0]["audiencePain"].as_str().is_some(),
            "{value}"
        );
        let round_tripped: BrandContext = serde_json::from_value(value).expect("decode");
        assert_eq!(round_tripped, context());
    }

    #[test]
    fn a_missing_logo_is_omitted_rather_than_null() {
        let mut brand = context();
        brand.logo_url = None;
        let value = serde_json::to_value(&brand).expect("encode");
        assert!(value.get("logoUrl").is_none(), "{value}");
        let back: BrandContext = serde_json::from_value(value).expect("decode");
        assert_eq!(back, brand);
    }
}
