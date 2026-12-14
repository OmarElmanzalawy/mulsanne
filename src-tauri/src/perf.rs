//! Optional performance log, for finding out what makes the app heavy.
//!
//! Off unless the `MULSANNE_PERF` environment variable is set when the app
//! starts: `1` writes `perf.csv` in the app's data folder, anything else is
//! taken as the file to write. Every [`EVERY`] it adds one row: how many game
//! frames the data loop handled, how long each step took (average and worst),
//! the engineer stream's work, and this process's CPU and memory.
//!
//! The app's windows run in their own WebView2 processes (`msedgewebview2.exe`),
//! so their CPU and memory are not in this file; Windows' `typeperf` covers those.

use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use crate::model::{Snapshot, Source};

pub const ENV: &str = "MULSANNE_PERF";

/// How often a row is written.
pub const EVERY: Duration = Duration::from_secs(5);

/// The steps of one pass of the data loop, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// Waiting for the game's next frame (or the demo's sleep). Idle time, not work.
    Wait,
    /// Copying the game's shared memory while holding its lock.
    Read,
    /// Turning the raw memory into a snapshot (or stepping the demo).
    Parse,
    /// Laps, delta and strategy (`recorder.rs`), plus damage.
    Recorder,
    /// Every car's sector times (`sectors.rs`).
    Sectors,
    /// Race classification (`results.rs`), races only.
    Results,
    /// Sending the snapshot to the windows and storing it for the engineer stream.
    Emit,
}

const STAGES: [(Stage, &str); 7] = [
    (Stage::Wait, "wait"),
    (Stage::Read, "read"),
    (Stage::Parse, "parse"),
    (Stage::Recorder, "recorder"),
    (Stage::Sectors, "sectors"),
    (Stage::Results, "results"),
    (Stage::Emit, "emit"),
];

/// Where the log goes, from the environment variable's value. `None` means off.
pub fn path_from(value: Option<&str>, data_dir: &Path) -> Option<PathBuf> {
    match value.map(str::trim) {
        None | Some("") | Some("0") => None,
        Some("1") => Some(data_dir.join("perf.csv")),
        Some(path) => Some(PathBuf::from(path.trim_matches('"'))),
    }
}

/// The engineer stream's work, counted from the server's tasks.
pub struct StreamStats {
    viewers: AtomicUsize,
    messages: AtomicU64,
    bytes: AtomicU64,
    total_ns: AtomicU64,
    max_ns: AtomicU64,
}

pub static STREAM: StreamStats = StreamStats {
    viewers: AtomicUsize::new(0),
    messages: AtomicU64::new(0),
    bytes: AtomicU64::new(0),
    total_ns: AtomicU64::new(0),
    max_ns: AtomicU64::new(0),
};

impl StreamStats {
    pub fn joined(&self) {
        self.viewers.fetch_add(1, Ordering::Relaxed);
    }

    pub fn left(&self) {
        self.viewers.fetch_sub(1, Ordering::Relaxed);
    }

    /// One message built for one viewer: how long building it took and its size.
    pub fn message(&self, took: Duration, bytes: usize) {
        let ns = took.as_nanos() as u64;
        self.messages.fetch_add(1, Ordering::Relaxed);
        self.bytes.fetch_add(bytes as u64, Ordering::Relaxed);
        self.total_ns.fetch_add(ns, Ordering::Relaxed);
        self.max_ns.fetch_max(ns, Ordering::Relaxed);
    }

