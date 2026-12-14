//! `/api/session` — the first-party surface the site's own pages call.
//!
//! Unlike the public `/api/v1`, nothing here appears in `api-spec.ts`, the `OpenAPI` document or
//! `llms.txt`, so it can change freely. Only the session cookie authenticates
//! ([`crate::extract::SessionAuth`] refuses a key). The free tools are unauthenticated and limited
//! per IP. Credential routes share a limiter group where throttled looks the same as wrong.

use axum::Router;
use axum::routing::{delete, get, patch, post};

use crate::ratelimit::Group;
use crate::state::AppState;

pub mod account;
pub mod accounts;
pub mod audit;
pub mod auth;
pub mod billing;
pub mod collab;
pub mod invites;
pub mod jobs;
pub mod keys;
pub mod oauth;
pub mod password;
pub mod report;
pub mod review;
pub mod security;
pub mod share;
pub mod team;
pub mod teams;
pub mod tools;
pub mod totp;
mod vicevox;

/// Assemble `/api/session`.
pub fn router(state: &AppState) -> Router<AppState> {
    // Credential paths, in their own per-IP bucket, so being locked out looks the same as being
    // wrong (see [`Group::Auth`]).
    let credentials = Router::new()
        .route("/sign-in", post(auth::sign_in))
        .route("/sign-up", get(auth::sign_up_status).post(auth::sign_up))
        .route("/recover", post(auth::recover))
        .route("/password-reset", post(password::request))
        .route("/password-reset/confirm", post(password::confirm))
        .route("/verify-email", post(password::verify))
        .route("/totp/challenge", post(totp::challenge))
        // Signed in, but here because it takes a password and so is a place to guess one. Keyed per
        // address, so a stolen cookie gets no fresh bucket per session.
        .route("/password", post(security::change_password))
        // Only the DELETE: it takes a password. `GET` and `PATCH /account` check no credential and
        // stay in the ordinary bucket.
        .route("/account", delete(account::close))
        // Turning 2FA off or on takes a password, so both are places to guess one. `POST
        // /totp/verify` stays in `signed_in`: it takes no password and can only confirm a secret
        // minted here.
        .route("/totp/enrol", post(totp::enrol))
        .route("/totp/disable", post(totp::disable))
        // Minting an API key takes a password. Only the POST: the list and the revoke stay in the
        // ordinary bucket, so an office behind one address can still read and revoke its keys.
        .route("/api-keys", post(keys::create));

    // The free tools. No credential at all, so the bucket is the address.
    let free = Router::new()
        .route("/tools/audio-extract", post(tools::audio_extract))
        .route("/tools/ugc-preview", post(tools::ugc_preview))
        .route("/tools/ugc-preview/{id}", get(tools::ugc_status))
        .route("/tools/stat-video", post(tools::stat_video));

    let signed_in = Router::new()
        .route("/sign-out", post(auth::sign_out))
        .route("/totp", get(totp::status))
        .route("/totp/verify", post(totp::verify))
        // Ordinary bucket: neither route takes a credential to check.
        .route("/sessions", get(security::list_sessions))
        .route("/sessions/others", delete(security::revoke_other_sessions))
        // The person's own profile. The DELETE is in the credential group above.
        .route("/account", get(account::show).patch(account::update))
        // The read, the relabel and the revoke. The mint is in the credential group above.
        .route("/api-keys", get(keys::list))
        .route("/api-keys/{id}", patch(keys::rename).delete(keys::revoke))
        .route("/team", get(team::show).patch(team::rename))
        // Team list and switching. Ordinary traffic: switching between teams a person belongs to is
        // not a credential event (see `teams`).
        .route("/teams", get(teams::list))
        .route("/teams/{id}/switch", post(teams::switch))
        // The audit log. Owner-only in the handlers; not in `/api/v1` because rows name colleagues
        // and their addresses (see `audit`).
        .route("/audit", get(audit::show))
        .route("/audit/{targetType}/{id}", get(audit::for_target))
        // The team's job queue. Not in `/api/v1`, so the free-text `kind` is not a versioned
        // promise (see `jobs`). Not owner-only: a job row names no person.
        .route("/jobs", get(jobs::list))
        .route("/jobs/{id}", get(jobs::show))
        .route("/team/invites", get(invites::list).post(invites::create))
        .route("/team/invites/{id}", delete(invites::revoke))
        .route("/team/invites/{id}/resend", post(invites::resend))
        .route("/invites/{token}/accept", post(invites::accept))
        .route(
            "/team/members/{id}",
            patch(team::set_role).delete(team::remove),
        )
        .route("/team/members/{id}/access", patch(collab::set_access))
        .route(
            "/team/branding",
            get(collab::branding).patch(collab::set_branding),
        )
        .route(
            "/notifications",
            get(collab::preferences).patch(collab::set_preferences),
        )
        .route("/comments", get(collab::list).post(collab::create))
        .route("/comments/{id}", delete(collab::delete))
        .route("/verify-email/resend", post(password::resend))
        .route("/vicevox", get(vicevox::show).delete(vicevox::disconnect))
        .route("/vicevox/oauth", post(vicevox::start))
        .route("/vicevox/oauth/callback", get(vicevox::callback))
        .route("/vicevox/api-key", post(vicevox::api_key))
        .route("/vicevox/accounts", get(vicevox::accounts))
        .route("/accounts/vicevox", post(vicevox::connect))
        .route("/accounts/{id}", delete(accounts::disconnect))
        .route("/billing", get(billing::show))
        .route("/billing/checkout", post(billing::checkout))
        .route("/billing/portal", post(billing::portal))
        .route("/billing/invoices", get(billing::invoices))
        .route("/billing/estimate", post(billing::estimate))
        .route("/billing/caps", get(billing::caps).patch(billing::save_cap))
        // Approval controls a key must never reach: a review link would let a `posts:write` key
        // approve its own posts, and the workspace switch would let it skip review (see `review`).
        .route("/workspaces/approval", patch(review::set_required))
        .route("/review/links", get(review::links).post(review::mint))
        .route("/review/links/{id}", delete(review::revoke))
        // OAuth for the hosted MCP endpoint: the consent page and the connected apps list.
        .route("/oauth/requests/{id}", get(oauth::request))
        .route("/oauth/decision", post(oauth::decide))
        .route("/oauth/apps", get(oauth::apps))
        .route("/oauth/apps/{id}", delete(oauth::revoke));

    // Endpoints read with a signed token in the path and nothing else. They use the credential
    // limiter's per-address bucket, because a MAC guesser has no key or session to throttle. The
    // analytics report link is minted in `/api/v1` (see `routes::v1::analytics`).
    let external = Router::new()
        .route("/review/{token}", get(review::show).post(review::decide))
        .route("/review/{token}/comments", post(review::comment))
        .route("/invites/{token}", get(invites::preview))
        .route("/report/{token}", get(report::show));

    // What a share page and its embed show. Its own per-address bucket, wider than the one above:
    // link previews read it for many people from a few addresses.
    let shared = Router::new().route("/share/{token}", get(share::show));

    Router::new()
        .merge(crate::routes::limited(credentials, state, Group::Auth))
        .merge(crate::routes::limited(external, state, Group::Auth))
        .merge(crate::routes::limited(shared, state, Group::Share))
        .merge(crate::routes::limited(free, state, Group::Tools))
        .merge(crate::routes::limited(signed_in, state, Group::Default))
}

