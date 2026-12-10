//! The engineer dashboard's web server. It listens on one local address and
//! answers only requests that carry the share's token as `?t=<token>`.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

/// How long a stop waits for open requests to finish before cutting them off.
const STOP_GRACE: Duration = Duration::from_secs(2);

/// What every request handler can see.
#[derive(Clone)]
pub(crate) struct Ctx {
    token: Arc<str>,
}

impl Ctx {
    pub(crate) fn new(token: &str) -> Self {
        Self { token: token.into() }
    }
}

pub(crate) fn router(ctx: Ctx) -> Router {
    Router::new()
        .route("/health", get(health))
        // Applies to every path, unknown ones included, so nothing answers without the token.
        .layer(middleware::from_fn_with_state(ctx.clone(), require_token))
        .with_state(ctx)
}

async fn health() -> &'static str {
    "ok"
}

async fn require_token(State(ctx): State<Ctx>, req: Request, next: Next) -> Response {
    match token_in(req.uri().query()) {
        Some(t) if same(t.as_bytes(), ctx.token.as_bytes()) => next.run(req).await,
        _ => (StatusCode::UNAUTHORIZED, "This link is missing its token, or the share has ended.").into_response(),
    }
}

/// The `t` parameter of a query string. Tokens are URL-safe, so no decoding is needed.
fn token_in(query: Option<&str>) -> Option<&str> {
    query?.split('&').find_map(|pair| pair.strip_prefix("t="))
}

/// Compares in the same time whatever the first difference, so the token
/// can't be guessed one character at a time from response timings.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// A running server.
pub(crate) struct Server {
    pub addr: SocketAddr,
    shutdown: oneshot::Sender<()>,
    task: JoinHandle<()>,
}

/// Starts serving on `addr` (port 0 picks a free port).
pub(crate) async fn serve(addr: SocketAddr, ctx: Ctx) -> std::io::Result<Server> {
    let listener = TcpListener::bind(addr).await?;
    let addr = listener.local_addr()?;
    let (shutdown, stopped) = oneshot::channel::<()>();
    let app = router(ctx);
    let task = tokio::spawn(async move {
        let stopped = async {
            let _ = stopped.await;
        };
        if let Err(e) = axum::serve(listener, app).with_graceful_shutdown(stopped).await {
            eprintln!("engineer server: {e}");
        }
    });
    Ok(Server { addr, shutdown, task })
}

impl Server {
    /// Stops listening; returns once the port is free again.
    pub(crate) async fn stop(self) {
        let _ = self.shutdown.send(());
        let mut task = self.task;
        if tokio::time::timeout(STOP_GRACE, &mut task).await.is_err() {
            task.abort();
            let _ = task.await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_token_among_other_parameters() {
        assert_eq!(token_in(Some("t=abc")), Some("abc"));
        assert_eq!(token_in(Some("x=1&t=abc&y=2")), Some("abc"));
        assert_eq!(token_in(Some("tt=abc")), None);
        assert_eq!(token_in(Some("")), None);
        assert_eq!(token_in(None), None);
    }

    #[test]
    fn compares_tokens_exactly() {
        assert!(same(b"abc", b"abc"));
        assert!(!same(b"abc", b"abd"));
        assert!(!same(b"abc", b"ab"));
        assert!(!same(b"", b"abc"));
    }
}
