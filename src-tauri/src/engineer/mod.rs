//! The engineer dashboard: a view-only page for a friend acting as race
//! engineer, served by the app itself.
//!
//! While a share is on, a small web server listens on this PC only
//! (`127.0.0.1`), and every request must carry the share's secret token.
//! Each start makes a new token, so old links stop working. The link reaches
//! the friend through a Cloudflare quick tunnel (`tunnel.rs`). This is
//! separate from the mulsanne.xyz live share in `live_share.rs`.

mod api;
mod page;
mod server;
pub mod stream;
pub mod tunnel;

use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde::Serialize;

use crate::db::Db;
use crate::engine::Shared;

/// The port the server listens on.
pub const PORT: u16 = 7878;
/// Random bytes in a token (32 characters once encoded).
const TOKEN_BYTES: usize = 24;

/// What the companion shows about the running share.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineerStatus {
    pub port: u16,
    pub token: String,
    /// The server's address on this PC, without the token.
    pub local_url: String,
    /// The public tunnel address while there is one, without the token.
    pub public_url: Option<String>,
    /// Whether the public link was seen working from the internet.
    pub link_ready: bool,
    /// People watching right now (open live streams).
    pub viewers: usize,
}

impl EngineerStatus {
    /// The link to send: the public one if the tunnel is up. The token goes
    /// after `#`, which browsers never send to a server, so it stays out of
    /// Cloudflare's and any proxy's logs.
    pub fn link(&self) -> String {
        format!("{}/#t={}", self.public_url.as_deref().unwrap_or(&self.local_url), self.token)
    }

    /// The same page through this PC only, for the driver to look at.
    pub fn local_link(&self) -> String {
        format!("{}/#t={}", self.local_url, self.token)
    }
}

struct Running {
    server: server::Server,
    status: EngineerStatus,
    tunnel: Option<tunnel::Tunnel>,
}

/// After telling viewers the share ended, how long to keep the tunnel open
/// so that message reaches viewers who come through Cloudflare.
const FAREWELL: std::time::Duration = std::time::Duration::from_millis(500);

impl Running {
    async fn stop(self) {
        // The server first: it tells every viewer the share ended…
        self.server.stop().await;
        // …then the tunnel, once that has had time to get through it.
        if let Some(tunnel) = self.tunnel {
            tokio::time::sleep(FAREWELL).await;
            // Ending a process waits for it; keep that off the async threads.
            let _ = tokio::task::spawn_blocking(move || tunnel.stop()).await;
        }
    }
}

/// The running engineer share, if any.
#[derive(Default)]
pub struct EngineerShare {
    // An async lock, held across start and stop, so two of them never overlap.
    running: tokio::sync::Mutex<Option<Running>>,
}

impl EngineerShare {
    /// Starts the server on `port` with a new token, stopping any running one first.
    /// It streams what `shared` holds and reads history from `db`.
    pub async fn start(&self, port: u16, shared: Arc<Shared>, db: Arc<Db>) -> Result<EngineerStatus, String> {
        let mut running = self.running.lock().await;
        if let Some(old) = running.take() {
            old.stop().await;
        }
        let token = new_token()?;
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let server = server::serve(addr, &token, shared, db)
            .await
            .map_err(|e| format!("Couldn't open port {port} for the engineer dashboard: {e}"))?;
        let port = server.addr.port();
        let status = EngineerStatus {
            port,
            token,
            local_url: format!("http://127.0.0.1:{port}"),
            public_url: None,
            link_ready: false,
            viewers: 0,
        };
        *running = Some(Running { server, status: status.clone(), tunnel: None });
        Ok(status)
    }

    /// Starts sharing for real: the server and a tunnel to it. If the tunnel
    /// can't be made, nothing is left running.
    pub async fn start_public(
        &self,
        port: u16,
        shared: Arc<Shared>,
        db: Arc<Db>,
        cloudflared: Option<PathBuf>,
    ) -> Result<EngineerStatus, String> {
        // Look for cloudflared first, so a missing one doesn't start anything.
        let exe = tunnel::find(cloudflared.as_deref())?;
        self.start_public_with(port, shared, db, move |local_url| tunnel::Tunnel::start(&exe, &local_url)).await
    }