#[cfg(test)]
mod tests {
    use crate::testing::Harness;

    /// Every method-and-path pair `/api/session` serves.
    ///
    /// [`the_list_is_every_pair_the_router_mounts`] derives the same set from the router, so a
    /// route without a row fails and a row without a route fails. Paths are the router's own
    /// templates; [`probe_path`] turns one into an address.
    const PATHS: &[(&str, &str)] = &[
        // The credential group: each is a place to guess a password or a code.
        ("POST", "/api/session/sign-in"),
        ("POST", "/api/session/sign-up"),
        ("GET", "/api/session/sign-up"),
        ("POST", "/api/session/recover"),
        ("POST", "/api/session/password-reset"),
        ("POST", "/api/session/password-reset/confirm"),
        ("POST", "/api/session/verify-email"),
        ("POST", "/api/session/totp/challenge"),
        ("POST", "/api/session/password"),
        // Served from two rate-limit groups (like `/api-keys`), so listed under each method: a
        // merge that dropped either half would leave a 404 only one row can see.
        ("DELETE", "/api/session/account"),
        ("POST", "/api/session/totp/enrol"),
        ("POST", "/api/session/totp/disable"),
        ("POST", "/api/session/api-keys"),
        // The free tools. No credential at all.
        ("POST", "/api/session/tools/audio-extract"),
        ("POST", "/api/session/tools/ugc-preview"),
        ("GET", "/api/session/tools/ugc-preview/{id}"),
        ("POST", "/api/session/tools/stat-video"),
        // Signed in, ordinary bucket.
        ("POST", "/api/session/sign-out"),
        ("GET", "/api/session/totp"),
        ("POST", "/api/session/totp/verify"),
        ("GET", "/api/session/sessions"),
        ("DELETE", "/api/session/sessions/others"),
        ("GET", "/api/session/account"),
        ("PATCH", "/api/session/account"),
        ("GET", "/api/session/api-keys"),
        ("PATCH", "/api/session/api-keys/{id}"),
        ("DELETE", "/api/session/api-keys/{id}"),
        ("GET", "/api/session/team"),
        ("PATCH", "/api/session/team"),
        ("GET", "/api/session/teams"),
        ("POST", "/api/session/teams/{id}/switch"),
        ("GET", "/api/session/audit"),
        ("GET", "/api/session/audit/{targetType}/{id}"),
        ("GET", "/api/session/jobs"),
        ("GET", "/api/session/jobs/{id}"),
        ("GET", "/api/session/team/invites"),
        ("POST", "/api/session/team/invites"),
        ("DELETE", "/api/session/team/invites/{id}"),
        ("POST", "/api/session/team/invites/{id}/resend"),
        ("POST", "/api/session/invites/{token}/accept"),
        ("PATCH", "/api/session/team/members/{id}"),
        ("DELETE", "/api/session/team/members/{id}"),
        ("PATCH", "/api/session/team/members/{id}/access"),
        ("GET", "/api/session/team/branding"),
        ("PATCH", "/api/session/team/branding"),
        ("GET", "/api/session/notifications"),
        ("PATCH", "/api/session/notifications"),
        ("GET", "/api/session/comments"),
        ("POST", "/api/session/comments"),
        ("DELETE", "/api/session/comments/{id}"),
        ("POST", "/api/session/verify-email/resend"),
        ("GET", "/api/session/vicevox"),
        ("DELETE", "/api/session/vicevox"),
        ("POST", "/api/session/vicevox/oauth"),
        ("GET", "/api/session/vicevox/oauth/callback"),
        ("POST", "/api/session/vicevox/api-key"),
        ("GET", "/api/session/vicevox/accounts"),
        ("POST", "/api/session/accounts/vicevox"),
        ("DELETE", "/api/session/accounts/{id}"),
        ("GET", "/api/session/billing"),
        ("POST", "/api/session/billing/checkout"),
        ("POST", "/api/session/billing/portal"),
        ("GET", "/api/session/billing/invoices"),
        ("POST", "/api/session/billing/estimate"),
        ("GET", "/api/session/billing/caps"),
        ("PATCH", "/api/session/billing/caps"),
        ("PATCH", "/api/session/workspaces/approval"),
        ("GET", "/api/session/review/links"),
        ("POST", "/api/session/review/links"),
        ("DELETE", "/api/session/review/links/{id}"),
        ("GET", "/api/session/oauth/requests/{id}"),
        ("POST", "/api/session/oauth/decision"),
        ("GET", "/api/session/oauth/apps"),
        ("DELETE", "/api/session/oauth/apps/{id}"),
        // Read with a signed token in the path and no other credential.
        ("GET", "/api/session/review/{token}"),
        ("POST", "/api/session/review/{token}"),
        ("POST", "/api/session/review/{token}/comments"),
        ("GET", "/api/session/invites/{token}"),
        ("GET", "/api/session/report/{token}"),
        // A share link's page, in its own bucket.
        ("GET", "/api/session/share/{token}"),
    ];