    /// The counts since the last call, which starts the next count.
    fn take(&self) -> StreamWindow {
        StreamWindow {
            viewers: self.viewers.load(Ordering::Relaxed),
            messages: self.messages.swap(0, Ordering::Relaxed),
            bytes: self.bytes.swap(0, Ordering::Relaxed),
            total: Duration::from_nanos(self.total_ns.swap(0, Ordering::Relaxed)),
            max: Duration::from_nanos(self.max_ns.swap(0, Ordering::Relaxed)),
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct StreamWindow {
    viewers: usize,
    messages: u64,
    bytes: u64,
    total: Duration,
    max: Duration,
}

#[derive(Debug, Default, Clone, Copy)]
struct Stat {
    total: Duration,
    max: Duration,
}

impl Stat {
    fn add(&mut self, d: Duration) {
        self.total += d;
        self.max = self.max.max(d);
    }
}

/// What one row describes, gathered over [`EVERY`].
#[derive(Default)]
struct Window {
    frames: u32,
    emits: u32,
    stages: [Stat; STAGES.len()],
    /// Work (everything but waiting) of the current frame, and of the slowest one.
    frame_work: Duration,
    worst_frame: Duration,
}

pub struct PerfLog {
    out: BufWriter<File>,
    started: Instant,
    window_start: Instant,
    window: Window,
    cpu: Option<(Instant, Duration)>,
    cores: u32,
}

impl PerfLog {
    /// Creates (or replaces) the file and writes the header.
    pub fn create(path: &Path) -> io::Result<Self> {
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)?;
        }
        let mut out = BufWriter::new(File::create(path)?);
        writeln!(out, "{}", header())?;
        out.flush()?;
        let now = Instant::now();
        Ok(Self {
            out,
            started: now,
            window_start: now,
            window: Window::default(),
            cpu: process::cpu_time().map(|t| (now, t)),
            cores: std::thread::available_parallelism().map_or(1, |n| n.get() as u32),
        })
    }

    /// Records the time since `*since` for `stage`, then moves `*since` to now.
    pub fn stage(&mut self, stage: Stage, since: &mut Instant) {
        let now = Instant::now();
        let took = now - *since;
        *since = now;
        self.window.stages[stage as usize].add(took);
        if stage != Stage::Wait {
            self.window.frame_work += took;
        }
    }

    /// One pass of the loop finished.
    pub fn frame_done(&mut self) {
        let w = &mut self.window;
        w.frames += 1;
        w.worst_frame = w.worst_frame.max(w.frame_work);
        w.frame_work = Duration::ZERO;
    }

    pub fn emitted(&mut self) {
        self.window.emits += 1;
    }

    /// Whether [`EVERY`] has passed since the last row.
    pub fn due(&self) -> bool {
        self.window_start.elapsed() >= EVERY
    }

    /// Writes a row and starts the next count. `windows` is how many app windows got the last snapshot.
    pub fn write(&mut self, snap: &Snapshot, windows: usize) {
        let now = Instant::now();
        let span = now - self.window_start;
        let cpu = process::cpu_time();
        let (cpu_pc, cpu_core) = match (self.cpu, cpu) {
            (Some((then, before)), Some(after)) => {
                let share = (after.saturating_sub(before)).as_secs_f64() / (now - then).as_secs_f64().max(1e-9);
                (Some(share * 100.0 / self.cores as f64), Some(share * 100.0))
            }
            _ => (None, None),
        };
        self.cpu = cpu.map(|t| (now, t));
        let snapshot_kb = serde_json::to_vec(snap).map_or(0.0, |v| v.len() as f64 / 1024.0);
        let row = Row {
            clock: process::local_clock(),
            uptime: (now - self.started).as_secs_f64(),
            snap,
            span,
            window: &self.window,
            windows,
            snapshot_kb,
            stream: STREAM.take(),
            cpu_pc,
            cpu_core,
            memory: process::memory(),
        };
        // A full disk shouldn't stop the data loop; the log just stops growing.
        let _ = writeln!(self.out, "{}", row.render()).and_then(|_| self.out.flush());
        self.window = Window::default();
        self.window_start = now;
    }
}

fn header() -> String {
    let mut cols: Vec<String> = [
        "clock", "uptime_s", "source", "session", "cars", "frames_per_s", "emits_per_s", "windows_sent", "snapshot_kb",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    for (_, name) in STAGES {
        cols.push(format!("{name}_avg_ms"));
        cols.push(format!("{name}_max_ms"));
    }
    cols.extend(
        [
            "work_avg_ms",
            "work_max_ms",
            "busy_pc",
            "viewers",
            "stream_msgs_per_s",
            "stream_avg_ms",
            "stream_max_ms",
            "stream_kb_per_s",
            "cpu_pc",
            "cpu_one_core_pc",
            "private_mb",
            "working_set_mb",
        ]
        .iter()
        .map(|s| s.to_string()),
    );
    cols.join(",")
}

struct Row<'a> {
    clock: String,
    uptime: f64,
    snap: &'a Snapshot,
    span: Duration,
    window: &'a Window,
    windows: usize,
    snapshot_kb: f64,
    stream: StreamWindow,
    cpu_pc: Option<f64>,
    cpu_core: Option<f64>,
    memory: Option<(f64, f64)>,
}

fn ms(d: Duration) -> String {
    format!("{:.3}", d.as_secs_f64() * 1000.0)
}

fn opt(v: Option<f64>, digits: usize) -> String {
    v.map_or(String::new(), |v| format!("{v:.digits$}"))
}

impl Row<'_> {
    fn render(&self) -> String {
        let w = self.window;
        let secs = self.span.as_secs_f64().max(1e-9);
        let per_frame = |d: Duration| if w.frames == 0 { Duration::ZERO } else { d / w.frames };
        let source = match self.snap.source {
            Source::None => "none",
            Source::Lmu => "game",
            Source::Demo => "demo",
        };
        let mut cols = vec![
            self.clock.clone(),
            format!("{:.1}", self.uptime),
            source.to_string(),
            self.snap.session.kind.label().to_string(),
            self.snap.vehicles.len().to_string(),
            format!("{:.1}", w.frames as f64 / secs),
            format!("{:.1}", w.emits as f64 / secs),
            self.windows.to_string(),
            format!("{:.1}", self.snapshot_kb),
        ];
        let mut work = Duration::ZERO;
        for (i, (stage, _)) in STAGES.iter().enumerate() {
            let s = w.stages[i];
            cols.push(ms(per_frame(s.total)));
            cols.push(ms(s.max));
            if *stage != Stage::Wait {
                work += s.total;
            }
        }
        let st = self.stream;
        let stream_avg = if st.messages == 0 { Duration::ZERO } else { st.total / st.messages as u32 };
        cols.extend([
            ms(per_frame(work)),
            ms(w.worst_frame),
            // How much of the time the data loop was working rather than waiting for the game.
            format!("{:.1}", work.as_secs_f64() / secs * 100.0),
            st.viewers.to_string(),
            format!("{:.1}", st.messages as f64 / secs),
            ms(stream_avg),
            ms(st.max),
            format!("{:.1}", st.bytes as f64 / 1024.0 / secs),
            opt(self.cpu_pc, 1),
            opt(self.cpu_core, 1),
            opt(self.memory.map(|m| m.0), 1),
            opt(self.memory.map(|m| m.1), 1),
        ]);
        cols.join(",")
    }
}

