//! [`UrlGuard`]: refuses a customer-supplied URL before it is fetched (SSRF defence).
//!
//! Targets: the cloud metadata service (`169.254.169.254`), internal hosts, loopback, and their
//! v6 spellings. The check is on **every** resolved address, never the host name. Callers pin the
//! vetted addresses into the client (`resolve_to_addrs`) so DNS cannot answer differently at
//! connect time, follow no redirects, and re-run the guard on every hop.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use url::Url;

use crate::error::{BlockReason, ProviderError, ProviderResult};
use crate::site::resolver::{Resolver, SystemResolver};

/// The longest URL we echo back in a refusal.
const MAX_ECHOED_URL: usize = 200;

/// Which addresses a guard is willing to connect to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressPolicy {
    /// Public, routable addresses only. The only policy a running service may use.
    PublicOnly,
    /// Public addresses plus loopback, for tests against a local server. Private ranges,
    /// link-local and the metadata address stay blocked.
    AllowLoopback,
}

/// Refuses URLs that must not be fetched.
#[derive(Debug, Clone, Copy)]
pub struct UrlGuard {
    policy: AddressPolicy,
}

impl Default for UrlGuard {
    fn default() -> Self {
        Self::public()
    }
}

impl UrlGuard {
    /// The production guard.
    #[must_use]
    pub const fn public() -> Self {
        Self {
            policy: AddressPolicy::PublicOnly,
        }
    }

    /// A guard that also permits loopback. **Never** construct one in a running service.
    #[must_use]
    pub const fn for_tests() -> Self {
        Self {
            policy: AddressPolicy::AllowLoopback,
        }
    }

    /// The policy in force.
    #[must_use]
    pub const fn policy(self) -> AddressPolicy {
        self.policy
    }

    /// Parse and check a URL's shape, before any DNS traffic.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Blocked`] for a scheme other than `http`/`https`, a missing host, or an
    /// unparseable URL.
    pub fn parse(self, raw: &str) -> ProviderResult<Url> {
        let url = Url::parse(raw.trim()).map_err(|_| blocked(raw, BlockReason::Unparseable))?;
        self.check_shape(&url)?;
        Ok(url)
    }

    /// Check an already-parsed URL's scheme and host.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Blocked`].
    pub fn check_shape(self, url: &Url) -> ProviderResult<()> {
        // `file:`, `data:`, `gopher:` etc. are the classic escapes: `file:///etc/passwd` is a file
        // read with no network at all.
        if !matches!(url.scheme(), "http" | "https") {
            return Err(blocked(url.as_str(), BlockReason::UnsupportedScheme));
        }
        if url.host_str().unwrap_or_default().is_empty() {
            return Err(blocked(url.as_str(), BlockReason::MissingHost));
        }
        Ok(())
    }

    /// Resolve a URL's host and refuse it unless **every** address is acceptable.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Blocked`] when the host does not resolve or resolves anywhere we refuse
    /// to connect.
    pub async fn resolve(self, url: &Url) -> ProviderResult<Vec<SocketAddr>> {
        self.resolve_via(url, &SystemResolver).await
    }

    /// Resolve a URL's host through `resolver` and refuse it unless **every** address is
    /// acceptable. The resolver is injectable so tests can use [`FakeResolver`](super::FakeResolver).
    ///
    /// # Errors
    ///
    /// [`ProviderError::Blocked`] when the host does not resolve or resolves anywhere we refuse
    /// to connect.
    pub async fn resolve_via(
        self,
        url: &Url,
        resolver: &dyn Resolver,
    ) -> ProviderResult<Vec<SocketAddr>> {
        self.check_shape(url)?;
        let port = url.port_or_known_default().unwrap_or(80);
        let display = url.as_str();

        // A literal address is decided here and never sent to a resolver: the resolver is an
        // attacker-influenced oracle, and `Url::host_str` keeps v6 brackets, which `getaddrinfo`
        // cannot resolve. The verdict must not depend on which resolver is installed.
        let addresses = match url.host() {
            Some(url::Host::Ipv4(v4)) => vec![SocketAddr::new(IpAddr::V4(v4), port)],
            Some(url::Host::Ipv6(v6)) => vec![SocketAddr::new(IpAddr::V6(v6), port)],
            _ => {
                resolver
                    .resolve(url.host_str().unwrap_or_default(), port)
                    .await?
            }
        };
        if addresses.is_empty() {
            return Err(blocked(display, BlockReason::Unresolvable));
        }

        for address in &addresses {
            if !self.permits(address.ip()) {
                // Every address, not just the first.
                return Err(blocked(display, BlockReason::PrivateAddress));
            }
        }
        Ok(addresses)
    }

