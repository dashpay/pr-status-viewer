//! The one-shot web page on `127.0.0.1` that T3 Code sends the browser back
//! to after the user decides. It waits for the answer that carries the
//! expected `state`, shows a short page saying the tab can be closed, and
//! hands back the code. Anything else (a favicon request, an old tab) is
//! answered and ignored.
//!
//! Where it listens and what it says belong to the server signing in
//! ([`Provider`]): [`T3_CODE`] for T3 Code on another computer, and the
//! Google sign-in (`crate::google`) has its own.

use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use crate::error::{AppError, AppResult};

/// The redirect path.
pub const CALLBACK_PATH: &str = "/callback";
/// A browser that connects must send its request within this.
const HEAD_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_HEAD: usize = 16 * 1024;

pub const MSG_DENIED: &str = "PR Status was not approved in T3 Code.";
const MSG_OTHER_SERVER: &str =
    "The answer came from a different server than the one you entered, so PR Status stopped.";

const PAGE_DONE: &str =
    "PR Status has T3 Code's answer. You can close this tab and go back to PR Status.";
const PAGE_STALE: &str = "This page belongs to an older sign-in. You can close this tab.";

/// Where the listener answers and what it says, for one server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Provider {
    /// The redirect's path. Empty: the redirect is the bare origin
    /// (`http://127.0.0.1:<port>`), and the browser comes back to `/`.
    pub path: &'static str,
    /// Said when the user refused.
    pub denied: &'static str,
    /// Said when the server stopped the sign-in for another reason.
    pub stopped: &'static str,
    /// Said when the answer names another issuer.
    pub other_server: &'static str,
    /// The page shown once the answer is in.
    pub done: &'static str,
}

impl Provider {
    fn is_callback(&self, path: &str) -> bool {
        path == self.path || (self.path.is_empty() && path == "/")
    }
}

/// T3 Code on another computer.
pub const T3_CODE: Provider = Provider {
    path: CALLBACK_PATH,
    denied: MSG_DENIED,
    stopped: "T3 Code stopped the sign-in. Connect again to retry.",
    other_server: MSG_OTHER_SERVER,
    done: PAGE_DONE,
};

/// What one request to the listener means.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Not the callback (another path, not a GET).
    NotOurs,
    /// The callback, but for another sign-in.
    Stale,
    /// The user's decision came back with a code.
    Code(String),
    /// The sign-in cannot go on; the sentence says why.
    Refused(String),
}

/// Judges the head of one HTTP request for T3 Code. Pure.
pub fn judge(head: &str, expected_state: &str, issuer: &str) -> Verdict {
    judge_for(&T3_CODE, head, expected_state, issuer)
}

/// Judges the head of one HTTP request for `provider`. Pure.
pub fn judge_for(provider: &Provider, head: &str, expected_state: &str, issuer: &str) -> Verdict {
    let Some(line) = head.lines().next() else {
        return Verdict::NotOurs;
    };
    let mut parts = line.split_whitespace();
    let (Some("GET"), Some(target)) = (parts.next(), parts.next()) else {
        return Verdict::NotOurs;
    };
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if !provider.is_callback(path) {
        return Verdict::NotOurs;
    }
    let mut state = None;
    let mut code = None;
    let mut error = None;
    let mut iss = None;
    for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
        match key.as_ref() {
            "state" => state = Some(value.into_owned()),
            "code" => code = Some(value.into_owned()),
            "error" => error = Some(value.into_owned()),
            "iss" => iss = Some(value.into_owned()),
            _ => {}
        }
    }
    if state.as_deref() != Some(expected_state) {
        return Verdict::Stale;
    }
    if let Some(iss) = iss
        && iss.trim_end_matches('/') != issuer.trim_end_matches('/')
    {
        return Verdict::Refused(provider.other_server.into());
    }
    if let Some(error) = error {
        return Verdict::Refused(if error == "access_denied" {
            provider.denied.into()
        } else {
            provider.stopped.into()
        });
    }
    match code.filter(|c| !c.is_empty()) {
        Some(code) => Verdict::Code(code),
        None => Verdict::Stale,
    }
}

/// A listener on a free loopback port.
pub struct Callback {
    listener: TcpListener,
    port: u16,
    provider: Provider,
}

impl Callback {
    /// A listener for T3 Code.
    pub async fn bind() -> AppResult<Self> {
        Self::bind_for(T3_CODE).await
    }