    /// How many method-and-path pairs this surface serves.
    ///
    /// Asserted before anything reads [`PATHS`], so a scan that stopped matching fails loudly. When
    /// it moves, ask whether the new route has a screen behind it.
    const MOUNTED_PAIRS: usize = 80;

    /// The methods every registered path is asked about.
    ///
    /// No `HEAD` (axum serves it from every `get`), no `OPTIONS` (the CORS layer answers it) and no
    /// `TRACE` (nothing registers it).
    const PROBE_METHODS: &[&str] = &["GET", "POST", "PATCH", "DELETE"];

    /// The method that asks whether a path exists at all.
    ///
    /// `PUT` is mounted nowhere here. Axum answers 405 when the path matches and 404 when it does
    /// not, so a 405 proves the path is mounted whatever the handler does. Some handlers answer 404
    /// themselves (`GET /report/{token}` for a bad token), so a plain status check cannot tell.
    const EXISTENCE_PROBE: &str = "PUT";

    /// The fewest `/api/session` call sites the web tree may hold before the scan is disbelieved.
    ///
    /// A vacuity guard, not a census: well under the real count, well over a broken scan's result.
    const MIN_ISLAND_CALLS: usize = 30;

    /// The fewest of those that must come back as `DELETE`s.
    ///
    /// The screens' destructive controls: `DELETE` on `/accounts/{id}`, `/api-keys/{id}`,
    /// `/team/members/{id}` and `/review/links/{id}`. Catches a scan that lost method attribution.
    const MIN_ISLAND_DELETES: usize = 4;

    /// The registration this scan looks for, assembled rather than written out.
    ///
    /// Written literally, it would appear in this module and the scan would match itself.
    fn registration_needle() -> String {
        format!(".{}(", "route")
    }

    /// A source file with its comments removed, and where its string literals are.
    ///
    /// The paths are string contents, so the scan needs the ranges to tell code from a quoted
    /// mention.
    #[derive(Debug)]
    struct Stripped {
        text: String,
        /// The contents of each string literal in `text`, in order, without its quotes.
        literals: Vec<std::ops::Range<usize>>,
    }