    /// Whether this guard will connect to an address.
    #[must_use]
    pub fn permits(self, ip: IpAddr) -> bool {
        match forbidden_reason(ip) {
            None => true,
            Some(reason) => {
                self.policy == AddressPolicy::AllowLoopback && reason == FORBIDDEN_LOOPBACK
            }
        }
    }
}

/// The reason token for loopback, the one category the test policy may re-admit.
const FORBIDDEN_LOOPBACK: &str = "loopback";

/// Why an address must not be connected to, or `None` if it is fine. A token, not a `bool`, so
/// the log says which rule fired.
#[must_use]
pub fn forbidden_reason(ip: IpAddr) -> Option<&'static str> {
    match ip {
        IpAddr::V4(v4) => forbidden_v4(v4),
        IpAddr::V6(v6) => forbidden_v6(v6),
    }
}

fn forbidden_v4(ip: Ipv4Addr) -> Option<&'static str> {
    let [a, b, _, _] = ip.octets();
    if ip.is_loopback() {
        return Some(FORBIDDEN_LOOPBACK);
    }
    if ip.is_unspecified() {
        // On Linux, connecting to `0.0.0.0` reaches localhost.
        return Some("unspecified");
    }
    if a == 0 {
        // The rest of `0.0.0.0/8`, RFC 1122's "this network". `Ipv4Addr::is_unspecified` is the
        // /32 only.
        return Some("this_network");
    }
    if ip.is_link_local() {
        // `169.254.0.0/16`, where every cloud metadata service lives.
        return Some("link_local");
    }
    if ip.is_private() {
        return Some("private_v4");
    }
    if ip.is_broadcast() {
        return Some("broadcast");
    }
    if ip.is_documentation() {
        return Some("documentation");
    }
    if ip.is_multicast() {
        return Some("multicast");
    }
    // `100.64.0.0/10`, carrier-grade NAT, often a container network. `Ipv4Addr::is_shared` is
    // still unstable.
    if a == 100 && (64..128).contains(&b) {
        return Some("shared_cgnat");
    }
    // `198.18.0.0/15`, benchmarking. Also unstable in std.
    if a == 198 && (b == 18 || b == 19) {
        return Some("benchmarking");
    }
    // `240.0.0.0/4`, reserved. Unstable in std.
    if a >= 240 {
        return Some("reserved");
    }
    None
}

fn forbidden_v6(ip: Ipv6Addr) -> Option<&'static str> {
    if ip.is_loopback() {
        return Some(FORBIDDEN_LOOPBACK);
    }
    if ip.is_unspecified() {
        return Some("unspecified");
    }

    let segments = ip.segments();

    // An IPv4-mapped address (`::ffff:127.0.0.1`) is the standard way to smuggle a v4 target
    // past a v6-unaware check, and several resolvers hand them back for dual-stack hosts.
    if let Some(v4) = ip.to_ipv4_mapped() {
        return forbidden_v4(v4);
    }
    // The deprecated IPv4-compatible form (`::127.0.0.1`) is still routable by some stacks.
    if segments[0..6] == [0, 0, 0, 0, 0, 0] {
        return forbidden_v4(embedded_v4(segments[6], segments[7])).or(Some("ipv4_compatible"));
    }
    // `::ffff:0:0:0/96`, RFC 2765's IPv4-*translated* form. One segment along from the
    // IPv4-mapped form that `to_ipv4_mapped` handles above (`ffff` in segment 4 rather than 5),
    // and just as much a v4 destination.
    if segments[0..4] == [0, 0, 0, 0] && segments[4] == 0xffff && segments[5] == 0 {
        return forbidden_v4(embedded_v4(segments[6], segments[7])).or(Some("ipv4_translated"));
    }
    // `64:ff9b::/96` (RFC 6052 NAT64) and `64:ff9b:1::/48` (RFC 8215 local-use): a gateway
    // translates the low 32 bits back to v4, so `64:ff9b::a9fe:a9fe` is the metadata service. The
    // whole prefix is refused; the embedded address is decoded first so the log names the target.
    if segments[0] == 0x0064 && segments[1] == 0xff9b {
        return forbidden_v4(embedded_v4(segments[6], segments[7])).or(Some("nat64"));
    }
    // `2002::/16`, 6to4: the embedded v4 is the real destination.
    if segments[0] == 0x2002 {
        return forbidden_v4(embedded_v4(segments[1], segments[2])).or(Some("six_to_four"));
    }
    // `2001::/32`, Teredo. The client address is the last two segments, bitwise-inverted.
    if segments[0] == 0x2001 && segments[1] == 0x0000 {
        return forbidden_v4(embedded_v4(!segments[6], !segments[7])).or(Some("teredo"));
    }
    if segments[0] & 0xfe00 == 0xfc00 {
        // `fc00::/7`, unique local — the v6 answer to `10.0.0.0/8`.
        return Some("unique_local");
    }
    if segments[0] & 0xffc0 == 0xfe80 {
        // `fe80::/10`, link-local.
        return Some("link_local_v6");
    }
    if ip.is_multicast() {
        return Some("multicast_v6");
    }
    if segments[0] == 0x2001 && segments[1] == 0x0db8 {
        return Some("documentation_v6");
    }
    None
}

