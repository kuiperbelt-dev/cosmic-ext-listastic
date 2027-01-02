//! Connecting where IPv6 is set up but leads nowhere.

use ureq::config::Config;
use ureq::http::Uri;
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};

/// Puts a host's IPv4 addresses first. The addresses are tried one after the other, and a dead
/// one takes seconds to give up. Without IPv4 its addresses fail at once.
#[derive(Debug, Default)]
struct Ipv4First(DefaultResolver);

impl Resolver for Ipv4First {
    fn resolve(
        &self,
        uri: &Uri,
        config: &Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let mut found = self.0.resolve(uri, config, timeout)?;
        found.sort_by_key(|a| a.is_ipv6());
        Ok(found)
    }
}

/// An agent for `config` that tries IPv4 first.
pub fn agent(config: Config) -> ureq::Agent {
    ureq::Agent::with_parts(config, DefaultConnector::default(), Ipv4First::default())
}
