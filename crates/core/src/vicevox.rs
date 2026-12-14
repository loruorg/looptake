//! A team's `ViceVox` connection: how it was made, what it stores, and when an OAuth access token
//! is due for a refresh.
//!
//! Every secret here is sealed. `crates/providers` seals and opens it, `crates/db` stores it, and
//! neither can read the other's half.

use std::fmt;

use chrono::{DateTime, Duration, Utc};

/// The `ViceVox` permissions Looptake asks for, and the only ones it uses.
///
/// `content_read` lists accounts, reads actions and reads the counts of the posts `ViceVox`
/// published, `content_write` uploads video and `content_publish` posts.
pub const VICEVOX_SCOPES: [&str; 3] = ["content_read", "content_write", "content_publish"];

/// The permissions without which nothing posts: all of them.
pub const VICEVOX_POSTING_SCOPES: [&str; 3] = VICEVOX_SCOPES;

/// An access token is refreshed when it has less than this left, so a call never starts with a
/// token that expires on the way.
pub const REFRESH_MARGIN_SECONDS: i64 = 300;

/// A sealed secret as it is stored: `ob1.<base64url>`.
///
/// One opaque string, so the column is `text`. `Debug` prints the version and length, never the
/// body.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct SealedToken(String);

impl SealedToken {
    /// Wrap a stored string.
    #[must_use]
    pub fn from_stored(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// The stored form.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The stored form, consumed.
    #[must_use]
    pub fn into_string(self) -> String {
        self.0
    }
}

impl fmt::Debug for SealedToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let version = self.0.split('.').next().unwrap_or("?");
        write!(f, "SealedToken({version}, {} bytes)", self.0.len())
    }
}

impl fmt::Display for SealedToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// How a team connected `ViceVox`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionMethod {
    /// The person approved Looptake in `ViceVox`.
    OAuth,
    /// The person pasted a `ViceVox` API key.
    ApiKey,
}

impl ConnectionMethod {
    /// Every method.
    pub const ALL: [Self; 2] = [Self::OAuth, Self::ApiKey];

    /// The stored word.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OAuth => "oauth",
            Self::ApiKey => "api_key",
        }
    }

    /// Parse a stored word.
    #[must_use]
    pub fn parse(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|method| method.as_str() == word)
    }
}

/// The OAuth client this instance registered with `ViceVox`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OAuthClient {
    /// The `client_id` `ViceVox` issued.
    pub client_id: String,
    /// The client secret, sealed. `None` for a client registered without one.
    pub secret: Option<SealedToken>,
    /// The redirect URI it was registered with.
    pub redirect_uri: String,
}

/// An OAuth grant: an access token that lasts an hour and a refresh token that rotates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OAuthGrant {
    /// The access token, sealed.
    pub access: SealedToken,
    /// The refresh token, sealed. Each refresh replaces it, and the old one then revokes the grant.
    pub refresh: SealedToken,
    /// When the access token stops working.
    pub expires_at: DateTime<Utc>,
    /// The client the grant was issued to. Only it can refresh or revoke the grant.
    pub client: OAuthClient,
}

/// What a working connection holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Credential {
    /// A pasted API key. It works until it expires or somebody revokes it in `ViceVox`.
    ApiKey(SealedToken),
    /// An OAuth grant.
    OAuth(OAuthGrant),
}

impl Credential {
    /// How the connection was made.
    #[must_use]
    pub const fn method(&self) -> ConnectionMethod {
        match self {
            Self::ApiKey(_) => ConnectionMethod::ApiKey,
            Self::OAuth(_) => ConnectionMethod::OAuth,
        }
    }

    /// The sealed token every `ViceVox` call sends.
    #[must_use]
    pub const fn access(&self) -> &SealedToken {
        match self {
            Self::ApiKey(key) => key,
            Self::OAuth(grant) => &grant.access,
        }
    }

    /// Whether the access token must be refreshed before it is used at `now`.
    #[must_use]
    pub fn needs_refresh(&self, now: DateTime<Utc>) -> bool {
        match self {
            Self::ApiKey(_) => false,
            Self::OAuth(grant) => {
                grant.expires_at - Duration::seconds(REFRESH_MARGIN_SECONDS) <= now
            }
        }
    }

