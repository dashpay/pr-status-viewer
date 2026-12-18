//! `GET /api/v1/feed`: the feed, for other tools of the team's.
//!
//! The call is answered like every other (who is calling first, then the
//! query, then the engine), with two things only a reader that polls
//! needs:
//!
//! - An entity tag. A page that says what the reader's copy says has the
//!   same `ETag`, whatever time it was read at, so a reader that sends it
//!   back in `If-None-Match` gets `304 Not Modified` and no body. The tag is
//!   weak (`W/"..."`): two answers with the same tag hold the same records,
//!   and differ in `generatedAt` only. The page is still read in full each
//!   time; the tag spares the transfer, not the work.
//! - Addresses on the web page. When the service knows the origin its page
//!   is opened at (sign-in on), every item names its page there.
//!
//! Nothing else is special: the answer is never stored by a cache
//! (`Cache-Control: no-store` as on every call), and it is pull only.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::DateTime;
use decisions_core::feed::FeedPage;
use decisions_core::port;
use sha2::{Digest, Sha256};

use crate::app::{AppState, refuse};
use crate::routes::answer;

/// Answers `GET /api/v1/feed`.
pub async fn feed(State(state): State<Arc<AppState>>, request: Request) -> Response {
    let held = if_none_match(request.headers());
    let page = match answer::<port::ReadFeed>(&state, request).await {
        Ok(page) => page,
        Err(error) => return refuse(error),
    };
    let page = match state.signin() {
        Some(signin) => page.with_web(&signin.config.origin),
        None => page,
    };
    // Without a tag the page is sent in full, with none: a reader is never
    // told "not modified" on a tag that might not say what changed.
    let Some((tag, value)) = entity_tag(&page)
        .and_then(|tag| HeaderValue::from_str(&tag).ok().map(|value| (tag, value)))
    else {
        return Json(page).into_response();
    };
    let mut response = if held.iter().any(|held| matches(held, &tag)) {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        Json(page).into_response()
    };
    response.headers_mut().insert(header::ETAG, value);
    response
}

/// The weak entity tag of a page: what it says, without when it was read.
/// `None` if the page could not be written, which a page of plain strings
/// and numbers never is.
pub fn entity_tag(page: &FeedPage) -> Option<String> {
    let mut same = page.clone();
    same.generated_at = DateTime::UNIX_EPOCH;
    let bytes = serde_json::to_vec(&same).ok()?;
    let digest = Sha256::digest(&bytes);
    Some(format!("W/\"{}\"", URL_SAFE_NO_PAD.encode(&digest[..18])))
}

/// The tags of `If-None-Match`, from every such header, each as sent.
fn if_none_match(headers: &HeaderMap) -> Vec<String> {
    headers
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(|tag| tag.trim().to_owned())
        .filter(|tag| !tag.is_empty())
        .collect()
}

/// Weak comparison, as `If-None-Match` uses: `*` matches any page, and two
/// tags match when they are the same once a `W/` in front is set aside.
fn matches(held: &str, tag: &str) -> bool {
    let opaque = |text: &str| text.strip_prefix("W/").unwrap_or(text).to_owned();
    held == "*" || opaque(held) == opaque(tag)
}

#[cfg(test)]
mod tests {
    use chrono::{TimeZone, Utc};
    use decisions_core::feed::FEED_VERSION;

    use super::*;

    fn page(at: i64) -> FeedPage {
        FeedPage {
            version: FEED_VERSION,
            generated_at: Utc.timestamp_opt(at, 0).unwrap(),
            items: Vec::new(),
            next_cursor: None,
        }
    }

    #[test]
    fn should_give_two_reads_that_say_the_same_the_same_weak_tag() {
        let tag = entity_tag(&page(1)).unwrap();
        assert_eq!(Some(tag.clone()), entity_tag(&page(2)));
        assert!(tag.starts_with("W/\"") && tag.ends_with('"'), "{tag}");
        assert_eq!(tag.len(), 4 + 24);
        let mut next = page(1);
        next.next_cursor = Some("abc".to_owned());
        assert_ne!(entity_tag(&next), Some(tag));
    }

    #[test]
    fn should_compare_tags_weakly_and_read_every_header() {
        let tag = "W/\"abc\"";
        assert!(matches("W/\"abc\"", tag));
        assert!(matches("\"abc\"", tag));
        assert!(matches("*", tag));
        assert!(!matches("\"abd\"", tag));
        let mut headers = HeaderMap::new();
        headers.append(
            header::IF_NONE_MATCH,
            HeaderValue::from_static("\"x\", W/\"abc\""),
        );
        headers.append(header::IF_NONE_MATCH, HeaderValue::from_static("\"y\""));
        assert_eq!(if_none_match(&headers), vec!["\"x\"", "W/\"abc\"", "\"y\""]);
    }
}
