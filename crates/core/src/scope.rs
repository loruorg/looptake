//! API key scopes (nineteen), and a set type whose order is stable.
//!
//! **An unknown scope is an error, never ignored**, so a typo fails at key creation.
//! **[`ScopeSet`] is a sorted `Vec`, not a `HashSet`**, so serialised output is identical across
//! processes, and `allows` is a binary search.

use std::fmt;
use std::str::FromStr;

/// Generates the scope enum, its wire strings and its canonical ordering from one list.
///
/// The wire strings contain a colon, so no `rename_all` produces them; one list keeps
/// serialising and parsing in agreement.
macro_rules! scopes {
    ($($(#[$doc:meta])* $variant:ident => $wire:literal),+ $(,)?) => {
        /// One capability an API key may hold.
        ///
        /// `Ord` follows declaration order, which a test keeps in wire-string alphabetical
        /// order, so a [`ScopeSet`] serialises in a stable order.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum Scope {
            $($(#[$doc])* $variant),+
        }

        impl Scope {
            /// Every scope, in canonical order.
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            /// The wire string.
            #[must_use]
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $wire),+
                }
            }
        }

        impl FromStr for Scope {
            type Err = ScopeParseError;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                match s {
                    $($wire => Ok(Self::$variant),)+
                    other => Err(ScopeParseError::new(other)),
                }
            }
        }
    };
}

scopes! {
    /// Read connected social accounts and the team's `ViceVox` connection.
    AccountsRead => "accounts:read",
    /// Connect the team to `ViceVox` with a `ViceVox` API key, replacing its connection.
    AccountsWrite => "accounts:write",
    /// Read performance data.
    AnalyticsRead => "analytics:read",
    /// List assets.
    AssetsRead => "assets:read",
    /// Register assets.
    AssetsWrite => "assets:write",
    /// Read automations and their posts.
    AutomationsRead => "automations:read",
    /// Create, edit, launch and cancel automations.
    AutomationsWrite => "automations:write",
    /// Drive the content studio. There is no `content:read`: studio status and download also
    /// need `content:write`, as only the caller that started the render uses them.
    ContentWrite => "content:write",
    /// Read generated suggestions.
    GenerationsRead => "generations:read",
    /// Create suggestions, accept them, and produce A/B variants.
    GenerationsWrite => "generations:write",
    /// Read influencers and their videos.
    InfluencersRead => "influencers:read",
    /// Create influencers and render their videos. Uses the plan's budget.
    InfluencersWrite => "influencers:write",
    /// Approve or reject a post that is waiting for a human, and re-open a rejection.
    ///
    /// Not implied by [`Scope::PostsWrite`]: a key with only `posts:write` is a contributor whose
    /// posts wait for somebody else's approval.
    PostsApprove => "posts:approve",
    /// Read posts and the calendar.
    PostsRead => "posts:read",
    /// Schedule, publish and cancel posts. Spends nothing, but publishes to a real audience.
    PostsWrite => "posts:write",
    /// Read the AI providers, their routes and the default models.
    ProvidersRead => "providers:read",
    /// Add, change, test and remove AI provider connections and routes. Holds provider keys.
    ProvidersWrite => "providers:write",
    /// Read the plan, the period's usage and the relaxed queue.
    UsageRead => "usage:read",
    /// Manage webhook subscriptions.
    WebhooksWrite => "webhooks:write",
    /// Read workspaces.
    WorkspacesRead => "workspaces:read",
    /// Create workspaces and re-derive brand context.
    WorkspacesWrite => "workspaces:write",
}

