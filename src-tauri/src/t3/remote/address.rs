//! The address of T3 Code on another computer: checked and put in one form.
//! Pure.
//!
//! The form is `scheme://host[:port]`, lower-case host, no path, no trailing
//! slash. A trailing `/mcp` (the MCP endpoint, which is what an agent is
//! usually given) is dropped. `https://` works for any host. `http://` sends
//! the sign-in in the clear, so it is allowed only where that stays on this
//! computer or a network the user controls: loopback, the private LAN
//! ranges, Tailscale's 100.64/10 and `*.local` names.

use std::net::{IpAddr, Ipv4Addr};

use url::{Host, Url};

use crate::error::{AppError, AppResult};

/// A checked T3 Code address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteUrl {
    origin: String,
    host: String,
}

const MSG_EMPTY: &str = "Enter the address of T3 Code on the other computer.";
const MSG_SCHEME: &str =
    "Start the address with https:// (or http:// on your local network or Tailscale).";
const MSG_NOT_URL: &str = "That is not a web address. Use one like https://my-mac.example.ts.net.";
const MSG_PATH: &str = "Use the address of T3 Code itself, without a path after the name.";
const MSG_HTTP: &str = "Use https:// for this address. http:// is allowed only for this computer, your local network, Tailscale and .local names.";
const MSG_CREDENTIALS: &str = "Leave the user name and password out of the address.";

impl RemoteUrl {
    /// Checks and normalises what the user typed (or what the config holds).
    pub fn parse(input: &str) -> AppResult<Self> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Err(invalid(MSG_EMPTY));
        }
        let lower = trimmed.to_ascii_lowercase();
        if !(lower.starts_with("https://") || lower.starts_with("http://")) {
            return Err(invalid(MSG_SCHEME));
        }
        let url = Url::parse(trimmed).map_err(|_| invalid(MSG_NOT_URL))?;
        if !url.username().is_empty() || url.password().is_some() {
            return Err(invalid(MSG_CREDENTIALS));
        }
        if url.query().is_some() || url.fragment().is_some() {
            return Err(invalid(MSG_PATH));
        }
        let path = url.path().trim_end_matches('/');
        let path = path.strip_suffix("/mcp").unwrap_or(path);
        if !path.trim_end_matches('/').is_empty() {
            return Err(invalid(MSG_PATH));
        }
        let host = url.host().ok_or_else(|| invalid(MSG_NOT_URL))?;
        if url.scheme() == "http" && !http_allowed(&host) {
            return Err(invalid(MSG_HTTP));
        }
        // `url` already lower-cases names and drops a default port.
        let host_str = url.host_str().ok_or_else(|| invalid(MSG_NOT_URL))?;
        let host = host_str.to_ascii_lowercase();
        let origin = match url.port() {
            Some(port) => format!("{}://{host}:{port}", url.scheme()),
            None => format!("{}://{host}", url.scheme()),
        };
        Ok(Self { origin, host })
    }

    /// `scheme://host[:port]`, the form kept in the config.
    pub fn as_str(&self) -> &str {
        &self.origin
    }

    /// The host as it appears in the address (IPv6 in brackets).
    pub fn host(&self) -> &str {
        &self.host
    }

    /// `path` (starting with `/`) on this address.
    pub fn join(&self, path: &str) -> String {
        format!("{}{path}", self.origin)
    }

    /// The MCP endpoint.
    pub fn mcp_endpoint(&self) -> String {
        self.join("/mcp")
    }

    /// Whether `other` (an absolute URL) names the same host, ignoring
    /// scheme and port: a server behind a proxy may not know how it is
    /// reached from outside.
    pub fn same_host(&self, other: &str) -> bool {
        Url::parse(other)
            .ok()
            .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
            .is_some_and(|h| h == self.host)
    }

    /// `path` of `advertised` on this address, when `advertised` is on the
    /// same host. A server that sends the sign-in to another host is not
    /// followed.
    pub fn rebase(&self, advertised: &str) -> Option<String> {
        if !self.same_host(advertised) {
            return None;
        }
        let url = Url::parse(advertised).ok()?;
        Some(self.join(url.path()))
    }
}

impl std::fmt::Display for RemoteUrl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.origin)
    }
}