    async fn start_public_with(
        &self,
        port: u16,
        shared: Arc<Shared>,
        db: Arc<Db>,
        start: impl FnOnce(String) -> Result<tunnel::Tunnel, String> + Send + 'static,
    ) -> Result<EngineerStatus, String> {
        self.start(port, shared, db).await?;
        match self.open_tunnel_with(start).await {
            Ok(status) => Ok(status),
            Err(e) => {
                self.stop().await;
                Err(e)
            }
        }
    }

    /// Records that the link works, if `token` is still the share's (the
    /// share may have been stopped or restarted while it was checked).
    pub async fn mark_link_ready(&self, token: &str) -> Option<EngineerStatus> {
        let mut running = self.running.lock().await;
        let run = running.as_mut().filter(|r| r.status.token == token && r.status.public_url.is_some())?;
        run.status.link_ready = true;
        Some(run.status.clone())
    }

    /// Opens a Cloudflare tunnel to the running server, so the link works
    /// from anywhere. `cloudflared` is the program's path if the user set
    /// one; otherwise it is looked for. Takes a few seconds.
    pub async fn open_tunnel(&self, cloudflared: Option<PathBuf>) -> Result<EngineerStatus, String> {
        let exe = tunnel::find(cloudflared.as_deref())?;
        self.open_tunnel_with(move |local_url| tunnel::Tunnel::start(&exe, &local_url)).await
    }

    async fn open_tunnel_with(
        &self,
        start: impl FnOnce(String) -> Result<tunnel::Tunnel, String> + Send + 'static,
    ) -> Result<EngineerStatus, String> {
        let mut running = self.running.lock().await;
        let run = running.as_mut().ok_or("The engineer dashboard isn't running.")?;
        if let Some(t) = run.tunnel.as_mut() {
            if t.is_running() {
                return Ok(run.status.clone());
            }
        }
        let local_url = run.status.local_url.clone();
        let tunnel = tokio::task::spawn_blocking(move || start(local_url)).await.map_err(|e| e.to_string())??;
        run.status.public_url = Some(tunnel.url.clone());
        run.tunnel = Some(tunnel);
        Ok(run.status.clone())
    }

    /// Stops the server and the tunnel; the token stops working.
    pub async fn stop(&self) {
        if let Some(run) = self.running.lock().await.take() {
            run.stop().await;
        }
    }

    pub async fn status(&self) -> Option<EngineerStatus> {
        let mut running = self.running.lock().await;
        let run = running.as_mut()?;
        // cloudflared may have ended on its own; then the public link is gone.
        if let Some(t) = run.tunnel.as_mut() {
            if !t.is_running() {
                run.tunnel = None;
                run.status.public_url = None;
                run.status.link_ready = false;
            }
        }
        run.status.viewers = run.server.viewers();
        Some(run.status.clone())
    }
}