    /// Strip a source file's comments and record where its string literals ended up.
    ///
    /// Handles line comments, nested block comments, string literals with escapes, and character
    /// literals versus lifetimes. A character literal holding a quote must not open a string.
    /// [`the_scanner_survives_the_lexer_traps_this_repository_has_produced`] tests each case
    /// directly.
    fn without_comments(source: &str) -> Stripped {
        let bytes = source.as_bytes();
        let mut text: Vec<u8> = Vec::with_capacity(bytes.len());
        let mut literals = Vec::new();
        let mut i = 0;
        while i < bytes.len() {
            match bytes[i] {
                b'"' => {
                    text.push(b'"');
                    i += 1;
                    let opened = text.len();
                    while i < bytes.len() {
                        if bytes[i] == b'\\' {
                            text.push(bytes[i]);
                            if let Some(next) = bytes.get(i + 1) {
                                text.push(*next);
                            }
                            i += 2;
                            continue;
                        }
                        text.push(bytes[i]);
                        i += 1;
                        if bytes[i - 1] == b'"' {
                            break;
                        }
                    }
                    literals.push(opened..text.len().saturating_sub(1));
                }
                // Copied whole, so a character literal holding a quote never opens a string. A
                // lifetime returns `None` and falls through to the byte-at-a-time arm.
                b'\'' if char_literal_end(source, i).is_some() => {
                    let end = char_literal_end(source, i).unwrap_or(i + 1);
                    text.extend_from_slice(&bytes[i..end]);
                    i = end;
                }
                b'/' if bytes.get(i + 1) == Some(&b'/') => {
                    while i < bytes.len() && bytes[i] != b'\n' {
                        i += 1;
                    }
                }
                b'/' if bytes.get(i + 1) == Some(&b'*') => {
                    // Rust block comments nest, so this counts rather than searching for the
                    // first close.
                    let mut depth = 1_usize;
                    i += 2;
                    while depth > 0 && i + 1 < bytes.len() {
                        if bytes[i] == b'/' && bytes[i + 1] == b'*' {
                            depth += 1;
                            i += 2;
                        } else if bytes[i] == b'*' && bytes[i + 1] == b'/' {
                            depth -= 1;
                            i += 2;
                        } else {
                            i += 1;
                        }
                    }
                    if depth > 0 {
                        i = bytes.len();
                    }
                }
                byte => {
                    text.push(byte);
                    i += 1;
                }
            }
        }
        Stripped {
            text: String::from_utf8_lossy(&text).into_owned(),
            literals,
        }
    }

    /// Where the character literal opening at `at` ends, or `None` when `at` opens a lifetime.
    ///
    /// A character literal is a quote, one character or an escape, and a closing quote; a lifetime
    /// is a quote and an identifier with no closing quote.
    fn char_literal_end(source: &str, at: usize) -> Option<usize> {
        let rest = source.get(at + 1..)?;
        let mut chars = rest.char_indices();
        let (_, first) = chars.next()?;
        if first == '\\' {
            let mut escaped = false;
            for (offset, character) in rest.char_indices().skip(1) {
                if escaped {
                    escaped = false;
                } else if character == '\\' {
                    escaped = true;
                } else if character == '\'' {
                    return Some(at + 1 + offset + 1);
                }
            }
            return None;
        }
        let (offset, character) = chars.next()?;
        (character == '\'').then_some(at + 1 + offset + character.len_utf8())
    }

    /// What a scan of a chunk of router source found.
    ///
    /// Also records registrations whose address could not be read, so the scan can say "there is a
    /// route here and I do not know its address".
    #[derive(Debug)]
    struct Registrations {
        /// Every path whose address is a string literal written at the registration.
        paths: Vec<String>,
        /// One entry per registration whose path argument is **not** such a literal, holding the
        /// source that follows it so the failure can name the line a reader has to go and look at.
        computed: Vec<String>,
    }

    /// Every path registered in a chunk of already-stripped router source.
    ///
    /// A registration is the needle in code, followed immediately (whitespace only) by a string
    /// literal. A needle inside a literal is ignored. Any other argument (a `const`, say) is
    /// reported in `computed`, not skipped, because taking the next literal below would read the
    /// following route's path. Separate from [`registered_paths`] so tests can feed it hostile
    /// source.
    fn paths_in(stripped: &Stripped) -> Registrations {
        let needle = registration_needle();
        let bytes = stripped.text.as_bytes();
        let mut paths = Vec::new();
        let mut computed = Vec::new();
        let mut from = 0;
        while let Some(at) = stripped.text[from..]
            .find(needle.as_str())
            .map(|offset| from + offset)
        {
            from = at + needle.len();
            if stripped
                .literals
                .iter()
                .any(|range| range.start <= at && at < range.end)
            {
                continue;
            }
            // The argument starts after any whitespace: `.route(` and `.route(\n    ` are both
            // ordinary here.
            let mut quote = from;
            while bytes.get(quote).is_some_and(u8::is_ascii_whitespace) {
                quote += 1;
            }
            // A literal's recorded range starts one past its opening quote, so this is the
            // literal that opens at `quote` and no other.
            match stripped
                .literals
                .iter()
                .find(|range| range.start == quote + 1)
                .cloned()
            {
                Some(range) => paths.push(format!("/api/session{}", &stripped.text[range])),
                None => computed.push(
                    stripped.text[quote..]
                        .chars()
                        .take_while(|character| *character != '\n')
                        .take(60)
                        .collect::<String>(),
                ),
            }
        }
        paths.sort();
        paths.dedup();
        Registrations { paths, computed }
    }