impl Scope {
    /// The resource half of the scope, before the colon.
    #[must_use]
    pub fn resource(self) -> &'static str {
        // Every wire string is `resource:action`; the fallback avoids an unwrap.
        self.as_str().split(':').next().unwrap_or(self.as_str())
    }

    /// Whether this scope permits changing something.
    ///
    /// Drives the dashboard's confirmation step and key-list colour. Defined as "not `:read`" so
    /// any new verb (such as `posts:approve`) fails closed and counts as a write.
    #[must_use]
    pub fn is_write(self) -> bool {
        !self.as_str().ends_with(":read")
    }

    /// Whether this scope can only ever be exercised by a signed-in person.
    ///
    /// Only `posts:approve`: an approval must name a person, so the approve route refuses a key.
    /// The key route, the key-creation screen and the scope table all read this. Sessions and
    /// reviewer links still carry the scope; this asks only whether an **API key** may hold it.
    #[must_use]
    pub const fn is_session_only(self) -> bool {
        matches!(self, Self::PostsApprove)
    }
}

impl fmt::Display for Scope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl serde::Serialize for Scope {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> serde::Deserialize<'de> for Scope {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

/// A string that is not one of the nineteen scopes.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("`{scope}` is not a known scope")]
pub struct ScopeParseError {
    /// The offending value, truncated, as it comes from request bodies.
    pub scope: String,
}

impl ScopeParseError {
    fn new(scope: &str) -> Self {
        Self {
            scope: scope.chars().take(64).collect(),
        }
    }
}

/// The scopes one API key holds.
///
/// Sorted and deduplicated on construction, so two sets built from the same scopes in different
/// orders are equal, compare equal, and serialise identically.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ScopeSet(Vec<Scope>);

impl ScopeSet {
    /// An empty set: a key that can authenticate and do nothing.
    #[must_use]
    pub const fn empty() -> Self {
        Self(Vec::new())
    }

    /// A set holding every scope.
    #[must_use]
    pub fn all() -> Self {
        Self(Scope::ALL.to_vec())
    }

    /// Build a set from anything iterable, sorting and deduplicating.
    #[must_use]
    pub fn new<I: IntoIterator<Item = Scope>>(scopes: I) -> Self {
        let mut inner: Vec<Scope> = scopes.into_iter().collect();
        inner.sort_unstable();
        inner.dedup();
        Self(inner)
    }

    /// Whether this key may do the thing that needs `needed`.
    ///
    /// Exact. `posts:write` does **not** imply `posts:read`: a write-only key (e.g. for CI) is a
    /// real configuration.
    #[must_use]
    pub fn allows(&self, needed: Scope) -> bool {
        self.0.binary_search(&needed).is_ok()
    }

    /// Add a scope. Returns whether it was not already present.
    pub fn insert(&mut self, scope: Scope) -> bool {
        match self.0.binary_search(&scope) {
            Ok(_) => false,
            Err(index) => {
                self.0.insert(index, scope);
                true
            }
        }
    }

    /// Remove a scope. Returns whether it was present.
    pub fn remove(&mut self, scope: Scope) -> bool {
        match self.0.binary_search(&scope) {
            Ok(index) => {
                self.0.remove(index);
                true
            }
            Err(_) => false,
        }
    }

    /// The scopes, in canonical order.
    #[must_use]
    pub fn as_slice(&self) -> &[Scope] {
        &self.0
    }

    /// Iterate in canonical order.
    pub fn iter(&self) -> std::slice::Iter<'_, Scope> {
        self.0.iter()
    }

    /// How many scopes are held.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether no scopes are held.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The space-separated wire form.
    #[must_use]
    pub fn to_wire(&self) -> String {
        self.0
            .iter()
            .map(|scope| scope.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

impl FromIterator<Scope> for ScopeSet {
    fn from_iter<I: IntoIterator<Item = Scope>>(iter: I) -> Self {
        Self::new(iter)
    }
}

impl<'a> IntoIterator for &'a ScopeSet {
    type Item = &'a Scope;
    type IntoIter = std::slice::Iter<'a, Scope>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl fmt::Display for ScopeSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_wire())
    }
}

impl serde::Serialize for ScopeSet {
    /// A JSON array of strings, in canonical order.
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.0.iter().map(|scope| scope.as_str()))
    }
}