/// A new random, URL-safe token.
pub fn new_token() -> Result<String, String> {
    let mut bytes = [0u8; TOKEN_BYTES];
    getrandom::fill(&mut bytes).map_err(|e| format!("Couldn't make a share token: {e}"))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    use futures_util::StreamExt;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;
    use tokio_tungstenite::tungstenite::Message;

    /// Sends a plain HTTP GET and returns the status code and body.
    async fn get(port: u16, path: &str) -> std::io::Result<(u16, String)> {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await?;
        let request = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
        stream.write_all(request.as_bytes()).await?;
        let mut raw = Vec::new();
        stream.read_to_end(&mut raw).await?;
        let text = String::from_utf8_lossy(&raw);
        let code = text.split(' ').nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
        let body = text.split_once("\r\n\r\n").map(|(_, b)| b.to_string()).unwrap_or_default();
        Ok((code, body))
    }

    fn shared() -> Arc<Shared> {
        Arc::new(Shared::new())
    }

    /// A new, empty database in the temp folder.
    fn db() -> Arc<Db> {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("mulsanne-engineer-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("{n}.db"));
        let _ = std::fs::remove_file(&path);
        Arc::new(Db::open(&path).unwrap())
    }

    #[test]
    fn tokens_are_long_url_safe_and_different_each_time() {
        let a = new_token().unwrap();
        let b = new_token().unwrap();
        assert_eq!(a.len(), 32);
        assert!(a.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'), "{a}");
        assert_ne!(a, b);
    }

    #[tokio::test]
    async fn answers_only_with_the_right_token() {
        let share = EngineerShare::default();
        let s = share.start(0, shared(), db()).await.unwrap();
        let token = &s.token;

        assert_eq!(get(s.port, "/health").await.unwrap().0, 401, "no token");
        assert_eq!(get(s.port, "/health?t=wrong").await.unwrap().0, 401, "wrong token");
        let almost = format!("{}x", &token[..token.len() - 1]);
        assert_eq!(get(s.port, &format!("/health?t={almost}")).await.unwrap().0, 401, "one character off");
        assert_eq!(get(s.port, "/nothing-here").await.unwrap().0, 404, "unknown path");

        let (code, body) = get(s.port, &format!("/health?t={token}")).await.unwrap();
        assert_eq!((code, body.as_str()), (200, "ok"));
        share.stop().await;
    }

    #[tokio::test]
    async fn listens_on_this_pc_only() {
        let share = EngineerShare::default();
        let s = share.start(0, shared(), db()).await.unwrap();
        let addr = share.running.lock().await.as_ref().unwrap().server.addr;
        assert!(addr.ip().is_loopback(), "{addr}");
        assert_eq!(s.local_url, format!("http://127.0.0.1:{}", s.port));
        share.stop().await;
    }

    #[tokio::test]
    async fn a_restart_makes_the_old_link_stop_working() {
        let share = EngineerShare::default();
        let first = share.start(0, shared(), db()).await.unwrap();
        share.stop().await;
        assert!(share.status().await.is_none());
        assert!(get(first.port, "/health").await.is_err(), "nothing listens after a stop");

        // Same port, new token.
        let second = share.start(first.port, shared(), db()).await.unwrap();
        assert_eq!(second.port, first.port);
        assert_ne!(second.token, first.token);
        assert_eq!(get(second.port, &format!("/health?t={}", first.token)).await.unwrap().0, 401);
        assert_eq!(get(second.port, &format!("/health?t={}", second.token)).await.unwrap().0, 200);
        share.stop().await;
    }

    #[tokio::test]
    async fn starting_again_replaces_the_running_server() {
        let share = EngineerShare::default();
        let first = share.start(0, shared(), db()).await.unwrap();
        let second = share.start(0, shared(), db()).await.unwrap();
        assert_eq!(share.status().await, Some(second.clone()));
        if first.port != second.port {
            assert!(get(first.port, "/health").await.is_err(), "the first server is gone");
        }
        assert_eq!(get(second.port, &format!("/health?t={}", first.token)).await.unwrap().0, 401);
        share.stop().await;
    }

    type Client = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<TcpStream>>;

    async fn connect(port: u16, token: &str) -> Result<Client, tokio_tungstenite::tungstenite::Error> {
        let url = format!("ws://127.0.0.1:{port}/ws?t={token}");
        tokio_tungstenite::connect_async(url).await.map(|(client, _)| client)
    }

    /// Feeds demo frames into `shared` at 60 Hz, as the engine does.
    fn feed_demo(shared: Arc<Shared>) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            let mut sim = crate::demo::DemoSim::new();
            let mut tick = tokio::time::interval(Duration::from_millis(16));
            for frame in 1.. {
                tick.tick().await;
                let mut snap = sim.step(0.016);
                // The engine numbers frames; the simulator alone doesn't.
                snap.frame = frame;
                shared.sectors.write().unwrap().update(&snap);
                *shared.latest.write().unwrap() = snap;
            }
        })
    }

    #[tokio::test]
    async fn streams_fast_and_slow_messages_at_their_rates() {
        let shared = shared();
        let feeder = feed_demo(shared.clone());
        let share = EngineerShare::default();
        let s = share.start(0, shared, db()).await.unwrap();
        let mut ws = connect(s.port, &s.token).await.unwrap();

        let mut kinds = Vec::new();
        let until = tokio::time::Instant::now() + Duration::from_secs(2);
        while let Ok(Some(Ok(msg))) = tokio::time::timeout_at(until, ws.next()).await {
            if let Message::Text(text) = msg {
                let v: serde_json::Value = serde_json::from_str(&text).unwrap();
                kinds.push(v["type"].as_str().unwrap().to_string());
            }
        }
        assert_eq!(kinds.first().map(String::as_str), Some("slow"), "the field comes first");
        let fast = kinds.iter().filter(|k| *k == "fast").count();
        let slow = kinds.iter().filter(|k| *k == "slow").count();
        // 2 seconds at 15 and 2 a second, with room for a busy machine.
        assert!((20..=32).contains(&fast), "{fast} fast messages");
        assert!((3..=6).contains(&slow), "{slow} slow messages");
        feeder.abort();
        share.stop().await;
    }

    #[tokio::test]
    async fn the_stream_needs_the_token() {
        let share = EngineerShare::default();
        let s = share.start(0, shared(), db()).await.unwrap();
        let err = connect(s.port, "wrong").await.unwrap_err();
        assert!(err.to_string().contains("401"), "{err}");
        assert!(connect(s.port, &s.token).await.is_ok());
        share.stop().await;
    }

    #[tokio::test]
    async fn stopping_the_share_closes_open_streams() {
        let shared = shared();
        let feeder = feed_demo(shared.clone());
        let share = EngineerShare::default();
        let s = share.start(0, shared, db()).await.unwrap();
        let mut ws = connect(s.port, &s.token).await.unwrap();
        ws.next().await.unwrap().unwrap();

        let started = std::time::Instant::now();
        share.stop().await;
        assert!(started.elapsed() < Duration::from_secs(1), "stop waited {:?}", started.elapsed());

        // The viewer is told the share ended, then the stream ends.
        let mut code = None;
        while let Ok(Some(Ok(msg))) = tokio::time::timeout(Duration::from_secs(2), ws.next()).await {
            if let Message::Close(frame) = msg {
                code = frame.map(|f| u16::from(f.code));
                break;
            }
        }
        assert_eq!(code, Some(server::CLOSE_SHARE_ENDED));
        feeder.abort();
    }

    /// A recorded lap of `car` at `track`, with a 10-sample trace.
    fn recorded_lap(track: &str, car: &str, n: i32, time: f64) -> crate::db::NewLap {
        use crate::db::{LapTrace, NewLap, SessionRecord};
        let mut trace = LapTrace::default();
        for i in 0..10 {
            trace.t.push(i as f32);
            trace.d.push(i as f32 * 100.0);
            trace.speed.push(50.0 + i as f32);
            trace.x.push(i as f32);
            trace.z.push(0.0);
        }
        NewLap {
            session: SessionRecord {
                id: 7,
                started_at: 0,
                source: "demo".into(),
                track: track.into(),
                track_length: 1000.0,
                session_type: "Practice".into(),
                car: car.into(),
                vehicle_name: format!("#1 {car}"),
                veh_file: String::new(),
                car_class: "GT3".into(),
                driver: "Me".into(),
                game_version: None,
            },
            lap_number: n,
            lap_time: time,
            sectors: [Some(30.0), Some(30.0), Some(time - 60.0)],
            valid: true,
            out_lap: false,
            in_lap: false,
            fuel_used: Some(2.5),
            ve_used: None,
            recorded_at: 100 + n as i64,
            trace,
        }
    }

    /// You, driving `car` at `track`.
    fn driving(shared: &Shared, track: &str, car: &str) {
        let mut snap = crate::model::Snapshot::default();
        snap.session.track = track.into();
        snap.player = Some(crate::model::Player { vehicle_model: car.into(), ..Default::default() });
        *shared.latest.write().unwrap() = snap;
    }

    fn json(body: &str) -> serde_json::Value {
        serde_json::from_str(body).unwrap_or_else(|e| panic!("{e}: {body}"))
    }

    #[tokio::test]
    async fn lists_your_laps_at_this_track_in_this_car() {
        let (shared, db) = (shared(), db());
        let slow = db.insert_lap(&recorded_lap("Le Mans", "Porsche 963", 1, 210.0)).unwrap();
        let fast = db.insert_lap(&recorded_lap("Le Mans", "Porsche 963", 2, 205.0)).unwrap();
        db.insert_lap(&recorded_lap("Le Mans", "Ferrari 499P", 3, 200.0)).unwrap();
        db.insert_lap(&recorded_lap("Spa", "Porsche 963", 4, 140.0)).unwrap();
        driving(&shared, "Le Mans", "Porsche 963");

        let share = EngineerShare::default();
        let s = share.start(0, shared, db).await.unwrap();
        let (code, body) = get(s.port, &format!("/api/laps?t={}", s.token)).await.unwrap();
        assert_eq!(code, 200, "{body}");
        let v = json(&body);
        assert_eq!(v["track"], "Le Mans");
        assert_eq!(v["car"], "Porsche 963");
        let ids: Vec<i64> = v["laps"].as_array().unwrap().iter().map(|l| l["id"].as_i64().unwrap()).collect();
        assert_eq!(ids, [fast, slow], "only this track and car, fastest first");
        assert_eq!(v["laps"][0]["lapTime"], 205.0);
        assert_eq!(v["laps"][0]["s3"], 145.0);
        share.stop().await;
    }

    #[tokio::test]
    async fn no_laps_while_you_are_not_driving() {
        let db = db();
        db.insert_lap(&recorded_lap("Le Mans", "Porsche 963", 1, 210.0)).unwrap();
        let share = EngineerShare::default();
        let s = share.start(0, shared(), db).await.unwrap();
        let v = json(&get(s.port, &format!("/api/laps?t={}", s.token)).await.unwrap().1);
        assert_eq!(v["laps"], serde_json::json!([]));
        assert_eq!(v["car"], serde_json::Value::Null);
        share.stop().await;
    }

    #[tokio::test]
    async fn serves_a_laps_telemetry() {
        let db = db();
        let id = db.insert_lap(&recorded_lap("Le Mans", "Porsche 963", 1, 210.0)).unwrap();
        let share = EngineerShare::default();
        let s = share.start(0, shared(), db).await.unwrap();

        let (code, body) = get(s.port, &format!("/api/laps/{id}/trace?t={}", s.token)).await.unwrap();
        assert_eq!(code, 200, "{body}");
        let v = json(&body);
        assert_eq!(v["speed"].as_array().unwrap().len(), 10);
        assert_eq!(v["speed"][3], 53.0);

        assert_eq!(get(s.port, &format!("/api/laps/999999/trace?t={}", s.token)).await.unwrap().0, 404);
        assert_eq!(get(s.port, &format!("/api/laps/abc/trace?t={}", s.token)).await.unwrap().0, 400);
        share.stop().await;
    }

    #[tokio::test]
    async fn serves_the_current_tracks_map_once_recorded() {
        let (shared, db) = (shared(), db());
        driving(&shared, "Le Mans", "Porsche 963");
        let share = EngineerShare::default();
        let s = share.start(0, shared, db.clone()).await.unwrap();
        let url = format!("/api/track-map?t={}", s.token);
        assert_eq!(get(s.port, &url).await.unwrap(), (200, "null".to_string()));

        let id = db.insert_lap(&recorded_lap("Le Mans", "Porsche 963", 1, 210.0)).unwrap();
        let trace = db.lap_trace(id).unwrap();
        db.save_track_map(&crate::db::track_map_from_trace("Le Mans", 1000.0, &trace, 150.0), id).unwrap();
        let v = json(&get(s.port, &url).await.unwrap().1);
        assert_eq!(v["track"], "Le Mans");
        assert_eq!(v["points"].as_array().unwrap().len(), 5);
        share.stop().await;
    }

    #[tokio::test]
    async fn serves_the_whole_sector_history() {
        let shared = shared();
        let mut sim = crate::demo::DemoSim::new();
        for _ in 0..5000 {
            shared.sectors.write().unwrap().update(&sim.step(0.1));
        }
        let total = shared.sectors.read().unwrap().rows().len();
        assert!(total > 20, "only {total} laps");

        let share = EngineerShare::default();
        let s = share.start(0, shared, db()).await.unwrap();
        let v = json(&get(s.port, &format!("/api/sectors?t={}", s.token)).await.unwrap().1);
        assert_eq!(v["laps"]["rows"].as_array().unwrap().len(), total, "all laps, no cap");
        assert!(v["laps"]["fields"].as_array().unwrap().contains(&serde_json::json!("sectors")));
        assert!(!v["cars"]["rows"].as_array().unwrap().is_empty());
        assert!(!v["classes"].as_array().unwrap().is_empty());
        share.stop().await;
    }

    #[tokio::test]
    async fn the_history_needs_the_token_too() {
        let share = EngineerShare::default();
        let s = share.start(0, shared(), db()).await.unwrap();
        for path in ["/api/sectors", "/api/track-map", "/api/laps", "/api/laps/1/trace"] {
            assert_eq!(get(s.port, path).await.unwrap().0, 401, "{path} without a token");
            assert_eq!(get(s.port, &format!("{path}?t=wrong")).await.unwrap().0, 401, "{path} with a wrong token");
        }
        share.stop().await;
    }

    #[tokio::test]
    async fn serves_the_page_without_the_token() {
        let share = EngineerShare::default();
        let s = share.start(0, shared(), db()).await.unwrap();
        let (code, body) = get(s.port, "/").await.unwrap();
        if page::built() {
            assert_eq!(code, 200);
            assert!(body.contains("Mulsanne Engineer"), "{body}");
            // Its script and styles load without the token too.
            let script = body.split("src=\"").nth(1).and_then(|r| r.split('"').next()).unwrap();
            assert!(script.starts_with("/assets/"), "{script}");
            assert_eq!(get(s.port, script).await.unwrap().0, 200, "{script}");
        } else {
            // Not built yet (a fresh checkout before `pnpm build`): says what to do.
            assert_eq!(code, 404);
            assert!(body.contains("pnpm build"), "{body}");
        }
        share.stop().await;
    }

    #[tokio::test]
    async fn serves_nothing_else_from_the_build() {
        let share = EngineerShare::default();
        let s = share.start(0, shared(), db()).await.unwrap();
        for path in ["/index.html", "/../Cargo.toml", "/assets/../index.html", "/%2e%2e/Cargo.toml", "/nope.js"] {
            assert_eq!(get(s.port, path).await.unwrap().0, 404, "{path}");
        }
        share.stop().await;
    }

    #[tokio::test]
    async fn a_taken_port_gives_a_clear_error() {
        let busy = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = busy.local_addr().unwrap().port();
        let err = EngineerShare::default().start(port, shared(), db()).await.unwrap_err();
        assert!(err.contains(&format!("port {port}")), "{err}");
    }

    #[tokio::test]
    async fn a_tunnel_needs_a_running_server() {
        let share = EngineerShare::default();
        let err = share.open_tunnel_with(|_| unreachable!()).await.unwrap_err();
        assert!(err.contains("isn't running"), "{err}");
    }

    #[tokio::test]
    async fn the_tunnel_points_at_the_server_and_stops_with_the_share() {
        let share = EngineerShare::default();
        let s = share.start(0, shared(), db()).await.unwrap();
        assert_eq!(s.link(), format!("http://127.0.0.1:{}/#t={}", s.port, s.token));

        let seen = Arc::new(std::sync::Mutex::new(String::new()));
        let seen2 = seen.clone();
        let with_tunnel = share
            .open_tunnel_with(move |local| {
                *seen2.lock().unwrap() = local;
                tunnel::tests::fake("works")
            })
            .await
            .unwrap();
        assert_eq!(*seen.lock().unwrap(), s.local_url, "the tunnel forwards to this server");
        let public = "https://therapeutic-carnival-lean-slot.trycloudflare.com";
        assert_eq!(with_tunnel.public_url.as_deref(), Some(public));
        assert_eq!(with_tunnel.link(), format!("{public}/#t={}", s.token));
        assert_eq!(share.status().await, Some(with_tunnel.clone()));

        // Asking again keeps the same tunnel.
        let again = share.open_tunnel_with(|_| unreachable!()).await.unwrap();
        assert_eq!(again, with_tunnel);

        let pid = {
            let running = share.running.lock().await;
            running.as_ref().unwrap().tunnel.as_ref().unwrap().pid()
        };
        share.stop().await;
        assert!(!tunnel::tests::process_alive(pid), "stopping the share ends cloudflared");
        assert!(share.status().await.is_none());
    }

    #[tokio::test]
    async fn a_tunnel_that_dies_drops_the_public_link() {
        let share = EngineerShare::default();
        share.start(0, shared(), db()).await.unwrap();
        share.open_tunnel_with(|_| tunnel::tests::fake("works")).await.unwrap();
        {
            let mut running = share.running.lock().await;
            running.as_mut().unwrap().tunnel.as_mut().unwrap().kill_for_test();
        }
        let status = share.status().await.unwrap();
        assert_eq!(status.public_url, None);
        share.stop().await;
    }

    #[tokio::test]
    async fn sharing_publicly_starts_both_or_nothing() {
        let share = EngineerShare::default();
        let s = share.start_public_with(0, shared(), db(), |_| tunnel::tests::fake("works")).await.unwrap();
        assert!(s.public_url.is_some());
        assert!(!s.link_ready, "not checked yet");
        share.stop().await;

        let err = share.start_public_with(0, shared(), db(), |_| tunnel::tests::fake("fails")).await.unwrap_err();
        assert!(err.contains("429"), "{err}");
        assert!(share.status().await.is_none(), "the server stops when the tunnel fails");
    }

    #[tokio::test]
    async fn a_missing_cloudflared_starts_nothing() {
        let share = EngineerShare::default();
        let nowhere = std::env::temp_dir().join("no-such-cloudflared.exe");
        let err = share.start_public(0, shared(), db(), Some(nowhere)).await.unwrap_err();
        assert!(err.contains("winget"), "{err}");
        assert!(share.status().await.is_none());
    }

    #[tokio::test]
    async fn the_link_is_ready_only_for_the_current_share() {
        let share = EngineerShare::default();
        let old = share.start_public_with(0, shared(), db(), |_| tunnel::tests::fake("works")).await.unwrap();
        let new = share.start_public_with(0, shared(), db(), |_| tunnel::tests::fake("works")).await.unwrap();
        assert!(share.mark_link_ready(&old.token).await.is_none(), "a check of the old link changes nothing");
        assert!(!share.status().await.unwrap().link_ready);
        assert!(share.mark_link_ready(&new.token).await.unwrap().link_ready);
        assert!(share.status().await.unwrap().link_ready);
        share.stop().await;
        assert!(share.mark_link_ready(&new.token).await.is_none(), "nothing to mark once stopped");
    }

    /// Waits for the server to send a close frame and returns its code.
    async fn close_code(ws: &mut Client) -> Option<u16> {
        let wait = async {
            while let Some(Ok(msg)) = ws.next().await {
                if let Message::Close(frame) = msg {
                    return frame.map(|f| u16::from(f.code));
                }
            }
            None
        };
        tokio::time::timeout(Duration::from_secs(3), wait).await.ok().flatten()
    }

    #[tokio::test]
    async fn refuses_viewers_past_the_cap() {
        let share = EngineerShare::default();
        let s = share.start(0, shared(), db()).await.unwrap();
        let mut watching = Vec::new();
        for _ in 0..server::MAX_VIEWERS {
            watching.push(connect(s.port, &s.token).await.unwrap());
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(share.status().await.unwrap().viewers, server::MAX_VIEWERS);

        let mut extra = connect(s.port, &s.token).await.unwrap();
        assert_eq!(close_code(&mut extra).await, Some(server::CLOSE_FULL), "one too many is told it's full");
        assert_eq!(share.status().await.unwrap().viewers, server::MAX_VIEWERS, "and isn't counted");

        // When someone leaves, the place is free again.
        drop(watching.pop());
        let mut freed = false;
        for _ in 0..30 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            if share.status().await.unwrap().viewers < server::MAX_VIEWERS {
                freed = true;
                break;
            }
        }
        assert!(freed);
        let mut next = connect(s.port, &s.token).await.unwrap();
        let got = tokio::time::timeout(Duration::from_secs(3), next.next()).await.unwrap().unwrap().unwrap();
        assert!(matches!(got, Message::Text(_)), "the next viewer gets data: {got:?}");
        share.stop().await;
    }

    #[tokio::test]
    async fn counts_people_watching() {
        let share = EngineerShare::default();
        let s = share.start(0, shared(), db()).await.unwrap();
        assert_eq!(share.status().await.unwrap().viewers, 0);
        let a = connect(s.port, &s.token).await.unwrap();
        let b = connect(s.port, &s.token).await.unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(share.status().await.unwrap().viewers, 2);
        drop(a);
        drop(b);
        let mut left = usize::MAX;
        for _ in 0..30 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            left = share.status().await.unwrap().viewers;
            if left == 0 {
                break;
            }
        }
        assert_eq!(left, 0, "leaving viewers are no longer counted");
        share.stop().await;
    }
}