    /// A listener for `provider`.
    pub async fn bind_for(provider: Provider) -> AppResult<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .map_err(|e| AppError::Other(format!("Could not wait for the sign-in: {e}")))?;
        let port = listener
            .local_addr()
            .map_err(|e| AppError::Other(format!("Could not wait for the sign-in: {e}")))?
            .port();
        Ok(Self {
            listener,
            port,
            provider,
        })
    }

    /// Where the server sends the browser back to.
    pub fn redirect_uri(&self) -> String {
        format!("http://127.0.0.1:{}{}", self.port, self.provider.path)
    }

    /// Waits for the answer with `expected_state` and returns its code.
    /// Runs until it comes, or until the caller stops waiting.
    pub async fn wait(self, expected_state: &str, issuer: &str) -> AppResult<String> {
        loop {
            let Ok((mut stream, _)) = self.listener.accept().await else {
                continue;
            };
            let head = match tokio::time::timeout(HEAD_TIMEOUT, read_head(&mut stream)).await {
                Ok(Some(head)) => head,
                _ => continue,
            };
            match judge_for(&self.provider, &head, expected_state, issuer) {
                Verdict::NotOurs => respond(&mut stream, 404, "Not found", "Nothing here.").await,
                Verdict::Stale => respond(&mut stream, 400, "PR Status", PAGE_STALE).await,
                Verdict::Code(code) => {
                    respond(&mut stream, 200, "PR Status", self.provider.done).await;
                    return Ok(code);
                }
                Verdict::Refused(why) => {
                    let page = format!("{why} You can close this tab.");
                    respond(&mut stream, 200, "PR Status", &page).await;
                    return Err(AppError::InvalidInput(why));
                }
            }
        }
    }
}

/// The request line and headers, or `None` when the browser sent nothing
/// usable.
async fn read_head(stream: &mut TcpStream) -> Option<String> {
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    loop {
        let n = stream.read(&mut chunk).await.ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.windows(4).any(|w| w == b"\r\n\r\n") || buf.len() >= MAX_HEAD {
            break;
        }
    }
    String::from_utf8(buf).ok().filter(|s| !s.is_empty())
}

async fn respond(stream: &mut TcpStream, status: u16, title: &str, text: &str) {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        _ => "Not Found",
    };
    let body = page(title, text);
    let response = format!(
        "HTTP/1.1 {status} {reason}\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\ncache-control: no-store\r\ncontent-security-policy: default-src 'none'; style-src 'unsafe-inline'\r\nreferrer-policy: no-referrer\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes()).await;
    let _ = stream.shutdown().await;
}