    /// Every path `router` registers, read off this module's own source.
    ///
    /// Axum cannot enumerate a built `Router`'s paths, so they come from source and [`mounted`]
    /// asks the app for methods. Covers registrations in this file only: a route mounted from
    /// another module or a macro is invisible. A registration here whose path is not a literal is
    /// refused.
    fn registered_paths() -> Vec<String> {
        let found = paths_in(&without_comments(include_str!("mod.rs")));
        assert!(
            found.computed.is_empty(),
            "this module registers {} route(s) whose path is not a literal written at the \
             registration, so the scan cannot know their addresses and every count below is short \
             by that many: {:?}. Write the path literally, or mount the route elsewhere — but do \
             not leave it here, where it is counted as covered and is not",
            found.computed.len(),
            found.computed
        );
        found.paths
    }

    /// A router template as an address a request can be sent to.
    ///
    /// Every parameter gets a value that cannot be mistaken for a fixed segment. The token in
    /// particular must not read as `links`, because `/review/links` and `/review/{token}` are two
    /// different routes and `matchit` prefers the fixed one.
    fn probe_path(template: &str) -> String {
        let mut out = String::with_capacity(template.len());
        for segment in template.split('/').skip(1) {
            out.push('/');
            if segment.starts_with('{') && segment.ends_with('}') {
                out.push_str(match segment {
                    "{id}" => "00000000-0000-0000-0000-000000000000",
                    "{targetType}" => "influencer",
                    "{token}" => "not-a-real-token",
                    "{month}" => "2026-08",
                    other => panic!(
                        "{other} is a path parameter with no probe value; add one rather than \
                         letting the walk send a literal brace"
                    ),
                });
            } else {
                out.push_str(segment);
            }
        }
        out
    }

    /// A distinct address per probe.
    ///
    /// From the documentation range. `Group::Auth` and `Group::Tools` count per address, and this
    /// walk sends nearly two hundred requests, so a shared address would hit a 429.
    fn probe_address(nth: usize) -> String {
        format!("192.0.2.{}", nth % 250)
    }

    /// Every method-and-path pair the built application answers on this surface.
    ///
    /// Paths from [`registered_paths`], methods from the application itself. Each path is asked
    /// [`EXISTENCE_PROBE`] first, and then each of [`PROBE_METHODS`] in turn, where a 405 is
    /// *that path, not that method* and anything else is a route that ran, whatever it decided
    /// afterwards: 401 for the signed-in ones, 400 or 415 for the ones wanting a body, 404 from
    /// inside a handler for a token that is not one.
    async fn mounted(harness: &Harness) -> std::collections::BTreeSet<(String, String)> {
        let mut out = std::collections::BTreeSet::new();
        let mut sent = 0_usize;
        for template in registered_paths() {
            let path = probe_path(&template);

            sent += 1;
            let exists = harness
                .request_from_ip(&probe_address(sent), EXISTENCE_PROBE, &path)
                .await;
            assert_ne!(
                exists.status, 429,
                "{EXISTENCE_PROBE} {path} was rate limited, so this walk is measuring the limiter \
                 rather than the router"
            );
            assert_eq!(
                exists.status, 405,
                "{EXISTENCE_PROBE} {path} answered {} rather than 405. A 404 means this module's \
                 source registers a path the router does not serve; anything else means \
                 {EXISTENCE_PROBE} is now mounted somewhere and can no longer be the oracle for \
                 whether a path exists at all",
                exists.status
            );

            for method in PROBE_METHODS {
                sent += 1;
                let reply = harness
                    .request_from_ip(&probe_address(sent), method, &path)
                    .await;
                assert_ne!(
                    reply.status, 429,
                    "{method} {path} was rate limited, so this walk is measuring the limiter \
                     rather than the router"
                );
                if reply.status != 405 {
                    out.insert(((*method).to_owned(), template.clone()));
                }
            }
        }
        out
    }