impl<'de> serde::Deserialize<'de> for ScopeSet {
    /// Accepts a JSON array of strings and re-sorts it.
    ///
    /// Re-sorting makes a stored set compare equal to the same set built in memory.
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = Vec::<Scope>::deserialize(deserializer)?;
        Ok(Self::new(raw))
    }
}

/// A scope an OAuth client asks for: three words a person can read on a consent page, each a
/// fixed set of [`Scope`]s.
///
/// `posts:approve` and `webhooks:write` are in no word: an approval names a person in the app, and
/// a webhook is developer setup that takes an API key. A grant's words are mapped per request and
/// intersected with what the member's role grants at that moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OAuthScope {
    /// Every `:read` scope.
    Read,
    /// Make things, which uses the plan's budget.
    Create,
    /// Reach a real audience.
    Publish,
}

impl OAuthScope {
    /// Every word, in the order a consent page lists them.
    pub const ALL: [Self; 3] = [Self::Read, Self::Create, Self::Publish];

    /// The wire word.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Create => "create",
            Self::Publish => "publish",
        }
    }

    /// Parse a wire word. `None` for anything else.
    #[must_use]
    pub fn parse(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|scope| scope.as_str() == word)
    }

    /// What it allows, in plain words, for the consent page and the connected apps list.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Read => "Read your workspaces, posts, videos, usage and analytics",
            Self::Create => "Make videos and images, which uses your plan",
            Self::Publish => "Schedule and publish posts to your connected accounts",
        }
    }

    /// The API scopes this word stands for.
    #[must_use]
    pub fn scopes(self) -> &'static [Scope] {
        match self {
            Self::Read => &[
                Scope::AccountsRead,
                Scope::AnalyticsRead,
                Scope::AssetsRead,
                Scope::AutomationsRead,
                Scope::GenerationsRead,
                Scope::InfluencersRead,
                Scope::PostsRead,
                Scope::ProvidersRead,
                Scope::UsageRead,
                Scope::WorkspacesRead,
            ],
            Self::Create => &[
                Scope::AssetsWrite,
                Scope::ContentWrite,
                Scope::GenerationsWrite,
                Scope::InfluencersWrite,
                Scope::WorkspacesWrite,
            ],
            Self::Publish => &[
                Scope::AccountsWrite,
                Scope::AutomationsWrite,
                Scope::PostsWrite,
            ],
        }
    }

    /// The word that grants `scope`, if any.
    #[must_use]
    pub fn granting(scope: Scope) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|word| word.scopes().contains(&scope))
    }

    /// The API scopes a set of words stands for.
    #[must_use]
    pub fn expand(words: &[Self]) -> ScopeSet {
        words
            .iter()
            .flat_map(|word| word.scopes().iter().copied())
            .collect()
    }
}

