//! Who can make an account on this instance, without an invite.
//!
//! An admin's setting, kept as the [`FLAG`] feature flag. Unset, it follows the deployment: with
//! billing on (Looptake Cloud) anyone may sign up; with billing off (self-hosted) only the first
//! account, after which people join by invite link. An invite always works, and so does the very
//! first account, whatever the setting.

use serde_json::{Value, json};

use crate::error::ApiError;
use crate::state::AppState;

/// The flag that holds the setting.
pub const FLAG: &str = "signup";

/// What a refused sign-up says.
pub const CLOSED: &str = "Sign-up is closed on this server. Ask the admin for an invite.";

/// What a sign-up from another domain says.
pub const WRONG_DOMAIN: &str =
    "Sign-up on this server is open to some email domains only. Ask the admin for an invite.";

/// The most domains a list holds.
const MAX_DOMAINS: usize = 50;

/// Who may sign up without an invite.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignupPolicy {
    /// The first account only. The self-hosted default.
    FirstAccount,
    /// Anyone. The Looptake Cloud default.
    Anyone,
    /// Anyone with an address at one of these domains: lowercase, sorted, never empty.
    Domains(Vec<String>),
}

impl SignupPolicy {
    /// The setting when no admin chose one.
    #[must_use]
    pub const fn default_for(billing: bool) -> Self {
        if billing {
            Self::Anyone
        } else {
            Self::FirstAccount
        }
    }

    /// A setting from its parts, as a form or the flag sends them.
    ///
    /// # Errors
    ///
    /// A message for an unknown `who`, a domain list for another `who`, or a bad or empty list.
    pub fn parse(who: &str, domains: &[String]) -> Result<Self, &'static str> {
        match who {
            "first" | "anyone" if !domains.is_empty() => {
                Err("`domains` goes only with `who: domains`.")
            }
            "first" => Ok(Self::FirstAccount),
            "anyone" => Ok(Self::Anyone),
            "domains" => {
                let mut list: Vec<String> = domains
                    .iter()
                    .map(|domain| domain.trim().trim_start_matches('@').to_lowercase())
                    .filter(|domain| !domain.is_empty())
                    .collect();
                list.sort();
                list.dedup();
                if list.is_empty() {
                    return Err("List at least one email domain, for example `example.com`.");
                }
                if list.len() > MAX_DOMAINS {
                    return Err("List at most 50 email domains.");
                }
                if !list.iter().all(|domain| is_domain(domain)) {
                    return Err("An email domain is a host name, for example `example.com`.");
                }
                Ok(Self::Domains(list))
            }
            _ => Err("`who` is `first`, `anyone` or `domains`."),
        }
    }

    /// The setting a stored flag holds, or `None` for a value this build does not read.
    #[must_use]
    pub fn from_flag(value: &Value) -> Option<Self> {
        let who = value.get("who")?.as_str()?;
        let domains: Vec<String> = value
            .get("domains")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(ToOwned::to_owned)
            .collect();
        Self::parse(who, &domains).ok()
    }

    /// The flag's value, and the answer the app reads.
    #[must_use]
    pub fn to_json(&self) -> Value {
        match self {
            Self::FirstAccount => json!({ "who": "first", "domains": [] }),
            Self::Anyone => json!({ "who": "anyone", "domains": [] }),
            Self::Domains(list) => json!({ "who": "domains", "domains": list }),
        }
    }

    /// Why `email` may not sign up without an invite, or `None` when it may. `has_accounts` is
    /// whether the instance has an account yet: the first one is always allowed.
    #[must_use]
    pub fn refusal(&self, email: &str, has_accounts: bool) -> Option<&'static str> {
        if !has_accounts {
            return None;
        }
        match self {
            Self::Anyone => None,
            Self::FirstAccount => Some(CLOSED),
            Self::Domains(list) => {
                let domain = email.rsplit_once('@').map(|(_, domain)| domain);
                if domain.is_some_and(|domain| list.iter().any(|allowed| allowed == domain)) {
                    None
                } else {
                    Some(WRONG_DOMAIN)
                }
            }
        }
    }

    /// Whether someone with no invite can sign up now, as the sign-in page shows it.
    #[must_use]
    pub const fn open(&self, has_accounts: bool) -> bool {
        !has_accounts || !matches!(self, Self::FirstAccount)
    }
}

/// The instance's setting: the admin's choice, or the deployment's default.
pub async fn current(state: &AppState) -> Result<SignupPolicy, ApiError> {
    let flags = state.store.admin_flags().await?;
    Ok(flags
        .iter()
        .find(|flag| flag.key == FLAG)
        .and_then(|flag| SignupPolicy::from_flag(&flag.value))
        .unwrap_or_else(|| SignupPolicy::default_for(state.billing.stripe().is_some())))
}

/// A host name: labels of letters, digits and inner hyphens, at least two of them.
fn is_domain(domain: &str) -> bool {
    domain.len() <= 253
        && domain.split('.').count() >= 2
        && domain.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_follows_billing() {
        assert_eq!(SignupPolicy::default_for(true), SignupPolicy::Anyone);
        assert_eq!(SignupPolicy::default_for(false), SignupPolicy::FirstAccount);
    }

    #[test]
    fn the_first_account_is_always_allowed_and_later_ones_follow_the_setting() {
        let first = SignupPolicy::FirstAccount;
        assert_eq!(first.refusal("a@x.com", false), None);
        assert_eq!(first.refusal("a@x.com", true), Some(CLOSED));
        assert!(first.open(false));
        assert!(!first.open(true));

        assert_eq!(SignupPolicy::Anyone.refusal("a@x.com", true), None);

        let domains = SignupPolicy::parse("domains", &[" @Acme.com ".to_owned()]).expect("valid");
        assert_eq!(domains, SignupPolicy::Domains(vec!["acme.com".to_owned()]));
        assert_eq!(domains.refusal("ann@acme.com", true), None);
        assert_eq!(
            domains.refusal("ann@sub.acme.com", true),
            Some(WRONG_DOMAIN)
        );
        assert_eq!(
            domains.refusal("ann@acme.com.evil.io", true),
            Some(WRONG_DOMAIN)
        );
        assert!(domains.open(true));
    }

    #[test]
    fn a_setting_is_checked_at_the_boundary_and_survives_its_flag() {
        assert!(SignupPolicy::parse("everyone", &[]).is_err());
        assert!(SignupPolicy::parse("domains", &[]).is_err());
        assert!(SignupPolicy::parse("domains", &["not a domain".to_owned()]).is_err());
        assert!(SignupPolicy::parse("domains", &["localhost".to_owned()]).is_err());
        assert!(SignupPolicy::parse("anyone", &["acme.com".to_owned()]).is_err());
        for policy in [
            SignupPolicy::FirstAccount,
            SignupPolicy::Anyone,
            SignupPolicy::Domains(vec!["a.io".to_owned(), "b.io".to_owned()]),
        ] {
            assert_eq!(SignupPolicy::from_flag(&policy.to_json()), Some(policy));
        }
        assert_eq!(SignupPolicy::from_flag(&json!(true)), None);
    }
}
