//! The web page, when there is one: static files served at `/`.

use std::path::PathBuf;

use axum::Router;
use axum::http::{HeaderValue, header};
use tower_http::services::{ServeDir, ServeFile};
use tower_http::set_header::SetResponseHeaderLayer;

/// The page's security policy. It loads nothing from anywhere else, runs
/// no inline script, talks only to this service, and cannot be framed.
/// Avatars come from GitHub's image host.
const PAGE_CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
img-src 'self' data: https://avatars.githubusercontent.com; font-src 'self'; connect-src 'self'; \
manifest-src 'self'; base-uri 'none'; object-src 'none'; form-action 'none'; frame-ancestors 'none'";

/// The page's files from `dir`, with its security headers. A path that is
/// no file gets `index.html`, so that the page's own routes can be opened
/// directly. Paths cannot leave `dir`, and nothing under `/api` or `/auth`
/// ever reaches here.
pub fn site(dir: PathBuf) -> Router {
    let index = ServeFile::new(dir.join("index.html"));
    Router::new()
        .fallback_service(
            ServeDir::new(dir)
                .append_index_html_on_directories(true)
                .fallback(index),
        )
        .layer(SetResponseHeaderLayer::overriding(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(PAGE_CSP),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::REFERRER_POLICY,
            HeaderValue::from_static("no-referrer"),
        ))
}