fn invalid(message: &str) -> AppError {
    AppError::InvalidInput(message.to_owned())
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

fn ipv4_allowed(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    ip.is_loopback()
        || a == 10
        || (a == 172 && (16..=31).contains(&b))
        || (a == 192 && b == 168)
        || (a == 100 && (64..=127).contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    fn norm(input: &str) -> String {
        RemoteUrl::parse(input)
            .unwrap_or_else(|e| panic!("{input}: {e}"))
            .as_str()
            .to_owned()
    }

    fn refused(input: &str) -> String {
        match RemoteUrl::parse(input) {
            Ok(u) => panic!("{input} was accepted as {u}"),
            Err(e) => e.to_string(),
        }
    }

    #[test]
    fn normalises_case_slashes_and_mcp() {
        assert_eq!(
            norm("  https://Mac-Studio.Example.TS.net/  "),
            "https://mac-studio.example.ts.net"
        );
        assert_eq!(
            norm("https://host.example.com/mcp"),
            "https://host.example.com"
        );
        assert_eq!(
            norm("https://host.example.com/mcp/"),
            "https://host.example.com"
        );
        assert_eq!(
            norm("https://host.example.com:8443"),
            "https://host.example.com:8443"
        );
        assert_eq!(
            norm("https://host.example.com:443/"),
            "https://host.example.com"
        );
        assert_eq!(norm("HTTP://127.0.0.1:3773/mcp"), "http://127.0.0.1:3773");
        assert_eq!(norm("http://[::1]:3773"), "http://[::1]:3773");
    }

    #[test]
    fn https_is_allowed_anywhere() {
        assert_eq!(norm("https://8.8.8.8"), "https://8.8.8.8");
        assert_eq!(norm("https://t3.example.org"), "https://t3.example.org");
    }

    #[test]
    fn http_only_on_loopback_lan_tailscale_and_local_names() {
        for ok in [
            "http://localhost:3773",
            "http://127.0.0.1:3773",
            "http://10.1.2.3:3773",
            "http://172.16.0.1",
            "http://172.31.255.255",
            "http://192.168.1.20:3773",
            "http://100.64.0.1",
            "http://100.127.255.254:3773",
            "http://mac-studio.local:3773",
            "http://[::1]",
        ] {
            RemoteUrl::parse(ok).unwrap_or_else(|e| panic!("{ok}: {e}"));
        }
        for bad in [
            "http://172.32.0.1",
            "http://172.15.0.1",
            "http://100.128.0.1",
            "http://100.63.0.1",
            "http://8.8.8.8",
            "http://mac-studio.example.ts.net",
            "http://example.com",
            "http://local",
            "http://[2001:db8::1]",
        ] {
            assert_eq!(refused(bad), MSG_HTTP, "{bad}");
        }
    }

    #[test]
    fn refuses_what_is_not_a_t3_address() {
        assert_eq!(refused(""), MSG_EMPTY);
        assert_eq!(refused("   "), MSG_EMPTY);
        assert_eq!(refused("mac-studio.example.ts.net"), MSG_SCHEME);
        assert_eq!(refused("ftp://host"), MSG_SCHEME);
        assert_eq!(refused("https://host.example.com/some/path"), MSG_PATH);
        assert_eq!(refused("https://host.example.com/?a=1"), MSG_PATH);
        assert_eq!(refused("https://host.example.com/#x"), MSG_PATH);
        assert_eq!(refused("https://user:pw@host.example.com"), MSG_CREDENTIALS);
        assert_eq!(refused("https://"), MSG_NOT_URL);
    }

    #[test]
    fn rebases_only_same_host_urls() {
        let url = RemoteUrl::parse("https://studio.example.ts.net").unwrap();
        assert_eq!(
            url.rebase("http://STUDIO.example.ts.net/oauth/mcp/token")
                .as_deref(),
            Some("https://studio.example.ts.net/oauth/mcp/token")
        );
        assert_eq!(url.rebase("https://evil.example.com/oauth/mcp/token"), None);
        assert_eq!(url.rebase("not a url"), None);
        assert_eq!(url.mcp_endpoint(), "https://studio.example.ts.net/mcp");
        assert_eq!(url.host(), "studio.example.ts.net");
    }
}