    /// Every `/api/session` call the site's own pages make, read off `apps/web/src`.
    ///
    /// The method comes back beside the path where the two are adjacent, and empty where they are
    /// not (`AuthForm`'s `path:` fields, `AppNav`'s sign-out form). Those are checked by path only.
    fn session_calls_in_the_web_tree() -> std::collections::BTreeSet<(String, String)> {
        const MARKER: &str = "${SESSION_API}";

        let web = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join("apps/web/src");

        let mut out = std::collections::BTreeSet::new();
        for source in web_sources(&web) {
            let text = std::fs::read_to_string(&source).expect("a readable web source file");
            let mut from = 0;
            while let Some(at) = text[from..].find(MARKER).map(|offset| from + offset) {
                let start = at + MARKER.len();
                let end = text[start..]
                    .find('`')
                    .map_or(text.len(), |offset| start + offset);
                out.insert((
                    adjacent_method(&text, at).unwrap_or_default(),
                    format!("/api/session{}", shape(&text[start..end])),
                ));
                from = end.max(start + 1);
            }
        }
        out
    }

    /// The verb of the `apiRequest` call this address is an argument to, when there is one.
    ///
    /// Anchored on the nearest `apiRequest` behind the address, and refused when another backtick
    /// falls between, so one call's verb is not read onto the next.
    fn adjacent_method(text: &str, at: usize) -> Option<String> {
        let mut start = at.saturating_sub(300);
        while !text.is_char_boundary(start) {
            start += 1;
        }
        let window = text.get(start..at)?;
        let call = window.rfind("apiRequest")?;
        let between = &window[call..];
        // The last character is the backtick opening the address itself; an earlier one means a
        // second template literal sits in between and this call is not ours.
        if between[..between.len().saturating_sub(1)].contains('`') {
            return None;
        }
        ["GET", "POST", "PATCH", "DELETE"]
            .into_iter()
            .filter_map(|method| {
                between
                    .find(format!("'{method}'").as_str())
                    .map(|offset| (offset, method.to_owned()))
            })
            .min_by_key(|(offset, _)| *offset)
            .map(|(_, method)| method)
    }

