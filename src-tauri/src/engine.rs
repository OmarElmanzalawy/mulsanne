//! Background threads: the data loop (game or demo -> recorder -> UI events)
//! and the database writer for finished laps.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, RwLock};
use std::thread;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter, EventTarget, Manager};

use crate::db::{self, Db, NewLap};
use crate::demo::DemoSim;
use crate::lmu::{self, layout, penalties::PenaltyTracker, shm::{self, LmuSharedMemory}};
use crate::model::Snapshot;
use crate::perf::{PerfLog, Stage};
use crate::recorder::Recorder;
use crate::results::{RaceResults, ResultsTracker};
use crate::sectors::SectorTracker;
use crate::AppState;

pub struct Shared {
    pub latest: RwLock<Snapshot>,
    /// Every car's sector times, lap by lap, for the current session.
    pub sectors: RwLock<SectorTracker>,
    pub damage: RwLock<Option<crate::damage::Reading>>,
    pub demo: AtomicBool,
    /// Max snapshot events per second sent to the windows.
    pub emit_hz: AtomicU32,
    pub reload_reference: AtomicBool,
    /// Install folder of the game, last seen while it was running.
    pub game_dir: RwLock<Option<PathBuf>>,
    /// HWND of the running game window, 0 when not connected.
    pub game_window: AtomicU64,
    /// Whether the game window currently has keyboard focus.
    pub game_focused: AtomicBool,
    /// Whether the companion window is open on screen (not minimised or hidden).
    pub companion_shown: AtomicBool,
}

