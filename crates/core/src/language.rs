//! The languages a script, a voice and a caption may be produced in.
//!
//! The language count published on the marketing pages is this array's length. Entries are BCP 47
//! tags, as providers and caption files take them; the English name serves the picker and error
//! suggestions. Four languages carry two regions or scripts (`pt`, `zh`, `es`, `fr`) because the
//! difference is audible or, for Chinese, visible in every caption.

/// One language a script can be written and spoken in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Language {
    /// The BCP 47 tag, exactly as it goes to the provider.
    pub tag: &'static str,
    /// The English name, for a picker and for an error message.
    pub name: &'static str,
}

impl Language {
    /// Every language this product claims.
    ///
    /// Ordered by tag, so the picker, the `OpenAPI` enum and this array share one order.
    pub const ALL: [Self; 44] = [
        Self::new("ar", "Arabic"),
        Self::new("bg", "Bulgarian"),
        Self::new("bn", "Bengali"),
        Self::new("cs", "Czech"),
        Self::new("da", "Danish"),
        Self::new("de", "German"),
        Self::new("el", "Greek"),
        Self::new("en", "English"),
        Self::new("en-GB", "English (United Kingdom)"),
        Self::new("es-419", "Spanish (Latin America)"),
        Self::new("es-ES", "Spanish (Spain)"),
        Self::new("et", "Estonian"),
        Self::new("fi", "Finnish"),
        Self::new("fil", "Filipino"),
        Self::new("fr-CA", "French (Canada)"),
        Self::new("fr-FR", "French (France)"),
        Self::new("he", "Hebrew"),
        Self::new("hi", "Hindi"),
        Self::new("hr", "Croatian"),
        Self::new("hu", "Hungarian"),
        Self::new("id", "Indonesian"),
        Self::new("it", "Italian"),
        Self::new("ja", "Japanese"),
        Self::new("ko", "Korean"),
        Self::new("lt", "Lithuanian"),
        Self::new("lv", "Latvian"),
        Self::new("ms", "Malay"),
        Self::new("nl", "Dutch"),
        Self::new("no", "Norwegian"),
        Self::new("pl", "Polish"),
        Self::new("pt-BR", "Portuguese (Brazil)"),
        Self::new("pt-PT", "Portuguese (Portugal)"),
        Self::new("ro", "Romanian"),
        Self::new("ru", "Russian"),
        Self::new("sk", "Slovak"),
        Self::new("sl", "Slovenian"),
        Self::new("sv", "Swedish"),
        Self::new("ta", "Tamil"),
        Self::new("th", "Thai"),
        Self::new("tr", "Turkish"),
        Self::new("uk", "Ukrainian"),
        Self::new("ur", "Urdu"),
        Self::new("vi", "Vietnamese"),
        Self::new("zh-Hans", "Chinese (Simplified)"),
    ];

    /// The tag a request that names none is given.
    pub const DEFAULT: &'static str = "en";

    const fn new(tag: &'static str, name: &'static str) -> Self {
        Self { tag, name }
    }

    /// Parse a tag.
    ///
    /// Case-insensitive, and underscores are accepted: `PT-br` and `pt_BR` (POSIX locale) mean
    /// `pt-BR`.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        let wanted = value.trim().replace('_', "-");
        Self::ALL
            .into_iter()
            .find(|language| language.tag.eq_ignore_ascii_case(&wanted))
    }

    /// The tag closest to `value`, for an error message that can suggest one.
    ///
    /// Matches on the primary subtag (`pt`, `zh`, `es`), the mistake that actually happens. Nonsense
    /// gets no suggestion.
    #[must_use]
    pub fn nearest(value: &str) -> Option<Self> {
        let wanted = value.trim().replace('_', "-");
        let primary = wanted.split('-').next().unwrap_or(&wanted);
        if primary.is_empty() {
            return None;
        }
        Self::ALL.into_iter().find(|language| {
            language
                .tag
                .split('-')
                .next()
                .is_some_and(|subtag| subtag.eq_ignore_ascii_case(primary))
        })
    }

    /// How many languages this product claims. What the marketing pages print.
    #[must_use]
    pub const fn count() -> usize {
        Self::ALL.len()
    }
}

impl std::fmt::Display for Language {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.tag)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn the_claim_is_at_least_the_number_the_site_prints() {
        // The published language count is `Language::count()`; it must never fall below what was sold.
        assert!(
            Language::count() >= 40,
            "the site claims 40 languages and this list has {}",
            Language::count()
        );
    }

    #[test]
    fn every_tag_is_distinct_and_well_formed() {
        // A duplicate is two picker rows; a malformed tag fails a provider call after usage is reserved.
        let mut seen = BTreeSet::new();
        for language in Language::ALL {
            assert!(seen.insert(language.tag), "duplicate tag {}", language.tag);
            assert!(!language.name.is_empty(), "{} has no name", language.tag);
            let mut parts = language.tag.split('-');
            let primary = parts.next().unwrap_or_default();
            assert!(
                (2..=3).contains(&primary.len()) && primary.chars().all(|c| c.is_ascii_lowercase()),
                "`{}` does not start with a language subtag",
                language.tag
            );
            for part in parts {
                assert!(
                    !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric()),
                    "`{}` has an unusable subtag",
                    language.tag
                );
            }
        }
    }

    #[test]
    fn the_list_is_sorted_by_tag() {
        // The picker, the OpenAPI enum and this array share one order.
        let mut sorted: Vec<&str> = Language::ALL.iter().map(|l| l.tag).collect();
        let original = sorted.clone();
        sorted.sort_unstable();
        assert_eq!(original, sorted);
    }

    #[test]
    fn the_default_is_in_the_list() {
        // Most requests name no language, so the default must parse.
        assert!(Language::parse(Language::DEFAULT).is_some());
    }

    #[test]
    fn a_tag_is_matched_however_it_is_cased_or_separated() {
        // BCP 47 casing is a convention, and `pt_BR` is the POSIX locale form.
        for spelling in ["pt-BR", "pt-br", "PT-BR", "pt_BR", "  pt-br  "] {
            assert_eq!(
                Language::parse(spelling).map(|l| l.tag),
                Some("pt-BR"),
                "{spelling}"
            );
        }
    }

    #[test]
    fn an_unknown_tag_is_refused_and_a_near_one_is_suggested() {
        // Both are refused; only the regional mistake is worth a suggestion.
        assert_eq!(Language::parse("klingon"), None);
        assert_eq!(Language::nearest("klingon"), None);
        assert_eq!(Language::parse("pt"), None);
        assert_eq!(Language::nearest("pt").map(|l| l.tag), Some("pt-BR"));
        assert_eq!(Language::nearest("zh").map(|l| l.tag), Some("zh-Hans"));
        assert_eq!(Language::nearest("").map(|l| l.tag), None);
    }

    #[test]
    fn the_regional_pairs_are_both_present() {
        // The regional difference is audible, and for Chinese visible in every caption.
        for tag in ["pt-BR", "pt-PT", "es-ES", "es-419", "fr-FR", "fr-CA"] {
            assert!(Language::parse(tag).is_some(), "{tag} is missing");
        }
    }
}
