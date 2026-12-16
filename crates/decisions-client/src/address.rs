//! The address of the decisions service: checked and put in one form
//! before anything is sent to it. Pure.
//!
//! The form is `scheme://host[:port]`, lower-case host, no path and no
//! trailing slash. `https://` works for any host. `http://` would send the
//! device's token in the clear, so it is allowed only where that stays on
//! this computer or on a network that carries its own encryption:
//! `localhost`, `127.0.0.0/8`, `[::1]`, a `.local` name, and a Tailscale
//! address (`100.64.0.0/10`). Anything else is refused here, so no request
//! is ever made to it.
//!
//! The app has the same rule for T3 Code on another computer
//! (`src-tauri/src/t3/remote/address.rs`). It is copied, not shared, so
//! this crate does not depend on the app's. This copy is narrower in one
//! way: the private LAN ranges are not allowed over `http://`.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr};

use url::{Host, Url};

/// Why an address was refused. Each message is one plain sentence for a
/// person.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AddressError {
    /// Nothing was entered.
    #[error("Enter the address of the decisions service.")]
    Empty,
    /// It does not start with `https://` or `http://`.
    #[error(
        "Start the address with https:// (or http:// on this computer, a .local name or Tailscale)."
    )]
    Scheme,
    /// It is not a web address.
    #[error("That is not a web address. Use one like https://decisions.example.org.")]
    NotAnAddress,
    /// It has a path, a query or a fragment.
    #[error("Use the address of the service itself, without a path after the name.")]
    Path,
    /// It is `http://` to a host where that is not safe.
    #[error(
        "Use https:// for this address. http:// is allowed only for this computer, .local names and Tailscale."
    )]
    HttpNotAllowed,
    /// It carries a user name or a password.
    #[error("Leave the user name and password out of the address.")]
    Credentials,
}

/// A checked address of the decisions service.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct ServiceAddress {
    origin: String,
}

impl ServiceAddress {
    /// Checks what a person typed, a setting holds or an environment
    /// variable gives, and puts it in the one form.
    pub fn parse(input: &str) -> Result<Self, AddressError> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Err(AddressError::Empty);
        }
        let lower = trimmed.to_ascii_lowercase();
        if !(lower.starts_with("https://") || lower.starts_with("http://")) {
            return Err(AddressError::Scheme);
        }
        let url = Url::parse(trimmed).map_err(|_| AddressError::NotAnAddress)?;
        if !url.username().is_empty() || url.password().is_some() {
            return Err(AddressError::Credentials);
        }
        if url.query().is_some() || url.fragment().is_some() {
            return Err(AddressError::Path);
        }
        if !url.path().trim_end_matches('/').is_empty() {
            return Err(AddressError::Path);
        }
        let host = url.host().ok_or(AddressError::NotAnAddress)?;
        if url.scheme() == "http" && !http_allowed(&host) {
            return Err(AddressError::HttpNotAllowed);
        }
        // `url` has already lower-cased the name and dropped a default port.
        let host = url
            .host_str()
            .ok_or(AddressError::NotAnAddress)?
            .to_ascii_lowercase();
        let origin = match url.port() {
            Some(port) => format!("{}://{host}:{port}", url.scheme()),
            None => format!("{}://{host}", url.scheme()),
        };
        Ok(Self { origin })
    }

    /// `scheme://host[:port]`, the form kept in the settings.
    pub fn as_str(&self) -> &str {
        &self.origin
    }

    /// `path` (starting with `/`) on this address.
    pub fn join(&self, path: &str) -> String {
        format!("{}{path}", self.origin)
    }
}

impl fmt::Display for ServiceAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.origin)
    }
}

impl fmt::Debug for ServiceAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ServiceAddress({})", self.origin)
    }
}

impl std::str::FromStr for ServiceAddress {
    type Err = AddressError;

    fn from_str(text: &str) -> Result<Self, AddressError> {
        Self::parse(text)
    }
}

fn http_allowed(host: &Host<&str>) -> bool {
    match host {
        Host::Domain(name) => {
            let name = name.trim_end_matches('.').to_ascii_lowercase();
            name == "localhost" || name.ends_with(".localhost") || name.ends_with(".local")
        }
        Host::Ipv4(ip) => ipv4_allowed(*ip),
        Host::Ipv6(ip) => match ip.to_ipv4_mapped() {
            Some(v4) => ipv4_allowed(v4),
            None => IpAddr::V6(*ip).is_loopback(),
        },
    }
}