/// The v4 address carried in two v6 segments, most significant first. One helper, so no prefix
/// check can transpose an octet.
const fn embedded_v4(high: u16, low: u16) -> Ipv4Addr {
    Ipv4Addr::new(
        (high >> 8) as u8,
        (high & 0xff) as u8,
        (low >> 8) as u8,
        (low & 0xff) as u8,
    )
}

/// A refusal carrying a truncated URL.
fn blocked(url: &str, reason: BlockReason) -> ProviderError {
    ProviderError::Blocked {
        url: url.chars().take(MAX_ECHOED_URL).collect(),
        reason,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr as _;

    fn ip(text: &str) -> IpAddr {
        IpAddr::from_str(text).expect("valid address")
    }

    #[test]
    fn the_cloud_metadata_address_is_refused() {
        // Returns the machine's IAM credentials on a default host.
        assert_eq!(forbidden_reason(ip("169.254.169.254")), Some("link_local"));
        assert!(!UrlGuard::public().permits(ip("169.254.169.254")));
        // Still refused under the test policy, which relaxes loopback and nothing else.
        assert!(!UrlGuard::for_tests().permits(ip("169.254.169.254")));
    }

    #[test]
    fn private_and_loopback_ranges_are_refused() {
        for address in [
            "127.0.0.1",
            "127.1.2.3",
            "10.0.0.5",
            "172.16.0.1",
            "172.31.255.254",
            "192.168.1.1",
            "0.0.0.0",
            "100.64.0.1",
            "198.18.0.1",
            "240.0.0.1",
            "255.255.255.255",
            "224.0.0.1",
        ] {
            assert!(
                forbidden_reason(ip(address)).is_some(),
                "{address} must be refused"
            );
        }
    }

    #[test]
    fn public_addresses_are_permitted() {
        for address in [
            "1.1.1.1",
            "93.184.216.34",
            "172.32.0.1",
            "8.8.8.8",
            "2606:4700::1111",
        ] {
            assert!(
                forbidden_reason(ip(address)).is_none(),
                "{address} must be allowed"
            );
        }
    }

    #[test]
    fn ipv6_spellings_of_a_private_target_are_refused() {
        // Each reaches the local network while looking like an ordinary v6 address.
        assert_eq!(forbidden_reason(ip("::1")), Some("loopback"));
        assert_eq!(forbidden_reason(ip("::ffff:127.0.0.1")), Some("loopback"));
        assert_eq!(
            forbidden_reason(ip("::ffff:169.254.169.254")),
            Some("link_local")
        );
        assert_eq!(forbidden_reason(ip("fd00::1")), Some("unique_local"));
        assert_eq!(forbidden_reason(ip("fe80::1")), Some("link_local_v6"));
        assert!(
            forbidden_reason(ip("2002:7f00:1::")).is_some(),
            "6to4 wrapping 127.0.0.1"
        );
        assert!(
            forbidden_reason(ip("::0.0.0.1")).is_some(),
            "ipv4-compatible form"
        );
    }

    #[test]
    fn only_loopback_is_re_admitted_by_the_test_policy() {
        // The test policy relaxes loopback only, so tests still exercise the guard.
        let guard = UrlGuard::for_tests();
        assert!(guard.permits(ip("127.0.0.1")));
        assert!(guard.permits(ip("::1")));
        assert!(!guard.permits(ip("10.0.0.1")));
        assert!(!guard.permits(ip("fd00::1")));
        assert!(!guard.permits(ip("169.254.169.254")));
    }

    #[test]
    fn non_http_schemes_are_refused() {
        let guard = UrlGuard::public();
        for raw in [
            "file:///etc/passwd",
            "gopher://127.0.0.1:6379/_INFO",
            "data:text/html,<h1>hi</h1>",
            "ftp://example.com/",
        ] {
            let error = guard.parse(raw).expect_err("must refuse");
            assert!(
                matches!(
                    error,
                    ProviderError::Blocked {
                        reason: BlockReason::UnsupportedScheme,
                        ..
                    }
                ),
                "{raw}: {error:?}"
            );
        }
        assert!(guard.parse("https://example.com/").is_ok());
    }

    #[test]
    fn a_refusal_truncates_the_url_it_echoes() {
        // The URL is attacker-chosen and unbounded; it must not become a huge log line.
        let long = format!("https://example.com/{}", "a".repeat(5_000));
        let error = UrlGuard::public()
            .parse(&format!("ftp://{long}"))
            .expect_err("refused");
        assert!(error.to_string().len() < 400, "{}", error.to_string().len());
    }

    #[test]
    fn nat64_and_translation_prefixes_do_not_launder_a_private_target() {
        // `64:ff9b::a9fe:a9fe` is `169.254.169.254` through a NAT64 gateway.
        assert_eq!(
            forbidden_reason(ip("64:ff9b::a9fe:a9fe")),
            Some("link_local"),
            "NAT64-wrapped metadata address"
        );
        assert_eq!(forbidden_reason(ip("64:ff9b::7f00:1")), Some("loopback"));
        assert_eq!(forbidden_reason(ip("64:ff9b::a00:5")), Some("private_v4"));
        // A NAT64-wrapped public address is refused too: no gateway is configured here.
        assert_eq!(forbidden_reason(ip("64:ff9b::101:101")), Some("nat64"));
        // RFC 8215's local-use prefix, which is local by definition.
        assert_eq!(
            forbidden_reason(ip("64:ff9b:1::a9fe:a9fe")),
            Some("link_local")
        );
        // RFC 2765 IPv4-translated (`::ffff:0:0:0/96`), one segment along from the mapped form
        // that `to_ipv4_mapped` already handles.
        assert_eq!(
            forbidden_reason(ip("::ffff:0:a9fe:a9fe")),
            Some("link_local")
        );
        assert_eq!(forbidden_reason(ip("::ffff:0:7f00:1")), Some("loopback"));
        // Neighbouring space is untouched: `64::` and `65:ff9b::` are not NAT64.
        assert_eq!(forbidden_reason(ip("64::1")), None);
        assert_eq!(forbidden_reason(ip("65:ff9b::1")), None);
    }

    #[test]
    fn the_whole_this_network_block_is_refused_not_just_the_all_zero_address() {
        // `is_unspecified` is `0.0.0.0/32`; the forbidden range is `0.0.0.0/8` (RFC 1122).
        assert_eq!(forbidden_reason(ip("0.0.0.0")), Some("unspecified"));
        assert_eq!(forbidden_reason(ip("0.1.2.3")), Some("this_network"));
        assert_eq!(forbidden_reason(ip("0.255.255.255")), Some("this_network"));
        assert_eq!(forbidden_reason(ip("1.0.0.0")), None, "the /8 ends at 0.x");
    }

    #[tokio::test]
    async fn an_ipv6_literal_url_is_judged_as_the_address_it_is() {
        // `Url::host_str` keeps the brackets on a v6 literal; the verdict must not depend on which
        // resolver is installed.
        let guard = UrlGuard::public();
        let url = Url::parse("http://[::1]:8080/").expect("valid");
        let error = guard
            .resolve_via(&url, &super::super::FakeResolver::new())
            .await
            .expect_err("must refuse");
        assert!(
            matches!(
                error,
                ProviderError::Blocked {
                    reason: BlockReason::PrivateAddress,
                    ..
                }
            ),
            "{error:?}"
        );

        // The system resolver must reach the same verdict: no DNS is consulted for a literal.
        let error = guard.resolve(&url).await.expect_err("must refuse");
        assert!(
            matches!(
                error,
                ProviderError::Blocked {
                    reason: BlockReason::PrivateAddress,
                    ..
                }
            ),
            "{error:?}"
        );

        // A public v6 literal is a legitimate site.
        let public = Url::parse("https://[2606:4700::1111]/").expect("valid");
        let addresses = guard.resolve(&public).await.expect("permitted");
        assert_eq!(addresses.len(), 1);
        assert_eq!(addresses[0].port(), 443);
        assert_eq!(addresses[0].ip(), ip("2606:4700::1111"));
    }

    #[tokio::test]
    async fn an_ip_literal_never_reaches_the_resolver() {
        // A resolver is an attacker-influenced oracle. `PanicResolver` fails the test if consulted.
        #[derive(Debug)]
        struct PanicResolver;
        #[async_trait::async_trait]
        impl Resolver for PanicResolver {
            async fn resolve(&self, _host: &str, _port: u16) -> ProviderResult<Vec<SocketAddr>> {
                Err(ProviderError::Config(
                    "the resolver was consulted for an IP literal",
                ))
            }
        }

        let guard = UrlGuard::public();
        for raw in ["http://93.184.216.34/", "https://[2606:4700::1111]/"] {
            let url = Url::parse(raw).expect("valid");
            assert!(
                guard.resolve_via(&url, &PanicResolver).await.is_ok(),
                "{raw} consulted the resolver or was refused"
            );
        }
    }

    #[tokio::test]
    async fn a_hostname_that_resolves_to_loopback_is_refused() {
        // `a.attacker.com` with an A record of 127.0.0.1 passes any name-based list.
        let guard = UrlGuard::public();
        let url = Url::parse("http://localhost:9/").expect("valid");
        let error = guard.resolve(&url).await.expect_err("must refuse");
        assert!(
            matches!(
                error,
                ProviderError::Blocked {
                    reason: BlockReason::PrivateAddress,
                    ..
                }
            ),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn a_literal_private_address_is_refused_without_dns() {
        let guard = UrlGuard::public();
        let url = Url::parse("http://169.254.169.254/latest/meta-data/").expect("valid");
        assert!(guard.resolve(&url).await.is_err());
    }

    #[tokio::test]
    async fn an_unresolvable_host_is_refused_rather_than_hung() {
        let guard = UrlGuard::public();
        let url = Url::parse("http://looptake-does-not-exist.invalid/").expect("valid");
        let error = guard.resolve(&url).await.expect_err("must refuse");
        assert!(
            matches!(
                error,
                ProviderError::Blocked {
                    reason: BlockReason::Unresolvable,
                    ..
                }
            ),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn a_public_name_pointing_at_the_metadata_service_is_refused() {
        // An ordinary public host name whose `A` record is the cloud metadata service. Only the
        // resolved address shows the attack.
        let resolver =
            super::super::FakeResolver::new().with_host("brand.example", [ip("169.254.169.254")]);
        let url = Url::parse("https://brand.example/").expect("valid");

        let error = UrlGuard::public()
            .resolve_via(&url, &resolver)
            .await
            .expect_err("must refuse");
        assert!(
            matches!(
                error,
                ProviderError::Blocked {
                    reason: BlockReason::PrivateAddress,
                    ..
                }
            ),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn one_private_record_among_public_ones_refuses_the_whole_host() {
        // A first-address check would connect to whichever record the connector picked.
        let resolver = super::super::FakeResolver::new()
            .with_host("split.example", [ip("93.184.216.34"), ip("10.0.0.5")]);
        let url = Url::parse("http://split.example/").expect("valid");
        assert!(
            UrlGuard::public()
                .resolve_via(&url, &resolver)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn a_host_with_no_records_is_refused_as_unresolvable() {
        let url = Url::parse("http://nothing.example/").expect("valid");
        let error = UrlGuard::public()
            .resolve_via(&url, &super::super::FakeResolver::new())
            .await
            .expect_err("must refuse");
        assert!(
            matches!(
                error,
                ProviderError::Blocked {
                    reason: BlockReason::Unresolvable,
                    ..
                }
            ),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn the_test_policy_resolves_loopback_for_a_local_server() {
        let guard = UrlGuard::for_tests();
        let url = Url::parse("http://127.0.0.1:8/").expect("valid");
        let addresses = guard.resolve(&url).await.expect("permitted");
        assert_eq!(addresses.len(), 1);
        assert_eq!(addresses[0].port(), 8);
    }
}