/// A small page in the browser's own colours.
pub fn page(title: &str, text: &str) -> String {
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><meta name=\"color-scheme\" content=\"light dark\"><title>{}</title><style>body{{font-family:system-ui,sans-serif;display:grid;place-items:center;min-height:90vh;margin:0 16px}}p{{max-width:28em;line-height:1.5}}</style></head><body><main><h1>{}</h1><p>{}</p></main></body></html>",
        escape(title),
        escape(title),
        escape(text)
    )
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    const ISSUER: &str = "https://studio.example.ts.net";

    fn get(target: &str) -> String {
        format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
    }

    #[test]
    fn judges_callbacks() {
        assert_eq!(
            judge(&get("/callback?code=abc&state=S"), "S", ISSUER),
            Verdict::Code("abc".into())
        );
        assert_eq!(
            judge(
                &get("/callback?code=a%2Bb&state=S&iss=https%3A%2F%2Fstudio.example.ts.net"),
                "S",
                ISSUER
            ),
            Verdict::Code("a+b".into())
        );
        assert_eq!(
            judge(&get("/callback?code=abc&state=OTHER"), "S", ISSUER),
            Verdict::Stale
        );
        assert_eq!(
            judge(&get("/callback?code=abc"), "S", ISSUER),
            Verdict::Stale
        );
        assert_eq!(
            judge(&get("/callback?state=S"), "S", ISSUER),
            Verdict::Stale
        );
        assert_eq!(judge(&get("/favicon.ico"), "S", ISSUER), Verdict::NotOurs);
        assert_eq!(
            judge("POST /callback HTTP/1.1\r\n\r\n", "S", ISSUER),
            Verdict::NotOurs
        );
        assert_eq!(judge("", "S", ISSUER), Verdict::NotOurs);
        assert_eq!(
            judge(&get("/callback?error=access_denied&state=S"), "S", ISSUER),
            Verdict::Refused(MSG_DENIED.into())
        );
        // An error for another sign-in is not acted on.
        assert_eq!(
            judge(&get("/callback?error=access_denied&state=X"), "S", ISSUER),
            Verdict::Stale
        );
        assert_eq!(
            judge(
                &get("/callback?code=abc&state=S&iss=https%3A%2F%2Fevil.example.com"),
                "S",
                ISSUER
            ),
            Verdict::Refused(MSG_OTHER_SERVER.into())
        );
    }

    #[test]
    fn pages_escape_text() {
        let html = page("PR Status", "<b>&");
        assert!(html.contains("&lt;b&gt;&amp;"));
        assert!(!html.contains("<b>&"));
    }

    async fn browser(port: u16, target: &str) -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        s.write_all(get(target).as_bytes()).await.unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).await.unwrap();
        out
    }

    #[tokio::test]
    async fn the_listener_ignores_strays_and_returns_the_code() {
        let callback = Callback::bind().await.unwrap();
        let uri = callback.redirect_uri();
        assert!(
            uri.starts_with("http://127.0.0.1:") && uri.ends_with("/callback"),
            "{uri}"
        );
        let port = callback.port;
        let waiting = tokio::spawn(async move { callback.wait("S", ISSUER).await });
        let stray = browser(port, "/favicon.ico").await;
        assert!(stray.starts_with("HTTP/1.1 404"));
        let stale = browser(port, "/callback?code=old&state=OLD").await;
        assert!(stale.starts_with("HTTP/1.1 400"));
        assert!(stale.contains("older sign-in"));
        let done = browser(port, "/callback?code=the-code&state=S").await;
        assert!(done.starts_with("HTTP/1.1 200"));
        assert!(done.contains("You can close this tab"));
        assert!(!done.contains("the-code"));
        assert_eq!(waiting.await.unwrap().unwrap(), "the-code");
    }

    const ROOT: Provider = Provider {
        path: "",
        denied: "Not approved at the root.",
        stopped: "Stopped at the root.",
        other_server: "Another server at the root.",
        done: "Done at the root.",
    };

    #[test]
    fn a_provider_without_a_path_answers_at_the_root_with_its_own_words() {
        assert_eq!(
            judge_for(&ROOT, &get("/?code=abc&state=S&scope=x"), "S", ISSUER),
            Verdict::Code("abc".into())
        );
        assert_eq!(
            judge_for(&ROOT, &get("/callback?code=abc&state=S"), "S", ISSUER),
            Verdict::NotOurs
        );
        assert_eq!(
            judge_for(&ROOT, &get("/favicon.ico"), "S", ISSUER),
            Verdict::NotOurs
        );
        assert_eq!(
            judge_for(&ROOT, &get("/?error=access_denied&state=S"), "S", ISSUER),
            Verdict::Refused(ROOT.denied.into())
        );
        assert_eq!(
            judge_for(&ROOT, &get("/?error=server_error&state=S"), "S", ISSUER),
            Verdict::Refused(ROOT.stopped.into())
        );
        assert_eq!(
            judge_for(
                &ROOT,
                &get("/?code=abc&state=S&iss=https%3A%2F%2Fevil.example.com"),
                "S",
                ISSUER
            ),
            Verdict::Refused(ROOT.other_server.into())
        );
        // T3 Code's own words are unchanged.
        assert_eq!(
            judge(&get("/callback?error=server_error&state=S"), "S", ISSUER),
            Verdict::Refused("T3 Code stopped the sign-in. Connect again to retry.".into())
        );
    }

    #[tokio::test]
    async fn a_root_listener_has_a_bare_redirect_and_shows_its_own_page() {
        let callback = Callback::bind_for(ROOT).await.unwrap();
        let uri = callback.redirect_uri();
        assert_eq!(uri, format!("http://127.0.0.1:{}", callback.port));
        let port = callback.port;
        let waiting = tokio::spawn(async move { callback.wait("S", ISSUER).await });
        let done = browser(port, "/?code=the-code&state=S").await;
        assert!(done.starts_with("HTTP/1.1 200"));
        assert!(done.contains("Done at the root."));
        assert_eq!(waiting.await.unwrap().unwrap(), "the-code");
    }

    #[tokio::test]
    async fn a_denial_ends_the_wait_with_a_plain_sentence() {
        let callback = Callback::bind().await.unwrap();
        let port = callback.port;
        let waiting = tokio::spawn(async move { callback.wait("S", ISSUER).await });
        let page = browser(port, "/callback?error=access_denied&state=S").await;
        assert!(page.contains("You can close this tab"));
        assert_eq!(waiting.await.unwrap().unwrap_err().to_string(), MSG_DENIED);
    }
}
