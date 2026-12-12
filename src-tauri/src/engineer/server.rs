//! The engineer dashboard's web server. It listens on one local address and
//! answers only requests that carry the share's token as `?t=<token>`.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::MissedTickBehavior;

use super::stream::{self, Cursor};
use crate::db::Db;
use crate::engine::Shared;

/// How long a stop waits for open requests to finish before cutting them off.
const STOP_GRACE: Duration = Duration::from_secs(2);
/// Close code a viewer gets when the share stops (4000–4999 are free for apps to use).
pub(crate) const CLOSE_SHARE_ENDED: u16 = 4000;
/// Close code a viewer gets when the dashboard already has `MAX_VIEWERS`.
pub(crate) const CLOSE_FULL: u16 = 4001;
/// Most people watching at once. It keeps the upload from the driver's PC
/// small (each viewer is about 60 KB/s) and limits what a leaked link can do.
pub(crate) const MAX_VIEWERS: usize = 5;

/// What every request handler can see.
#[derive(Clone)]
pub(super) struct Ctx {
    token: Arc<str>,
    pub(super) shared: Arc<Shared>,
    pub(super) db: Arc<Db>,
    /// Turns true when the share stops; open streams watch it.
    stopping: watch::Receiver<bool>,
    /// Open live streams, i.e. people watching.
    viewers: Arc<AtomicUsize>,
}

/// Counts one viewer for as long as it lives, however the stream ends.
struct Watching(Arc<AtomicUsize>);

impl Watching {
    /// Takes one of `max` places, or `None` when all are taken. Checking and
    /// taking happen as one step, so two people can't get the last place.
    fn join(viewers: &Arc<AtomicUsize>, max: usize) -> Option<Self> {
        viewers.try_update(Ordering::AcqRel, Ordering::Acquire, |n| (n < max).then_some(n + 1)).ok()?;
        crate::perf::STREAM.joined();
        Some(Watching(viewers.clone()))
    }
}

impl Drop for Watching {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
        crate::perf::STREAM.left();
    }
}

fn router(ctx: Ctx) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/ws", get(ws))
        // A debug view of the raw stream.
        .route("/raw", get(|| async { Html(RAW_PAGE) }))
        .merge(super::api::routes())
        // Everything above is data and needs the token.
        .route_layer(middleware::from_fn_with_state(ctx.clone(), require_token))
        // Anything else is the page and its files, which don't (see page.rs).
        .fallback(super::page::serve)
        .with_state(ctx)
}

async fn health() -> &'static str {
    "ok"
}

async fn ws(State(ctx): State<Ctx>, upgrade: WebSocketUpgrade) -> Response {
    upgrade.on_upgrade(move |mut socket| async move {
        let Some(_watching) = Watching::join(&ctx.viewers, MAX_VIEWERS) else {
            close(&mut socket, CLOSE_FULL, &format!("This dashboard already has {MAX_VIEWERS} viewers.")).await;
            return;
        };
        stream_to(socket, ctx.shared, ctx.stopping).await
    })
}

/// How long to wait for a viewer to answer a close.
const CLOSE_WAIT: Duration = Duration::from_secs(2);

/// Closes a viewer's stream with `code` and waits for their browser to
/// answer. Hanging up at once can lose the close on the way through
/// Cloudflare, and the page would then see a dropped connection instead.
async fn close(socket: &mut WebSocket, code: u16, reason: &str) {
    let frame = CloseFrame { code, reason: reason.into() };
    if socket.send(Message::Close(Some(frame))).await.is_err() {
        return;
    }
    let answered = async {
        while let Some(Ok(msg)) = socket.recv().await {
            if matches!(msg, Message::Close(_)) {
                break;
            }
        }
    };
    let _ = tokio::time::timeout(CLOSE_WAIT, answered).await;
}

/// Sends one viewer fast and slow messages until they leave or the share stops.
async fn stream_to(mut socket: WebSocket, shared: Arc<Shared>, mut stopping: watch::Receiver<bool>) {
    let mut fast = tokio::time::interval(Duration::from_secs(1) / stream::FAST_HZ);
    let mut slow = tokio::time::interval(Duration::from_secs(1) / stream::SLOW_HZ);
    fast.set_missed_tick_behavior(MissedTickBehavior::Skip);
    slow.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut cursor = Cursor::default();
    let mut last_fast = None;
    loop {
        // `biased` checks the arms in order, so a new viewer gets the field before the car.
        let msg = tokio::select! {
            biased;
            // An open stream outlives the server that accepted it, so it watches for the stop itself.
            _ = stopping.changed() => {
                close(&mut socket, CLOSE_SHARE_ENDED, "The share has ended.").await;
                return;
            }
            _ = slow.tick() => timed(|| Some(slow_message(&shared, &mut cursor))),
            _ = fast.tick() => timed(|| fast_message(&shared, &mut last_fast)),
            incoming = socket.recv() => match incoming {
                // The page sends nothing; anything else means it left.
                Some(Ok(Message::Ping(_) | Message::Pong(_) | Message::Text(_) | Message::Binary(_))) => None,
                _ => return,
            },
        };
        if let Some(text) = msg {
            if socket.send(Message::Text(text.into())).await.is_err() {
                return;
            }
        }
    }
}

/// Builds a message, counting its time and size for the performance log.
fn timed(build: impl FnOnce() -> Option<String>) -> Option<String> {
    let start = Instant::now();
    let msg = build();
    if let Some(text) = &msg {
        crate::perf::STREAM.message(start.elapsed(), text.len());
    }
    msg
}

