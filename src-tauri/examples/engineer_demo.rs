//! Serves the engineer page with demo data, without the app: for working on
//! the page and checking it in a browser. Laps go to a throwaway database in
//! the temp folder, so the app's own laps are never touched.
//!
//!   pnpm build
//!   cd src-tauri
//!   cargo run --example engineer_demo
//!
//! Then open the printed link. With `pnpm dev` running as well, the same page
//! reloads as you edit it at http://localhost:1420/engineer.html#t=<token>.
//! Stop with Ctrl+C.
//!
//! Another port, e.g. while the app's own server has 7878:
//!   cargo run --example engineer_demo -- 7879
//! (`pnpm dev` only forwards to 7878.)
//!
//! With a public link through a Cloudflare tunnel (needs cloudflared):
//!   cargo run --example engineer_demo -- 7879 --tunnel
//! Add `--stop-after 60` to stop sharing after 60 s, as the Stop button does.

use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use lm_overlay_lib::db::{self, Db, NewLap};
use lm_overlay_lib::demo::DemoSim;
use lm_overlay_lib::engine::Shared;
use lm_overlay_lib::engineer::{EngineerShare, PORT};
use lm_overlay_lib::recorder::Recorder;

/// Simulated time run before serving, so lap times and sectors are filled in.
const WARMUP_SECS: f64 = 450.0;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let dir = std::env::temp_dir().join("mulsanne-engineer-demo");
    std::fs::create_dir_all(&dir).expect("temp folder");
    for name in ["laps.db", "laps.db-wal", "laps.db-shm"] {
        let _ = std::fs::remove_file(dir.join(name));
    }
    let db = Arc::new(Db::open(&dir.join("laps.db")).expect("database"));
    let shared = Arc::new(Shared::new());

    let (tx, rx) = mpsc::channel::<NewLap>();
    let laps_db = db.clone();
    std::thread::spawn(move || store_laps(&laps_db, rx));
    let (sim_shared, sim_db) = (shared.clone(), db.clone());
    std::thread::spawn(move || simulate(&sim_shared, Recorder::new(sim_db, tx)));

    let share = EngineerShare::default();
    let port = std::env::args().nth(1).and_then(|p| p.parse().ok()).unwrap_or(PORT);
    let status = share.start(port, shared, db).await.expect("start the engineer server");
    println!("Engineer page:   {}/#t={}", status.local_url, status.token);
    if std::env::args().any(|a| a == "--tunnel") {
        println!("Opening a Cloudflare tunnel...");
        match share.open_tunnel(None).await {
            Ok(s) => {
                println!("Public link:     {}", s.link());
                let started = Instant::now();
                let url = s.public_url.clone().unwrap_or_default();
                if lm_overlay_lib::engineer::tunnel::wait_until_reachable(&url, &s.token).await {
                    println!("The link works from the internet (after {} s).", started.elapsed().as_secs());
                } else {
                    println!("The link didn't answer from the internet yet.");
                }
            }
            Err(e) => println!("No tunnel: {e}"),
        }
    }
    println!("With `pnpm dev`: http://localhost:1420/engineer.html#t={}", status.token);
    println!("Stop with Ctrl+C.");
    // `--stop-after 60` stops sharing after 60 s, as the Stop button does,
    // for checking what viewers see.
    let args: Vec<String> = std::env::args().collect();
    if let Some(secs) = args.iter().position(|a| a == "--stop-after").and_then(|i| args.get(i + 1)?.parse().ok()) {
        tokio::time::sleep(Duration::from_secs(secs)).await;
        share.stop().await;
        println!("Stopped sharing.");
    }
    std::future::pending::<()>().await;
}

/// The app's telemetry loop, with the demo grid instead of the game.
fn simulate(shared: &Shared, mut recorder: Recorder) {
    let mut sim = DemoSim::new();
    let mut frame = 0;
    let mut step = |dt: f64| {
        let mut snap = sim.step(dt);
        frame += 1;
        snap.frame = frame;
        recorder.update(&mut snap);
        shared.sectors.write().unwrap().update(&snap);
        *shared.latest.write().unwrap() = snap;
    };
    for _ in 0..(WARMUP_SECS / 0.05) as usize {
        step(0.05);
    }
    let mut last = Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(16));
        let now = Instant::now();
        step((now - last).as_secs_f64().min(0.1));
        last = now;
    }
}

/// Stores finished laps, and the track outline from the first clean one, as the app does.
fn store_laps(db: &Db, laps: mpsc::Receiver<NewLap>) {
    for lap in laps {
        let Ok(id) = db.insert_lap(&lap) else { continue };
        let s = &lap.session;
        let clean = lap.valid && !lap.out_lap && !lap.in_lap;
        if clean && s.track_length > 0.0 && db.track_map(&s.track).ok().flatten().is_none() {
            let _ = db.save_track_map(&db::track_map_from_trace(&s.track, s.track_length, &lap.trace, 5.0), id);
        }
    }
}