impl fmt::Display for OAuthScope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn there_are_exactly_twenty_one_scopes() {
        // A new scope must be added on purpose. Existing keys keep the set they were minted with.
        assert_eq!(Scope::ALL.len(), 21);
    }

    #[test]
    fn the_wire_strings_are_the_ones_in_the_spec() {
        let wire: BTreeSet<&str> = Scope::ALL.iter().map(|s| s.as_str()).collect();
        let expected: BTreeSet<&str> = [
            "generations:read",
            "generations:write",
            "posts:approve",
            "posts:read",
            "posts:write",
            "automations:read",
            "automations:write",
            "influencers:read",
            "influencers:write",
            "assets:read",
            "assets:write",
            "content:write",
            "accounts:read",
            "accounts:write",
            "usage:read",
            "workspaces:read",
            "workspaces:write",
            "analytics:read",
            "webhooks:write",
            "providers:read",
            "providers:write",
        ]
        .into_iter()
        .collect();
        assert_eq!(wire, expected);
    }

    #[test]
    fn the_declaration_order_is_the_wire_order() {
        // `Ord` follows declaration order, and `ScopeSet` order is visible in `GET /me`.
        let declared: Vec<&str> = Scope::ALL.iter().map(|s| s.as_str()).collect();
        let mut sorted = declared.clone();
        sorted.sort_unstable();
        assert_eq!(
            declared, sorted,
            "declare scopes in wire-alphabetical order"
        );
    }

    #[test]
    fn every_scope_round_trips() {
        for scope in Scope::ALL {
            assert_eq!(scope.as_str().parse::<Scope>().expect("parse"), *scope);
            let json = serde_json::to_string(scope).expect("encode");
            assert_eq!(json, format!("\"{}\"", scope.as_str()));
            assert_eq!(
                serde_json::from_str::<Scope>(&json).expect("decode"),
                *scope
            );
        }
    }

    #[test]
    fn an_unknown_scope_is_an_error_and_not_a_silent_drop() {
        // A typo'd scope must fail at key creation.
        assert!("posts:wrote".parse::<Scope>().is_err());
        assert!("posts".parse::<Scope>().is_err());
        assert!("POSTS:READ".parse::<Scope>().is_err());
        assert!(String::new().parse::<Scope>().is_err());

        let err = "admin:*".parse::<Scope>().expect_err("must reject");
        assert_eq!(err.scope, "admin:*");

        // One bad entry fails the whole list.
        assert!(serde_json::from_str::<ScopeSet>(r#"["posts:read","nope"]"#).is_err());
    }

    #[test]
    fn a_hostile_scope_string_is_not_echoed_whole() {
        let huge = "x".repeat(5_000);
        let err = huge.parse::<Scope>().expect_err("must reject");
        assert_eq!(err.scope.chars().count(), 64);
    }

    #[test]
    fn a_scope_set_is_ordered_regardless_of_how_it_was_built() {
        // Two API nodes must serialise the same key identically.
        let forwards = ScopeSet::new([
            Scope::PostsWrite,
            Scope::AccountsRead,
            Scope::GenerationsRead,
        ]);
        let backwards = ScopeSet::new([
            Scope::GenerationsRead,
            Scope::AccountsRead,
            Scope::PostsWrite,
        ]);
        assert_eq!(forwards, backwards);
        assert_eq!(forwards.to_wire(), backwards.to_wire());
        assert_eq!(
            forwards.to_wire(),
            "accounts:read generations:read posts:write"
        );
        assert_eq!(
            serde_json::to_string(&forwards).expect("encode"),
            r#"["accounts:read","generations:read","posts:write"]"#
        );
    }

    #[test]
    fn duplicates_collapse() {
        let set = ScopeSet::new([Scope::PostsRead, Scope::PostsRead, Scope::PostsRead]);
        assert_eq!(set.len(), 1);
        assert_eq!(set.to_wire(), "posts:read");
    }

    #[test]
    fn a_set_read_back_from_storage_compares_equal_to_one_built_in_memory() {
        // Deserialising re-sorts, so stored and in-memory sets compare equal.
        let unsorted: ScopeSet =
            serde_json::from_str(r#"["posts:write","accounts:read","posts:write"]"#)
                .expect("decode");
        assert_eq!(
            unsorted,
            ScopeSet::new([Scope::AccountsRead, Scope::PostsWrite])
        );
    }

    #[test]
    fn write_does_not_imply_read() {
        // Implying read from write would widen every existing key.
        let set = ScopeSet::new([Scope::PostsWrite]);
        assert!(set.allows(Scope::PostsWrite));
        assert!(!set.allows(Scope::PostsRead));
        assert!(!set.allows(Scope::GenerationsWrite));
        // Scheduling a post is not approving it.
        assert!(!set.allows(Scope::PostsApprove));
    }

    #[test]
    fn an_empty_set_allows_nothing() {
        let set = ScopeSet::empty();
        assert!(set.is_empty());
        for scope in Scope::ALL {
            assert!(!set.allows(*scope), "{scope}");
        }
        assert_eq!(set.to_wire(), "");
    }

    #[test]
    fn a_full_set_allows_everything() {
        let set = ScopeSet::all();
        assert_eq!(set.len(), 21);
        for scope in Scope::ALL {
            assert!(set.allows(*scope), "{scope}");
        }
    }

    #[test]
    fn insert_and_remove_keep_the_order() {
        let mut set = ScopeSet::new([Scope::WorkspacesRead]);
        assert!(set.insert(Scope::AccountsRead));
        assert!(
            !set.insert(Scope::AccountsRead),
            "a second insert is a no-op"
        );
        assert_eq!(set.to_wire(), "accounts:read workspaces:read");
        assert!(set.remove(Scope::AccountsRead));
        assert!(!set.remove(Scope::AccountsRead));
        assert_eq!(set.to_wire(), "workspaces:read");
    }

    #[test]
    fn resource_and_is_write_are_derived_from_the_wire_string() {
        assert_eq!(Scope::PostsWrite.resource(), "posts");
        assert_eq!(Scope::AnalyticsRead.resource(), "analytics");
        assert_eq!(Scope::PostsApprove.resource(), "posts");
        assert!(Scope::ContentWrite.is_write());
        assert!(!Scope::ContentWrite.as_str().ends_with(":read"));
        for scope in Scope::ALL {
            // Any verb other than `:read` is a write.
            assert_eq!(
                scope.is_write(),
                !scope.as_str().ends_with(":read"),
                "{scope}"
            );
            assert!(!scope.resource().contains(':'), "{scope}");
        }
        assert!(
            Scope::PostsApprove.is_write(),
            "approving releases a post to an audience; it is not a read"
        );
    }

    #[test]
    fn exactly_one_scope_is_out_of_reach_of_an_api_key() {
        // Pinned as a set, so a new session-only scope forces the key route, the key-creation
        // screen and the scope table to change together.
        let session_only: BTreeSet<&str> = Scope::ALL
            .iter()
            .filter(|scope| scope.is_session_only())
            .map(|scope| scope.as_str())
            .collect();
        assert_eq!(
            session_only,
            ["posts:approve"].into_iter().collect::<BTreeSet<_>>()
        );
    }
    #[test]
    fn every_scope_is_in_one_oauth_word_or_is_kept_from_oauth_on_purpose() {
        let kept_out = [
            Scope::PostsApprove,
            Scope::ProvidersWrite,
            Scope::WebhooksWrite,
        ];
        for scope in Scope::ALL {
            let words: Vec<OAuthScope> = OAuthScope::ALL
                .into_iter()
                .filter(|word| word.scopes().contains(scope))
                .collect();
            if kept_out.contains(scope) {
                assert!(words.is_empty(), "{scope} must not be reachable by OAuth");
            } else {
                assert_eq!(words.len(), 1, "{scope} is in {words:?}");
            }
        }
    }

    #[test]
    fn read_is_exactly_the_reads() {
        let reads: Vec<Scope> = Scope::ALL
            .iter()
            .copied()
            .filter(|scope| !scope.is_write())
            .collect();
        assert_eq!(OAuthScope::Read.scopes(), reads.as_slice());
        for word in [OAuthScope::Create, OAuthScope::Publish] {
            assert!(word.scopes().iter().all(|scope| scope.is_write()), "{word}");
        }
    }

    #[test]
    fn oauth_words_round_trip_and_expand() {
        for word in OAuthScope::ALL {
            assert_eq!(OAuthScope::parse(word.as_str()), Some(word));
        }
        assert_eq!(OAuthScope::parse("admin"), None);
        assert_eq!(OAuthScope::parse("posts:approve"), None);
        let both = OAuthScope::expand(&[OAuthScope::Publish, OAuthScope::Publish]);
        assert_eq!(
            both.to_wire(),
            "accounts:write automations:write posts:write"
        );
        assert_eq!(
            OAuthScope::granting(Scope::PostsWrite),
            Some(OAuthScope::Publish)
        );
        assert_eq!(OAuthScope::granting(Scope::PostsApprove), None);
    }
}