fn slow_message(shared: &Shared, cursor: &mut Cursor) -> String {
    let snap = shared.latest.read().unwrap_or_else(|e| e.into_inner());
    let sectors = shared.sectors.read().unwrap_or_else(|e| e.into_inner());
    stream::slow(&snap, &sectors, cursor).to_string()
}

/// `None` when the game hasn't produced a new frame since the last one sent (paused or closed).
fn fast_message(shared: &Shared, last: &mut Option<u64>) -> Option<String> {
    let snap = shared.latest.read().unwrap_or_else(|e| e.into_inner());
    if *last == Some(snap.frame) {
        return None;
    }
    *last = Some(snap.frame);
    Some(stream::fast(&snap).to_string())
}

/// Shows the raw stream, for checking it by eye.
const RAW_PAGE: &str = r#"<!doctype html>
<meta charset="utf-8">
<title>Mulsanne engineer stream</title>
<style>
  body { font: 13px/1.4 ui-monospace, Consolas, monospace; background: #111; color: #ddd; margin: 16px; }
  h2 { font-size: 14px; margin: 16px 0 4px; color: #9cf; }
  pre { background: #1b1b1f; padding: 8px; max-height: 40vh; overflow: auto; white-space: pre-wrap; }
  #status { color: #fc6; }
  a { color: #9cf; margin-right: 16px; }
</style>
<div id="status">connecting…</div>
<h2>History</h2><div id="links"></div>
<h2>Counts</h2><pre id="counts"></pre>
<h2>Latest fast message</h2><pre id="fast"></pre>
<h2>Latest slow message (first 2 vehicles, first 3 sector cars)</h2><pre id="slow"></pre>
<h2>Completed laps received (newest first)</h2><pre id="rows"></pre>
<script>
  const t = new URLSearchParams(location.search).get("t") || "";
  for (const path of ["/api/sectors", "/api/track-map", "/api/laps"]) {
    const a = document.createElement("a");
    a.href = `${path}?t=${encodeURIComponent(t)}`;
    a.textContent = path;
    document.getElementById("links").append(a);
  }
  const ws = new WebSocket(`ws://${location.host}/ws?t=${encodeURIComponent(t)}`);
  const n = { fast: 0, slow: 0 }, last = { fast: 0, slow: 0 }, start = Date.now();
  let rows = [];
  const $ = (id) => document.getElementById(id);
  // Lists of cars and laps arrive as { fields, rows }.
  const untable = (t) => t.rows.map((r) => Object.fromEntries(t.fields.map((f, i) => [f, r[i]])));
  ws.onopen = () => $("status").textContent = "live";
  ws.onclose = () => $("status").textContent = "closed (wrong token, or the server stopped)";
  ws.onmessage = (e) => {
    const m = JSON.parse(e.data);
    n[m.type]++; last[m.type] = e.data.length;
    if (m.type === "fast") $("fast").textContent = JSON.stringify(m, null, 1);
    else {
      if (m.sectors.reset) rows = [];
      rows.push(...untable(m.sectors.laps));
      const sectors = { ...m.sectors, laps: `${m.sectors.laps.rows.length} new`, cars: untable(m.sectors.cars).slice(0, 3) };
      const shown = { ...m, vehicles: untable(m.vehicles).slice(0, 2), sectors };
      $("slow").textContent = JSON.stringify(shown, null, 1);
      $("rows").textContent = rows.length + " laps\n" + rows.slice(-15).reverse().map(r => JSON.stringify(r)).join("\n");
    }
    const s = (Date.now() - start) / 1000;
    $("counts").textContent =
      `fast: ${n.fast} (${(n.fast / s).toFixed(1)}/s, last ${last.fast} bytes)\n` +
      `slow: ${n.slow} (${(n.slow / s).toFixed(1)}/s, last ${last.slow} bytes)`;
  };
</script>
"#;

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
    viewers: Arc<AtomicUsize>,
    shutdown: watch::Sender<bool>,
    task: JoinHandle<()>,
}

/// Starts serving `shared` and `db` on `addr` (port 0 picks a free port) to requests carrying `token`.
pub(crate) async fn serve(addr: SocketAddr, token: &str, shared: Arc<Shared>, db: Arc<Db>) -> std::io::Result<Server> {
    let listener = TcpListener::bind(addr).await?;
    let addr = listener.local_addr()?;
    let (shutdown, stopping) = watch::channel(false);
    let viewers = Arc::new(AtomicUsize::new(0));
    let app = router(Ctx { token: token.into(), shared, db, stopping: stopping.clone(), viewers: viewers.clone() });
    let task = tokio::spawn(async move {
        let mut stopping = stopping;
        let stopped = async move {
            let _ = stopping.wait_for(|stop| *stop).await;
        };
        if let Err(e) = axum::serve(listener, app).with_graceful_shutdown(stopped).await {
            eprintln!("engineer server: {e}");
        }
    });
    Ok(Server { addr, viewers, shutdown, task })
}

impl Server {
    /// How many live streams are open right now.
    pub(crate) fn viewers(&self) -> usize {
        self.viewers.load(Ordering::Relaxed)
    }

    /// Stops listening; returns once the port is free again.
    pub(crate) async fn stop(self) {
        let _ = self.shutdown.send(true);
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