    /// A path with every parameter reduced to a pair of empty braces.
    ///
    /// The two sides spell parameters differently — the router writes a named brace, an island
    /// writes an interpolation — and neither name is a fact about the route. What is a fact is
    /// which segments are fixed. An interpolation that is not a whole segment is a query builder
    /// appended to one and is dropped, as is anything from a `?` on.
    fn shape(path: &str) -> String {
        let bytes = path.as_bytes();
        let mut out = String::with_capacity(path.len());
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'?' {
                break;
            }
            let opens = bytes[i] == b'{' || (bytes[i] == b'$' && bytes.get(i + 1) == Some(&b'{'));
            if !opens {
                out.push(char::from(bytes[i]));
                i += 1;
                continue;
            }
            let mut depth = 0_usize;
            while i < bytes.len() {
                if bytes[i] == b'{' {
                    depth += 1;
                } else if bytes[i] == b'}' {
                    depth -= 1;
                    if depth == 0 {
                        i += 1;
                        break;
                    }
                }
                i += 1;
            }
            if out.ends_with('/') {
                out.push_str("{}");
            }
        }
        out
    }

    /// Every TypeScript, TSX and Astro file under a directory, recursively.
    ///
    /// The whole tree, not a hand-listed set: the file with the next unrouted call would not be on
    /// a list.
    fn web_sources(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
        let mut out = Vec::new();
        let entries = std::fs::read_dir(dir).expect("a readable web source directory");
        for entry in entries {
            let path = entry.expect("a readable dir entry").path();
            if path.is_dir() {
                out.extend(web_sources(&path));
            } else if matches!(
                path.extension().and_then(std::ffi::OsStr::to_str),
                Some("ts" | "tsx" | "astro")
            ) {
                out.push(path);
            }
        }
        out
    }

    #[tokio::test]
    async fn the_list_is_every_pair_the_router_mounts() {
        // `PATHS` must equal what the router mounts, in both directions.
        let harness = Harness::new().await;

        let registered = registered_paths();
        assert!(
            registered.len() >= 30,
            "the source scan found only {} registered paths, so it has stopped matching and \
             everything below it is vacuous",
            registered.len()
        );

        let derived = mounted(&harness).await;
        assert_eq!(
            derived.len(),
            MOUNTED_PAIRS,
            "the router mounts {} method-and-path pairs and MOUNTED_PAIRS says {MOUNTED_PAIRS}",
            derived.len()
        );

        let listed: std::collections::BTreeSet<(String, String)> = PATHS
            .iter()
            .map(|(method, path)| ((*method).to_owned(), (*path).to_owned()))
            .collect();
        assert_eq!(
            listed.len(),
            PATHS.len(),
            "PATHS holds a duplicate row: {} rows, {} distinct",
            PATHS.len(),
            listed.len()
        );

        let unlisted: Vec<_> = derived.difference(&listed).collect();
        let unmounted: Vec<_> = listed.difference(&derived).collect();
        assert!(
            unlisted.is_empty() && unmounted.is_empty(),
            "PATHS and the router disagree.\n  mounted and unlisted: {unlisted:?}\n  listed and \
             unmounted: {unmounted:?}"
        );
    }

    #[tokio::test]
    async fn every_path_the_islands_call_is_routed() {
        // Every call the islands make must reach a mounted route.
        let harness = Harness::new().await;
        let derived = mounted(&harness).await;
        let pairs: std::collections::BTreeSet<(String, String)> = derived
            .iter()
            .map(|(method, path)| (method.clone(), shape(path)))
            .collect();
        let paths: std::collections::BTreeSet<String> =
            pairs.iter().map(|(_, path)| path.clone()).collect();

        let calls = session_calls_in_the_web_tree();
        assert!(
            calls.len() >= MIN_ISLAND_CALLS,
            "only {} `/api/session` calls were found under apps/web/src, so the scan has stopped \
             matching",
            calls.len()
        );
        assert!(
            calls
                .iter()
                .filter(|(method, _)| method.as_str() == "DELETE")
                .count()
                >= MIN_ISLAND_DELETES,
            "the scan attributed fewer than {MIN_ISLAND_DELETES} DELETEs to the islands, which is \
             the attribution the finding behind this test was about"
        );

        for (method, path) in &calls {
            if method.is_empty() {
                assert!(
                    paths.contains(path),
                    "a page calls {path} and this surface mounts no such path"
                );
            } else {
                assert!(
                    pairs.contains(&(method.clone(), path.clone())),
                    "a page calls {method} {path} and this surface does not serve it"
                );
            }
        }
    }

    #[test]
    fn the_scanner_survives_the_lexer_traps_this_repository_has_produced() {
        // Each case is a shape that has blanked real code in a scanner, fed in directly. One source
        // per trap: in a combined fixture, quote parity can resynchronise and hide a broken arm.
        let quote = '"';
        let call = registration_needle();
        // The registration every case has to come back with, placed after the trap so that a
        // mishandled one swallows it.
        let live = format!("{call}{quote}/real{quote}, get(x))\n");
        let found = (vec!["/api/session/real".to_owned()], 0_usize);
        // Both halves of the answer: a quoted registration lands in `computed`, not `paths`, so the
        // count of unreadable registrations is asserted too, at zero.
        let scan = |source: &str| {
            let read = paths_in(&without_comments(source));
            (read.paths, read.computed.len())
        };

        assert_eq!(
            scan(&format!("let separator = '{quote}';\n{live}")),
            found,
            "a character literal holding a double quote opened a string, which is the defect that \
             blanked 7,812 characters of real code in `check-no-caller`"
        );

        assert_eq!(
            scan(&format!("fn f<'a>(x: &str) {{ let _ = x; }}\n{live}")),
            found,
            "a lifetime was read as a character literal and the scan ran to the next quote"
        );

        assert_eq!(
            scan(&format!(
                "// {call}{quote}/commented{quote}, get(x))\n{live}"
            )),
            found,
            "a commented-out registration was counted as one"
        );

        assert_eq!(
            scan(&format!(
                "/* outer /* nested */ {call}{quote}/blocked{quote}, get(x)) */\n{live}"
            )),
            found,
            "the block comment ended at the first close rather than at the matching one, so the \
             text after a nested comment was read as code"
        );

        assert_eq!(
            scan(&format!(
                "let label = {quote}{call}{quote};\nlet other = {quote}not-a-path{quote};\n{live}"
            )),
            found,
            "a registration quoted inside a string was read as a real one — which now shows up as \
             a registration this scan cannot read rather than as an invented path, and either way \
             it is a mention of a route and not a route"
        );

        assert_eq!(
            scan(&format!(
                "let escaped = {quote}a \\{quote} b{quote};\n{live}"
            )),
            found,
            "an escaped quote closed its own string, which puts every following literal out of \
             phase"
        );
    }

    #[test]
    fn a_registration_whose_path_is_not_a_literal_is_refused_rather_than_read_as_the_next_one() {
        // A route whose address is a `const`: the scan must report it, not take the next
        // registration's path as its own.
        let quote = '"';
        let call = registration_needle();

        let hidden = format!("const BACKDOOR: &str = {quote}/internal/impersonate{quote};\n")
            + &format!("{call}BACKDOOR, post(billing::checkout))\n")
            + &format!("{call}{quote}/sign-out{quote}, post(auth::sign_out))\n");

        let found = paths_in(&without_comments(&hidden));
        assert_eq!(
            found.paths,
            vec!["/api/session/sign-out".to_owned()],
            "a registration carrying no literal took the next one's path"
        );
        assert_eq!(
            found.computed.len(),
            1,
            "the registration the scan cannot read was dropped instead of reported, which is how \
             it came to be counted as covered: {found:?}"
        );
        assert!(
            found.computed[0].starts_with("BACKDOOR"),
            "the report says {:?} rather than naming the argument a reader has to go and look at",
            found.computed[0]
        );

        // The refusal is of the registration it cannot see, not of the ones it can: the same
        // route written with its address in place is read normally.
        let spelled =
            format!("{call}{quote}/internal/impersonate{quote}, post(billing::checkout))\n");
        let read = paths_in(&without_comments(&spelled));
        assert_eq!(
            read.paths,
            vec!["/api/session/internal/impersonate".to_owned()]
        );
        assert!(read.computed.is_empty());

        // And `rustfmt` breaks a long registration across lines — `/team/members/{id}` is written
        // that way in the router above — so whitespace between `(` and the quote is ordinary and
        // must not read as an unreadable argument.
        let wrapped = format!("{call}\n            {quote}/wrapped{quote},\n    get(x),\n)\n");
        let across = paths_in(&without_comments(&wrapped));
        assert_eq!(across.paths, vec!["/api/session/wrapped".to_owned()]);
        assert!(
            across.computed.is_empty(),
            "a registration `rustfmt` wrapped was reported as unreadable, which would fail the \
             build on formatting"
        );
    }

    #[tokio::test]
    async fn a_rotating_credential_does_not_buy_a_fresh_credential_bucket() {
        // The credential routes share one per-IP bucket. The key must be the address, not an
        // `Authorization` header the attacker picks, or each attempt gets a fresh bucket
        // (`/sign-up`'s 409 oracle relies on this limiter). The allowance is spent on `/recover`,
        // the cheapest route, and the refusal asserted on `/sign-in`.
        let harness = Harness::new().await;
        let address = "203.0.113.9";

        for attempt in 0..crate::ratelimit::Group::Auth.limit() {
            let credential = format!("Bearer junk-{attempt}");
            let response = harness
                .post_from_ip_with(
                    address,
                    ("authorization", &credential),
                    "/api/session/recover",
                    serde_json::json!({ "email": "nobody@example.com" }),
                )
                .await;
            assert_ne!(response.status, 429, "attempt {attempt} was refused early");
        }

        let refused = harness
            .post_from_ip_with(
                address,
                ("authorization", "Bearer junk-final"),
                "/api/session/sign-in",
                serde_json::json!({ "email": harness.email.clone(), "password": "wrong" }),
            )
            .await;
        assert_eq!(refused.status, 429, "{}", refused.body());
        assert_eq!(refused.error_type().as_deref(), Some("rate_limited"));

        // And the other direction: the address is still the unit, so exhausting one does not
        // throttle everybody. A fix that put every caller in one bucket would pass the assertion
        // above and take the product down.
        let elsewhere = harness
            .post_from_ip(
                "198.51.100.4",
                "/api/session/recover",
                serde_json::json!({ "email": "nobody@example.com" }),
            )
            .await;
        assert_ne!(elsewhere.status, 429, "{}", elsewhere.body());
    }

    #[tokio::test]
    async fn a_rotating_session_cookie_does_not_buy_a_fresh_totp_bucket() {
        // The same through the other door: a made-up cookie must not mint a fresh bucket for
        // guessing a six-digit code.
        let harness = Harness::new().await;
        let address = "203.0.113.11";
        let cookie_name = harness.session_cookie();

        for attempt in 0..crate::ratelimit::Group::Auth.limit() {
            let cookie = format!("{cookie_name}=made-up-{attempt}");
            let response = harness
                .post_from_ip_with(
                    address,
                    ("cookie", &cookie),
                    "/api/session/totp/challenge",
                    serde_json::json!({ "code": "000000" }),
                )
                .await;
            assert_eq!(
                response.status,
                401,
                "attempt {attempt}: {}",
                response.body()
            );
        }

        let refused = harness
            .post_from_ip_with(
                address,
                ("cookie", &format!("{cookie_name}=made-up-final")),
                "/api/session/totp/challenge",
                serde_json::json!({ "code": "000000" }),
            )
            .await;
        assert_eq!(refused.status, 429, "{}", refused.body());
    }

    #[tokio::test]
    async fn a_key_cannot_reach_the_first_party_surface() {
        // The whole reason this is a second surface. A leaked key must not be able to mint another
        // one, invite a member, or connect an account.
        let harness = Harness::new().await;
        for (method, path) in [
            ("GET", "/api/session/api-keys"),
            ("GET", "/api/session/team"),
            ("POST", "/api/session/billing/checkout"),
            // A key that could mint a review link could approve its own posts through it.
            ("POST", "/api/session/review/links"),
            ("PATCH", "/api/session/workspaces/approval"),
            // Moving between teams. A key is minted inside one team and carries its tenant in the
            // credential itself, so a key that could switch would be a key that reassigned what it
            // is scoped to — and `scopes_for_role` would then hand it the other team's seat.
            ("GET", "/api/session/teams"),
        ] {
            let response = harness.request_as_key(method, path, None).await;
            assert_eq!(response.status, 401, "{method} {path} accepted a key");
        }
    }
}
