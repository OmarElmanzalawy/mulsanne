//! The engineer page itself: `engineer.html` and its scripts, styles and
//! fonts, from the frontend build in `../dist` (`pnpm build`).
//!
//! These need no token. They are the same for everyone, and the share link
//! keeps the token after `#`, which browsers never send to a server (so it
//! stays out of logs on the way). The page reads it and passes it to `/ws`
//! and `/api`, which check it.

use axum::http::{header, StatusCode, Uri};
use axum::response::{IntoResponse, Response};

/// Release builds carry these files inside the app; debug builds read them
/// from `../dist` on each request, so a `pnpm build` shows up on reload.
#[derive(rust_embed::Embed)]
#[folder = "../dist/"]
#[allow_missing = true]
struct Dist;

pub(super) const PAGE: &str = "engineer.html";

pub(super) async fn serve(uri: Uri) -> Response {
    let path = match uri.path().trim_start_matches('/') {
        "" => PAGE,
        p => p,
    };
    // The build also holds the app's own windows (index.html); viewers only get their page.
    if path.contains("..") || path.contains('\\') || (path.ends_with(".html") && path != PAGE) {
        return not_found();
    }
    match Dist::get(path) {
        Some(file) => {
            // Built files have a content hash in their name, so they never change.
            let cache = if path.starts_with("assets/") { "public, max-age=31536000, immutable" } else { "no-cache" };
            let headers = [
                (header::CONTENT_TYPE, file.metadata.mimetype().to_string()),
                (header::CACHE_CONTROL, cache.to_string()),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
                (header::REFERRER_POLICY, "no-referrer".to_string()),
            ];
            (headers, file.data).into_response()
        }
        None if path == PAGE => {
            (StatusCode::NOT_FOUND, "The engineer page hasn't been built yet. Run `pnpm build`, then reload.").into_response()
        }
        None => not_found(),
    }
}

fn not_found() -> Response {
    (StatusCode::NOT_FOUND, "Not found.").into_response()
}

/// Whether the page is in this build (it isn't until `pnpm build` has run).
#[cfg(test)]
pub(super) fn built() -> bool {
    Dist::get(PAGE).is_some()
}