impl Shared {
    pub fn new() -> Self {
        Self {
            latest: RwLock::new(Snapshot::default()),
            sectors: RwLock::new(SectorTracker::default()),
            damage: RwLock::new(None),
            demo: AtomicBool::new(false),
            emit_hz: AtomicU32::new(30),
            reload_reference: AtomicBool::new(false),
            game_dir: RwLock::new(None),
            game_window: AtomicU64::new(0),
            game_focused: AtomicBool::new(false),
            companion_shown: AtomicBool::new(true),
        }
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct LapRecorded {
    lap_id: i64,
    session_id: i64,
    lap_number: i32,
    lap_time: f64,
    valid: bool,
    personal_best: bool,
    track: String,
}

/// `perf`: where to write the performance log (`perf.rs`), if it's on.
pub fn spawn(app: AppHandle, shared: Arc<Shared>, db: Arc<Db>, perf: Option<PathBuf>) {
    crate::damage::spawn(shared.clone());
    let (tx, rx) = mpsc::channel::<NewLap>();
    {
        let app = app.clone();
        let db = db.clone();
        thread::Builder::new()
            .name("lap-writer".into())
            .spawn(move || run_writer(app, db, rx))
            .expect("spawn lap writer");
    }
    let (results_tx, results_rx) = mpsc::channel::<RaceResults>();
    {
        let app = app.clone();
        let db = db.clone();
        thread::Builder::new()
            .name("results-writer".into())
            .spawn(move || run_results_writer(app, db, results_rx))
            .expect("spawn results writer");
    }
    {
        let app = app.clone();
        let shared = shared.clone();
        thread::Builder::new()
            .name("focus-watch".into())
            .spawn(move || run_focus_watch(app, shared))
            .expect("spawn focus watcher");
    }
    thread::Builder::new()
        .name("telemetry".into())
        .spawn(move || run_loop(app, shared, Recorder::new(db, tx), results_tx, perf))
        .expect("spawn telemetry loop");
}

fn run_writer(app: AppHandle, db: Arc<Db>, rx: Receiver<NewLap>) {
    for lap in rx {
        let s = &lap.session;
        let previous_best = db.best_lap(&s.track, &s.car).ok().flatten();
        let id = match db.insert_lap(&lap) {
            Ok(id) => id,
            Err(e) => {
                eprintln!("failed to store lap: {e}");
                continue;
            }
        };
        let clean = lap.valid && !lap.out_lap && !lap.in_lap;
        if clean {
            queue_auto_upload(&app, id, lap.recorded_at);
        }
        let personal_best = clean && previous_best.is_none_or(|(_, t, _)| lap.lap_time < t);
        let has_map = db.track_map(&s.track).ok().flatten().is_some();
        if clean && (personal_best || !has_map) && s.track_length > 0.0 {
            let map = db::track_map_from_trace(&s.track, s.track_length, &lap.trace, 5.0);
            if db.save_track_map(&map, id).is_ok() {
                let _ = app.emit("track-map-updated", &s.track);
            }
        }
        let _ = app.emit(
            "lap-recorded",
            LapRecorded {
                lap_id: id,
                session_id: s.id,
                lap_number: lap.lap_number,
                lap_time: lap.lap_time,
                valid: lap.valid,
                personal_best,
                track: s.track.clone(),
            },
        );
    }
}

fn run_results_writer(app: AppHandle, db: Arc<Db>, rx: Receiver<RaceResults>) {
    for results in rx {
        match db.save_results(&results) {
            Ok(()) => {
                let _ = app.emit("results-saved", results.session.id);
            }
            Err(e) => eprintln!("failed to store race results: {e}"),
        }
    }
}

/// Queues a new lap for the online rankings when automatic uploads are on.
/// Laps that don't qualify (demo data, missing sectors) are skipped.
fn queue_auto_upload(app: &AppHandle, lap_id: i64, now: i64) {
    let state = app.state::<AppState>();
    let settings = crate::online::settings(&state.config_path);
    if !settings.enabled || !settings.auto_upload {
        return;
    }
    match state.db.enqueue_uploads(&[lap_id], settings.anonymous, now) {
        Ok(0) => {}
        Ok(_) => {
            state.uploads.notify_one();
            let _ = app.emit("lap-uploads-changed", lap_id);
        }
        Err(e) => eprintln!("failed to queue lap upload: {e}"),
    }
}

/// Polls the foreground window and emits `game-focused` when the game gains or
/// loses focus, so the overlay can hide while alt-tabbed.
fn run_focus_watch(app: AppHandle, shared: Arc<Shared>) {
    #[cfg(target_os = "linux")]
    let mut viewport = crate::viewport::Tracker::new();
    #[cfg(target_os = "linux")]
    let mut desktop_focus = crate::wayland::focus::Tracker::new();
    loop {
        #[cfg(target_os = "linux")]
        if let Some(tracker) = viewport.as_mut() {
            tracker.update(&app);
        }
        let bridge_focus = || shm::is_foreground(shared.game_window.load(Ordering::Acquire));
        #[cfg(target_os = "linux")]
        let focused = desktop_focus
            .as_mut()
            .and_then(crate::wayland::focus::Tracker::game_focused)
            .unwrap_or_else(bridge_focus);
        #[cfg(not(target_os = "linux"))]
        let focused = bridge_focus();
        if shared.game_focused.swap(focused, Ordering::AcqRel) != focused {
            let _ = app.emit("game-focused", focused);
        }
        if let Some(main) = app.get_webview_window(COMPANION) {
            let shown = main.is_visible().unwrap_or(true) && !main.is_minimized().unwrap_or(false);
            shared.companion_shown.store(shown, Ordering::Release);
        }
        thread::sleep(Duration::from_millis(200));
    }
}

const OVERLAY: &str = "overlay";
const COMPANION: &str = "main";

/// What decides which windows get live data.
#[derive(Debug, Clone, Copy)]
struct Audience {
    /// "Show overlay" is on.
    overlay_on: bool,
    /// The layout editor shows the overlay even when it's switched off.
    editing: bool,
    companion_shown: bool,
}

impl Audience {
    fn read(app: &AppHandle, shared: &Shared) -> Self {
        let state = app.try_state::<AppState>();
        Self {
            overlay_on: state.as_ref().is_none_or(|s| s.overlay_visible.load(Ordering::Acquire)),
            editing: state.as_ref().is_some_and(|s| s.edit_mode.load(Ordering::Acquire)),
            companion_shown: shared.companion_shown.load(Ordering::Acquire),
        }
    }

    /// Whether the window with this label should get snapshots. A window
    /// nobody can see doesn't need them: each one is ~25 KB of JSON that the
    /// window parses and redraws its widgets for, 25 times a second.
    fn wants(self, label: &str) -> bool {
        match label {
            OVERLAY => self.overlay_on || self.editing,
            COMPANION => self.companion_shown,
            _ => true,
        }
    }
}

/// Sends the snapshot to the windows that want it. Returns how many did.
/// The pages listen per window (`startLive`), so a filtered emit reaches only those.
fn emit_snapshot(app: &AppHandle, audience: Audience, snap: &Snapshot) -> usize {
    let windows = app.webview_windows();
    let sent = windows.keys().filter(|label| audience.wants(label)).count();
    if sent > 0 {
        let _ = app.emit_filter("snapshot", snap, |target| match target {
            EventTarget::WebviewWindow { label }
            | EventTarget::Webview { label }
            | EventTarget::Window { label }
            | EventTarget::AnyLabel { label } => audience.wants(label),
            _ => true,
        });
    }
    sent
}

/// Times one step for the performance log, when it's on.
fn mark(perf: &mut Option<PerfLog>, stage: Stage, since: &mut Instant) {
    if let Some(log) = perf {
        log.stage(stage, since);
    }
}

fn run_loop(
    app: AppHandle,
    shared: Arc<Shared>,
    mut recorder: Recorder,
    results_tx: mpsc::Sender<RaceResults>,
    perf: Option<PathBuf>,
) {
    let mut perf = perf.and_then(|path| match PerfLog::create(&path) {
        Ok(log) => {
            eprintln!("performance log: {}", path.display());
            Some(log)
        }
        Err(e) => {
            eprintln!("performance log {}: {e}", path.display());
            None
        }
    });
    let mut results = ResultsTracker::default();
    let mut buf = vec![0u8; layout::TOTAL_SIZE];
    let mut shm: Option<LmuSharedMemory> = None;
    let mut next_open = Instant::now();
    let mut demo: Option<DemoSim> = None;
    let mut penalties = PenaltyTracker::default();
    let mut last_tick = Instant::now();
    let mut last_emit = Instant::now() - Duration::from_secs(1);
    let mut last_change = Instant::now();
    let mut last_key = (f64::NAN, f64::NAN);
    let mut frame = 0u64;
    let mut windows_sent = 0;

    loop {
        let mut t = Instant::now();
        if shared.reload_reference.swap(false, Ordering::AcqRel) {
            recorder.invalidate_reference();
        }

        if shm.is_none() {
            shared.game_window.store(0, Ordering::Release);
        }

        let mut snap = if shared.demo.load(Ordering::Acquire) {
            shm = None;
            thread::sleep(Duration::from_millis(16));
            mark(&mut perf, Stage::Wait, &mut t);
            let now = Instant::now();
            let dt = (now - last_tick).as_secs_f64().min(0.1);
            last_tick = now;
            let s = demo.get_or_insert_with(DemoSim::new).step(dt);
            mark(&mut perf, Stage::Parse, &mut t);
            s
        } else {
            demo = None;
            if shm.is_none() && Instant::now() >= next_open {
                shm = LmuSharedMemory::open();
                next_open = Instant::now() + Duration::from_secs(2);
                last_change = Instant::now();
            }
            match &shm {
                None => {
                    thread::sleep(Duration::from_millis(250));
                    mark(&mut perf, Stage::Wait, &mut t);
                    Snapshot::default()
                }
                Some(mem) => {
                    let got_frame = mem.wait_for_frame(250);
                    mark(&mut perf, Stage::Wait, &mut t);
                    let copied = mem.copy_into(&mut buf);
                    mark(&mut perf, Stage::Read, &mut t);
                    if !copied {
                        // A truncated or removed mirror may never produce another
                        // complete frame. Still check liveness so we can reconnect.
                        if !mem.game_alive(&buf) {
                            shm = None;
                        }
                        continue;
                    }
                    if !mem.game_alive(&buf) {
                        shm = None;
                        Snapshot::default()
                    } else {
                        let hwnd = shm::game_window(&buf);
                        if shared.game_window.swap(hwnd, Ordering::AcqRel) != hwnd {
                            crate::car_render::remember_game_dir(&app, &shared, hwnd);
                        }
                        let mut s = lmu::parse(&buf);
                        penalties.update(&mut s, hwnd);
                        mark(&mut perf, Stage::Parse, &mut t);
                        let key = (s.session.current_et, s.player.as_ref().map_or(0.0, |p| p.elapsed_time));
                        if key != last_key {
                            last_key = key;
                            last_change = Instant::now();
                        } else if !got_frame && last_change.elapsed() > Duration::from_secs(20) {
                            // No updates for a long time: re-open to detect a closed game.
                            shm = None;
                        }
                        s
                    }
                }
            }
        };

        frame += 1;
        if let Ok(reading) = shared.damage.read() {
            if let Some(reading) = reading.as_ref() {
                reading.apply(&mut snap);
            }
        }
        snap.frame = frame;
        recorder.update(&mut snap);
        mark(&mut perf, Stage::Recorder, &mut t);
        // Every frame, not only emitted ones, so no lap is missed.
        if let Ok(mut sectors) = shared.sectors.write() {
            sectors.update(&snap);
        }
        mark(&mut perf, Stage::Sectors, &mut t);
        // Demo data is never a race, so only game sessions end up here.
        if let Some(r) = results.update(&snap, recorder.session()) {
            let _ = results_tx.send(r);
        }
        mark(&mut perf, Stage::Results, &mut t);

        let hz = shared.emit_hz.load(Ordering::Relaxed).clamp(1, 120);
        if last_emit.elapsed() >= Duration::from_secs_f64(1.0 / hz as f64) {
            last_emit = Instant::now();
            windows_sent = emit_snapshot(&app, Audience::read(&app, &shared), &snap);
            if let Ok(mut latest) = shared.latest.write() {
                *latest = snap;
            }
            mark(&mut perf, Stage::Emit, &mut t);
            if let Some(log) = &mut perf {
                log.emitted();
            }
        }
        if let Some(log) = &mut perf {
            log.frame_done();
            if log.due() {
                let latest = shared.latest.read().unwrap_or_else(|e| e.into_inner());
                log.write(&latest, windows_sent);
            }
        }
    }
}

/// Demo data for the widget previews in the companion app. Runs its own
/// simulation, separate from demo mode, so it never shows up on the overlay
/// and finished laps are discarded instead of being written to the database.
pub struct PreviewSim {
    sim: DemoSim,
    recorder: Recorder,
    last: Instant,
    frame: u64,
}

impl PreviewSim {
    /// Simulated time run up front so lap times, deltas and fuel averages are
    /// already filled in when the preview first appears.
    const WARMUP_SECS: f64 = 450.0;
    const STEP_SECS: f64 = 0.02;

    pub fn new(db: Arc<Db>) -> Self {
        // The receiver is dropped, so laps the recorder finishes go nowhere.
        let (tx, _) = mpsc::channel::<NewLap>();
        let mut preview = Self { sim: DemoSim::new(), recorder: Recorder::new(db, tx), last: Instant::now(), frame: 0 };
        preview.advance(Self::WARMUP_SECS);
        preview
    }

    /// Advances the simulation by the wall time since the previous call
    /// (capped, so it resumes smoothly after the preview was hidden).
    pub fn next(&mut self) -> Snapshot {
        let now = Instant::now();
        let dt = (now - self.last).as_secs_f64().min(0.1);
        self.last = now;
        self.advance(dt)
    }

    fn advance(&mut self, secs: f64) -> Snapshot {
        let steps = (secs / Self::STEP_SECS).ceil().max(1.0) as usize;
        let dt = secs / steps as f64;
        let mut snap = Snapshot::default();
        for _ in 0..steps {
            snap = self.sim.step(dt);
            self.frame += 1;
            snap.frame = self.frame;
            self.recorder.update(&mut snap);
        }
        snap
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_is_warmed_up_and_not_recorded() {
        let dir = std::env::temp_dir().join(format!("lmo-preview-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("p.db");
        let _ = std::fs::remove_file(&path);
        let db = Arc::new(Db::open(&path).unwrap());

        let mut preview = PreviewSim::new(db.clone());
        let snap = preview.next();

        assert!(snap.player.is_some());
        assert!(snap.timing.last_lap_time > 0.0);
        assert!(snap.strategy.fuel_per_lap > 0.0);
        assert!(db.list_sessions(None, None, 10, 0).unwrap().is_empty());
    }

    #[test]
    fn only_windows_on_screen_get_live_data() {
        let all = Audience { overlay_on: true, editing: false, companion_shown: true };
        assert!(all.wants(OVERLAY) && all.wants(COMPANION));

        // "Show overlay" off: the HUD gets nothing, the companion still does.
        let off = Audience { overlay_on: false, ..all };
        assert!(!off.wants(OVERLAY));
        assert!(off.wants(COMPANION));
        // The layout editor shows the HUD anyway, so it needs data.
        assert!(Audience { editing: true, ..off }.wants(OVERLAY));

        // Minimised companion: nothing for it, the HUD keeps getting data.
        let minimised = Audience { companion_shown: false, ..all };
        assert!(!minimised.wants(COMPANION));
        assert!(minimised.wants(OVERLAY));

        // Windows this doesn't know about keep getting everything.
        assert!(Audience { overlay_on: false, editing: false, companion_shown: false }.wants("other"));
    }
}