/// This process's CPU time, memory and the local time.
#[cfg(windows)]
mod process {
    use std::time::Duration;
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
    use windows::Win32::System::SystemInformation::GetLocalTime;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

    fn ticks(t: FILETIME) -> u64 {
        ((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64
    }

    /// Kernel plus user time used so far, by all threads.
    pub fn cpu_time() -> Option<Duration> {
        let (mut created, mut exited, mut kernel, mut user) = Default::default();
        unsafe { GetProcessTimes(GetCurrentProcess(), &mut created, &mut exited, &mut kernel, &mut user).ok()? };
        // FILETIME counts 100 ns steps.
        Some(Duration::from_nanos((ticks(kernel) + ticks(user)) * 100))
    }

    /// Private memory and working set, in MB.
    pub fn memory() -> Option<(f64, f64)> {
        let mut c = PROCESS_MEMORY_COUNTERS_EX { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32, ..Default::default() };
        unsafe {
            GetProcessMemoryInfo(GetCurrentProcess(), &mut c as *mut _ as *mut PROCESS_MEMORY_COUNTERS, c.cb).ok()?;
        }
        let mb = |b: usize| b as f64 / (1024.0 * 1024.0);
        Some((mb(c.PrivateUsage), mb(c.WorkingSetSize)))
    }

    /// The PC's clock, like typeperf's, so the two files line up.
    pub fn local_clock() -> String {
        let t = unsafe { GetLocalTime() };
        format!("{:02}:{:02}:{:02}", t.wHour, t.wMinute, t.wSecond)
    }
}

#[cfg(not(windows))]
mod process {
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    pub fn cpu_time() -> Option<Duration> {
        None
    }

    pub fn memory() -> Option<(f64, f64)> {
        None
    }

    /// Seconds since 1970 (UTC); good enough for lining rows up.
    pub fn local_clock() -> String {
        SystemTime::now().duration_since(UNIX_EPOCH).map_or(String::new(), |d| d.as_secs().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Session, SessionKind};

    #[test]
    fn the_variable_turns_the_log_on_and_picks_the_file() {
        let dir = Path::new("data");
        assert_eq!(path_from(None, dir), None);
        assert_eq!(path_from(Some(""), dir), None);
        assert_eq!(path_from(Some("0"), dir), None);
        assert_eq!(path_from(Some("1"), dir), Some(dir.join("perf.csv")));
        assert_eq!(path_from(Some(" \"C:\\logs\\race.csv\" "), dir), Some(PathBuf::from("C:\\logs\\race.csv")));
    }

    #[test]
    fn rows_have_one_value_per_column() {
        let mut window = Window { frames: 100, emits: 30, ..Default::default() };
        window.stages[Stage::Wait as usize].add(Duration::from_millis(900));
        window.stages[Stage::Parse as usize].add(Duration::from_millis(50));
        window.stages[Stage::Emit as usize].add(Duration::from_millis(50));
        window.worst_frame = Duration::from_millis(7);
        let snap = Snapshot {
            source: Source::Lmu,
            session: Session { kind: SessionKind::Race, ..Default::default() },
            ..Default::default()
        };
        let row = Row {
            clock: "12:00:00".into(),
            uptime: 5.0,
            snap: &snap,
            span: Duration::from_secs(1),
            window: &window,
            windows: 2,
            snapshot_kb: 12.5,
            stream: StreamWindow { viewers: 1, messages: 17, bytes: 61_440, total: Duration::from_millis(17), max: Duration::from_millis(2) },
            cpu_pc: Some(3.24),
            cpu_core: None,
            memory: Some((120.0, 150.0)),
        }
        .render();
        let header = header();
        let names: Vec<&str> = header.split(',').collect();
        let values: Vec<&str> = row.split(',').collect();
        assert_eq!(names.len(), values.len(), "{row}");
        let get = |name: &str| values[names.iter().position(|n| *n == name).unwrap()];
        assert_eq!(get("source"), "game");
        assert_eq!(get("session"), "Race");
        assert_eq!(get("frames_per_s"), "100.0");
        assert_eq!(get("wait_avg_ms"), "9.000");
        // Parse and emit, 100 ms over 100 frames; waiting isn't work.
        assert_eq!(get("work_avg_ms"), "1.000");
        assert_eq!(get("work_max_ms"), "7.000");
        assert_eq!(get("busy_pc"), "10.0");
        assert_eq!(get("stream_msgs_per_s"), "17.0");
        assert_eq!(get("stream_avg_ms"), "1.000");
        assert_eq!(get("stream_kb_per_s"), "60.0");
        assert_eq!(get("cpu_pc"), "3.2");
        assert_eq!(get("cpu_one_core_pc"), "");
    }

    #[test]
    fn the_log_times_stages_and_writes_rows() {
        let dir = std::env::temp_dir().join(format!("mulsanne-perf-{}", std::process::id()));
        let path = dir.join("perf.csv");
        let mut log = PerfLog::create(&path).unwrap();
        let mut t = Instant::now();
        std::thread::sleep(Duration::from_millis(5));
        log.stage(Stage::Parse, &mut t);
        log.frame_done();
        assert!(log.window.worst_frame >= Duration::from_millis(5));
        assert!(!log.due());
        // Pretend the five seconds have passed.
        log.window_start -= EVERY;
        assert!(log.due());
        log.write(&Snapshot::default(), 1);
        assert_eq!(log.window.frames, 0, "a written row starts a new count");
        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2, "{text}");
        assert_eq!(lines[1].split(',').count(), lines[0].split(',').count());
        if cfg!(windows) {
            // This process's own numbers are filled in.
            let cols: Vec<&str> = lines[0].split(',').collect();
            let vals: Vec<&str> = lines[1].split(',').collect();
            let get = |name: &str| vals[cols.iter().position(|n| *n == name).unwrap()];
            assert!(get("private_mb").parse::<f64>().unwrap() > 0.0);
            assert!(!get("cpu_pc").is_empty());
        }
        drop(log);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