    /// Whether the access token still works at `now`, refreshed or not.
    #[must_use]
    pub fn is_live(&self, now: DateTime<Utc>) -> bool {
        match self {
            Self::ApiKey(_) => true,
            Self::OAuth(grant) => grant.expires_at > now,
        }
    }
}

/// Where a connection stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectionState {
    /// It works, with this credential.
    Connected(Credential),
    /// `ViceVox` ended the access: a revoked grant, or a key it refused. The secrets are gone and
    /// only a new connection helps.
    NeedsReconnect {
        /// How the connection had been made.
        method: ConnectionMethod,
        /// Why, in words a person can act on.
        reason: String,
    },
}

/// A team's `ViceVox` connection. One per team, shared by its workspaces.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connection {
    /// Where it stands, and its credential while it works.
    pub state: ConnectionState,
    /// The permissions `ViceVox` granted. For an API key, the ones Looptake checked it holds.
    pub scopes: Vec<String>,
    /// The `ViceVox` organization's name, when `ViceVox` said it.
    pub organization: Option<String>,
    /// When it was made.
    pub connected_at: DateTime<Utc>,
}

impl Connection {
    /// How it was made.
    #[must_use]
    pub const fn method(&self) -> ConnectionMethod {
        match &self.state {
            ConnectionState::Connected(credential) => credential.method(),
            ConnectionState::NeedsReconnect { method, .. } => *method,
        }
    }

    /// The credential, while the connection works.
    #[must_use]
    pub const fn credential(&self) -> Option<&Credential> {
        match &self.state {
            ConnectionState::Connected(credential) => Some(credential),
            ConnectionState::NeedsReconnect { .. } => None,
        }
    }
}

/// The required permissions a grant did not get, in [`VICEVOX_SCOPES`] order.
#[must_use]
pub fn missing_scopes(granted: &[String]) -> Vec<&'static str> {
    VICEVOX_SCOPES
        .into_iter()
        .filter(|scope| !granted.iter().any(|held| held == scope))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grant(expires_at: DateTime<Utc>) -> Credential {
        Credential::OAuth(OAuthGrant {
            access: SealedToken::from_stored("ob1.access"),
            refresh: SealedToken::from_stored("ob1.refresh"),
            expires_at,
            client: OAuthClient {
                client_id: "btc1_client".to_owned(),
                secret: None,
                redirect_uri: "https://looptake.com/api/session/vicevox/oauth/callback".to_owned(),
            },
        })
    }

    #[test]
    fn an_access_token_is_refreshed_inside_the_margin_and_not_before() {
        let now = DateTime::from_timestamp(1_800_000_000, 0).expect("valid");
        let margin = Duration::seconds(REFRESH_MARGIN_SECONDS);
        assert!(!grant(now + margin + Duration::seconds(1)).needs_refresh(now));
        assert!(grant(now + margin).needs_refresh(now));
        assert!(grant(now - Duration::seconds(1)).needs_refresh(now));
        assert!(grant(now + Duration::seconds(1)).is_live(now));
        assert!(!grant(now).is_live(now));
    }

    #[test]
    fn an_api_key_never_refreshes() {
        let key = Credential::ApiKey(SealedToken::from_stored("ob1.key"));
        let now = DateTime::from_timestamp(1_800_000_000, 0).expect("valid");
        assert!(!key.needs_refresh(now));
        assert!(key.is_live(now));
        assert_eq!(key.method(), ConnectionMethod::ApiKey);
    }

    #[test]
    fn methods_round_trip_through_their_stored_words() {
        for method in ConnectionMethod::ALL {
            assert_eq!(ConnectionMethod::parse(method.as_str()), Some(method));
        }
        assert_eq!(ConnectionMethod::parse("token"), None);
    }

    #[test]
    fn missing_scopes_name_what_the_grant_lacks() {
        let granted = vec!["content_read".to_owned(), "content_publish".to_owned()];
        assert_eq!(missing_scopes(&granted), ["content_write"]);
        let all: Vec<String> = VICEVOX_SCOPES.iter().map(|&s| s.to_owned()).collect();
        assert!(missing_scopes(&all).is_empty());
    }

    #[test]
    fn a_sealed_token_debug_hides_the_body() {
        let sealed = SealedToken::from_stored("ob1.c2VjcmV0");
        assert_eq!(format!("{sealed:?}"), "SealedToken(ob1, 12 bytes)");
    }
}
