//! The session cookie this API sets, and the flags that make it safe.
//!
//! An opaque random token, hashed at rest, `HttpOnly; Secure; SameSite=Lax`. `Lax`, not `Strict`,
//! so the cookie survives the navigation back from an OAuth consent screen. `Secure` is dropped
//! only when the public origin is plain HTTP ([`crate::config::ENV_PUBLIC_URL`]).

use axum::http::HeaderMap;
use axum::http::header::{COOKIE, SET_COOKIE};
use axum::response::Response;

/// The session cookie's name.
///
/// `__Host-` where possible: the browser then enforces `Secure`, path `/` and no `Domain`. A
/// deployment that needs `Domain` cannot use the prefix, so [`session_cookie_name`] chooses.
pub const SESSION_COOKIE_HOST: &str = "__Host-looptake_session";
/// The name used when a `Domain` attribute is required.
pub const SESSION_COOKIE_PLAIN: &str = "looptake_session";

/// Which session cookie name this deployment uses.
#[must_use]
pub const fn session_cookie_name(domain: Option<&String>, secure: bool) -> &'static str {
    if domain.is_none() && secure {
        SESSION_COOKIE_HOST
    } else {
        SESSION_COOKIE_PLAIN
    }
}

/// Read one cookie out of a `Cookie` header value.
///
/// Compares the whole name (a prefix of ours must not match) and skips malformed pairs.
#[must_use]
pub fn read(header: &str, name: &str) -> Option<String> {
    header.split(';').find_map(|pair| {
        let (key, value) = pair.split_once('=')?;
        (key.trim() == name).then(|| value.trim().to_owned())
    })
}

/// Read one cookie out of a request's headers.
#[must_use]
pub fn read_from(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .find_map(|header| read(header, name))
}

/// How a cookie is written.
#[derive(Debug, Clone, Copy)]
pub struct CookieSpec<'a> {
    pub name: &'a str,
    pub value: &'a str,
    /// Seconds. Zero clears the cookie.
    pub max_age: i64,
    pub secure: bool,
    pub domain: Option<&'a str>,
    /// `Lax` on the session cookie. See the module docs for why not `Strict`.
    pub same_site: &'a str,
    pub path: &'a str,
}

impl CookieSpec<'_> {
    /// The `Set-Cookie` value.
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = format!(
            "{}={}; Path={}; Max-Age={}; HttpOnly; SameSite={}",
            self.name, self.value, self.path, self.max_age, self.same_site
        );
        if self.secure {
            out.push_str("; Secure");
        }
        // `__Host-` forbids `Domain`; the browser would silently reject the cookie.
        if let Some(domain) = self.domain
            && !self.name.starts_with("__Host-")
        {
            out.push_str("; Domain=");
            out.push_str(domain);
        }
        out
    }
}

/// Attach a `Set-Cookie` header to a response.
///
/// Appends, not inserts: one response can set the session cookie and clear the handover cookie.
pub fn attach(response: &mut Response, spec: &CookieSpec<'_>) {
    if let Ok(value) = axum::http::HeaderValue::from_str(&spec.render()) {
        response.headers_mut().append(SET_COOKIE, value);
    }
}

/// A spec that clears a cookie: empty value, zero age.
#[must_use]
pub fn clearing<'a>(name: &'a str, secure: bool, domain: Option<&'a str>) -> CookieSpec<'a> {
    CookieSpec {
        name,
        value: "",
        max_age: 0,
        secure,
        domain,
        same_site: "Lax",
        path: "/",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cookie_is_read_by_its_whole_name() {
        let header = "other=1; looptake_session=abc.def; trailing=2";
        assert_eq!(read(header, "looptake_session").as_deref(), Some("abc.def"));
        // A name that is a prefix of ours must not match, or a cookie set on a sibling host is read as
        // the session.
        assert_eq!(read(header, "looptake_sess"), None);
        assert_eq!(read(header, "session"), None);
        assert_eq!(read("malformed", "looptake_session"), None);
    }

    #[test]
    fn the_session_cookie_carries_every_required_flag() {
        let rendered = CookieSpec {
            name: SESSION_COOKIE_HOST,
            value: "token",
            max_age: 2_592_000,
            secure: true,
            domain: None,
            same_site: "Lax",
            path: "/",
        }
        .render();
        assert!(rendered.contains("HttpOnly"), "{rendered}");
        assert!(rendered.contains("Secure"), "{rendered}");
        assert!(rendered.contains("SameSite=Lax"), "{rendered}");
        assert!(rendered.contains("Path=/"), "{rendered}");
    }

    #[test]
    fn a_host_prefixed_cookie_never_carries_a_domain() {
        // The browser rejects the whole cookie if it does.
        let rendered = CookieSpec {
            name: SESSION_COOKIE_HOST,
            value: "token",
            max_age: 60,
            secure: true,
            domain: Some("looptake.com"),
            same_site: "Lax",
            path: "/",
        }
        .render();
        assert!(!rendered.contains("Domain"), "{rendered}");

        let plain = CookieSpec {
            name: SESSION_COOKIE_PLAIN,
            domain: Some("looptake.com"),
            ..CookieSpec {
                name: SESSION_COOKIE_PLAIN,
                value: "token",
                max_age: 60,
                secure: true,
                domain: None,
                same_site: "Lax",
                path: "/",
            }
        }
        .render();
        assert!(plain.contains("Domain=looptake.com"), "{plain}");
    }

    #[test]
    fn the_host_prefix_is_used_only_where_it_is_true() {
        assert_eq!(session_cookie_name(None, true), SESSION_COOKIE_HOST);
        // Insecure or domain-scoped deployments cannot make the promise the prefix encodes.
        assert_eq!(session_cookie_name(None, false), SESSION_COOKIE_PLAIN);
        assert_eq!(
            session_cookie_name(Some(&"looptake.com".to_owned()), true),
            SESSION_COOKIE_PLAIN
        );
    }

    #[test]
    fn clearing_a_cookie_zeroes_its_age() {
        let rendered = clearing(SESSION_COOKIE_PLAIN, true, None).render();
        assert!(rendered.contains("Max-Age=0"), "{rendered}");
        assert!(rendered.contains("looptake_session=;"), "{rendered}");
    }
}
