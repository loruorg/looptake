//! DNS behind a trait, so the SSRF guard can be tested with [`FakeResolver`].
//!
//! The trait returns every address: a host with one public and one private `A` record must be
//! refused, so the guard checks the whole set.

use std::fmt;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs as _};

use async_trait::async_trait;

use crate::error::{ProviderError, ProviderResult};

/// The short name resolver failures are logged under.
const PROVIDER: &str = "site";

/// Turns a host name into the addresses we would connect to.
#[async_trait]
pub trait Resolver: fmt::Debug + Send + Sync {
    /// Every address `host` resolves to, at `port`.
    ///
    /// # Errors
    ///
    /// [`ProviderError::Transport`] when the lookup itself failed. A host that does not exist
    /// returns `Ok(vec![])`; the guard refuses an empty answer.
    async fn resolve(&self, host: &str, port: u16) -> ProviderResult<Vec<SocketAddr>>;
}

/// `getaddrinfo` on the blocking pool, so one slow DNS server does not stall the reactor.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemResolver;

#[async_trait]
impl Resolver for SystemResolver {
    async fn resolve(&self, host: &str, port: u16) -> ProviderResult<Vec<SocketAddr>> {
        let host = host.to_owned();
        let resolved = tokio::task::spawn_blocking(move || (host.as_str(), port).to_socket_addrs())
            .await
            .map_err(|_| ProviderError::Transport {
                provider: PROVIDER,
                message: "the DNS resolver task failed".to_owned(),
            })?;

        // An error and an empty answer mean the same to a caller: the host is unusable. Do not
        // report `NXDOMAIN` as a retriable transport failure.
        Ok(resolved.map_or_default(Iterator::collect))
    }
}

/// A resolver that answers from a table, for testing the address guard. Hosts match exactly and
/// case-insensitively; others resolve to nothing
/// ([`BlockReason::Unresolvable`](crate::error::BlockReason::Unresolvable)).
#[derive(Debug, Clone, Default)]
pub struct FakeResolver {
    hosts: std::collections::BTreeMap<String, Vec<IpAddr>>,
}

impl FakeResolver {
    /// An empty table: every host is unresolvable.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Answers every host with loopback, to point the crawler at a local `wiremock` server.
    /// Only [`UrlGuard::for_tests`](super::UrlGuard::for_tests) permits loopback.
    #[must_use]
    pub fn loopback(hosts: &[&str]) -> Self {
        let mut resolver = Self::new();
        for host in hosts {
            resolver = resolver.with_host(host, [IpAddr::from([127, 0, 0, 1])]);
        }
        resolver
    }

    /// Point `host` at `addresses`.
    #[must_use]
    pub fn with_host(mut self, host: &str, addresses: impl IntoIterator<Item = IpAddr>) -> Self {
        self.hosts
            .insert(host.to_ascii_lowercase(), addresses.into_iter().collect());
        self
    }
}

#[async_trait]
impl Resolver for FakeResolver {
    async fn resolve(&self, host: &str, port: u16) -> ProviderResult<Vec<SocketAddr>> {
        // A literal address resolves to itself, as `getaddrinfo` does, so a redirect to
        // `http://169.254.169.254/` is refused as private, not as unresolvable.
        if let Ok(literal) = host.trim_matches(['[', ']']).parse::<IpAddr>() {
            return Ok(vec![SocketAddr::new(literal, port)]);
        }
        Ok(self
            .hosts
            .get(&host.to_ascii_lowercase())
            .map_or_default(|addresses| {
                addresses
                    .iter()
                    .map(|ip| SocketAddr::new(*ip, port))
                    .collect::<Vec<_>>()
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr as _;

    #[tokio::test]
    async fn the_fake_answers_only_what_it_was_told() {
        let resolver = FakeResolver::new().with_host(
            "brand.example",
            [IpAddr::from_str("93.184.216.34").expect("ip")],
        );

        let found = resolver
            .resolve("brand.example", 443)
            .await
            .expect("resolves");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].port(), 443, "the port travels with the answer");

        assert!(
            resolver
                .resolve("other.example", 443)
                .await
                .expect("no error")
                .is_empty(),
            "an unknown host resolves to nothing rather than to something convenient"
        );
    }

    #[tokio::test]
    async fn host_matching_ignores_case_because_dns_does() {
        let resolver = FakeResolver::new().with_host("Brand.Example", [IpAddr::from([1, 1, 1, 1])]);
        assert_eq!(
            resolver
                .resolve("BRAND.EXAMPLE", 80)
                .await
                .expect("resolves")
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn the_fake_can_hand_back_several_addresses() {
        // One public record and one private one: a first-address check would connect to the second.
        let resolver = FakeResolver::new().with_host(
            "split.example",
            [
                IpAddr::from([93, 184, 216, 34]),
                IpAddr::from([10, 0, 0, 5]),
            ],
        );
        assert_eq!(
            resolver
                .resolve("split.example", 80)
                .await
                .expect("resolves")
                .len(),
            2
        );
    }

    #[tokio::test]
    async fn the_system_resolver_reports_a_missing_host_as_an_empty_answer() {
        // Not a transport failure: a typo must not be retried or page anyone.
        let found = SystemResolver
            .resolve("looptake-definitely-does-not-exist.invalid", 80)
            .await
            .expect("a missing host is not an error");
        assert!(found.is_empty());
    }
}