/// Loopback, and Tailscale's `100.64.0.0/10`.
fn ipv4_allowed(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    ip.is_loopback() || (a == 100 && (64..=127).contains(&b))
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn norm(input: &str) -> String {
        ServiceAddress::parse(input)
            .unwrap_or_else(|error| panic!("{input}: {error}"))
            .as_str()
            .to_owned()
    }

    fn refused(input: &str) -> AddressError {
        match ServiceAddress::parse(input) {
            Ok(address) => panic!("{input} was accepted as {address}"),
            Err(error) => error,
        }
    }

    #[test]
    fn should_put_an_address_in_one_form() {
        assert_eq!(
            norm("  https://Decisions.Example.ORG/  "),
            "https://decisions.example.org"
        );
        assert_eq!(
            norm("https://decisions.example.org:8443"),
            "https://decisions.example.org:8443"
        );
        assert_eq!(
            norm("https://decisions.example.org:443/"),
            "https://decisions.example.org"
        );
        assert_eq!(norm("HTTP://127.0.0.1:8787"), "http://127.0.0.1:8787");
        assert_eq!(norm("http://[::1]:8787"), "http://[::1]:8787");
        let address = ServiceAddress::parse("https://decisions.example.org").unwrap();
        assert_eq!(
            address.join("/api/v1/me"),
            "https://decisions.example.org/api/v1/me"
        );
        assert_eq!(address.to_string(), "https://decisions.example.org");
        assert_eq!(
            "https://decisions.example.org".parse::<ServiceAddress>(),
            Ok(address)
        );
    }

    #[test]
    fn should_allow_https_anywhere() {
        assert_eq!(norm("https://8.8.8.8"), "https://8.8.8.8");
        assert_eq!(
            norm("https://192.168.1.20:8787"),
            "https://192.168.1.20:8787"
        );
    }

    #[test]
    fn should_allow_http_only_on_this_computer_local_names_and_tailscale() {
        for ok in [
            "http://localhost:8787",
            "http://LOCALHOST",
            "http://service.localhost:8787",
            "http://127.0.0.1:8787",
            "http://127.9.9.9",
            "http://100.64.0.1",
            "http://100.127.255.254:8787",
            "http://mac-studio.local:8787",
            "http://mac-studio.local.:8787",
            "http://[::1]",
            "http://[::ffff:127.0.0.1]:8787",
        ] {
            ServiceAddress::parse(ok).unwrap_or_else(|error| panic!("{ok}: {error}"));
        }
        for bad in [
            "http://10.1.2.3:8787",
            "http://172.16.0.1",
            "http://192.168.1.20:8787",
            "http://100.128.0.1",
            "http://100.63.0.1",
            "http://8.8.8.8",
            "http://decisions.example.org",
            "http://mac-studio.example.ts.net",
            "http://local",
            "http://notlocal",
            "http://[2001:db8::1]",
            "http://[::ffff:8.8.8.8]",
        ] {
            assert_eq!(refused(bad), AddressError::HttpNotAllowed, "{bad}");
        }
    }

    #[test]
    fn should_refuse_what_is_not_the_address_of_a_service() {
        assert_eq!(refused(""), AddressError::Empty);
        assert_eq!(refused("   "), AddressError::Empty);
        assert_eq!(refused("decisions.example.org"), AddressError::Scheme);
        assert_eq!(refused("ftp://host"), AddressError::Scheme);
        assert_eq!(
            refused("https://decisions.example.org/api/v1"),
            AddressError::Path
        );
        assert_eq!(
            refused("https://decisions.example.org/?a=1"),
            AddressError::Path
        );
        assert_eq!(
            refused("https://decisions.example.org/#x"),
            AddressError::Path
        );
        assert_eq!(
            refused("https://user:pw@decisions.example.org"),
            AddressError::Credentials
        );
        assert_eq!(refused("https://"), AddressError::NotAnAddress);
        assert_eq!(
            AddressError::HttpNotAllowed.to_string(),
            "Use https:// for this address. http:// is allowed only for this computer, .local names and Tailscale."
        );
    }
}
