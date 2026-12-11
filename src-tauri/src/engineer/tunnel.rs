//! A Cloudflare quick tunnel: a public `https://….trycloudflare.com` address
//! that forwards to the engineer server on this PC, so a friend can open the
//! dashboard from anywhere without port forwarding or a Cloudflare account.
//!
//! The tunnel is Cloudflare's own `cloudflared` program, which the user
//! installs once (`winget install Cloudflare.cloudflared`). This runs it,
//! reads the address it prints, and stops it again. On Windows the process
//! is tied to the app (a job object), so it also ends if the app crashes.

use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// What to tell a user who doesn't have cloudflared yet.
pub const INSTALL_HINT: &str =
    "Couldn't find cloudflared, which makes the share link. Install it with `winget install Cloudflare.cloudflared`, then restart Mulsanne.";

/// How long to wait for the tunnel to come up.
const START_TIMEOUT: Duration = Duration::from_secs(40);
/// Lines of cloudflared's log kept for error messages.
const KEEP_ERRORS: usize = 3;

/// Finds the cloudflared program: `configured` if given, then the folders
/// on PATH, then where the Windows installer puts it (an app started from
/// the Start menu may have a PATH from before the install).
pub fn find(configured: Option<&Path>) -> Result<PathBuf, String> {
    find_in(configured, std::env::var_os("PATH"), &install_dirs())
}

fn install_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for var in ["ProgramFiles(x86)", "ProgramFiles"] {
        if let Some(base) = std::env::var_os(var) {
            dirs.push(PathBuf::from(base).join("cloudflared"));
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        dirs.push(PathBuf::from(local).join("Microsoft").join("WinGet").join("Links"));
    }
    dirs
}

const EXE: &str = if cfg!(windows) { "cloudflared.exe" } else { "cloudflared" };

fn find_in(configured: Option<&Path>, path: Option<OsString>, extra: &[PathBuf]) -> Result<PathBuf, String> {
    if let Some(exe) = configured {
        return if exe.is_file() {
            Ok(exe.to_path_buf())
        } else {
            Err(format!("cloudflared isn't at {}. {INSTALL_HINT}", exe.display()))
        };
    }
    let on_path = path.map(|p| std::env::split_paths(&p).collect::<Vec<_>>()).unwrap_or_default();
    on_path
        .iter()
        .chain(extra)
        .map(|dir| dir.join(EXE))
        .find(|exe| exe.is_file())
        .ok_or_else(|| INSTALL_HINT.to_string())
}

/// The tunnel's public address, if this line of cloudflared's log has it.
/// Cloudflare's own API address (`api.trycloudflare.com`, in error lines)
/// doesn't count.
pub fn tunnel_url(line: &str) -> Option<String> {
    let start = line.find("https://")?;
    let rest = &line[start..];
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | ':' | '/')))
        .unwrap_or(rest.len());
    let url = rest[..end].trim_end_matches('/');
    let name = url.strip_prefix("https://")?.strip_suffix(".trycloudflare.com")?;
    let ok = !name.is_empty() && name != "api" && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    ok.then(|| url.to_string())
}

/// Whether cloudflared says the tunnel is connected to Cloudflare.
fn is_ready(line: &str) -> bool {
    line.contains("Registered tunnel connection")
}

/// The message of an error line (`… ERR failed to …`), without the timestamp.
fn error_of(line: &str) -> Option<&str> {
    let (_, msg) = line.split_once(" ERR ")?;
    Some(msg.trim())
}

enum Event {
    Url(String),
    Ready,
    Error(String),
    /// The log ended: cloudflared exited.
    Closed,
}

/// A running tunnel. Dropping it stops cloudflared.
pub struct Tunnel {
    pub url: String,
    child: Child,
    #[cfg(windows)]
    _job: Option<job::Job>,
}

impl Tunnel {
    /// Starts cloudflared for the server at `local_url` (e.g.
    /// `http://127.0.0.1:7878`) and waits until the tunnel works.
    /// This blocks for a few seconds; call it off the async runtime.
    pub fn start(exe: &Path, local_url: &str) -> Result<Tunnel, String> {
        let mut cmd = Command::new(exe);
        cmd.args(["tunnel", "--no-autoupdate", "--url", local_url]);
        Self::run(cmd, START_TIMEOUT)
    }

    fn run(mut cmd: Command, timeout: Duration) -> Result<Tunnel, String> {
        cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            /// Without this a console window pops up next to the app.
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = cmd.spawn().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                INSTALL_HINT.to_string()
            } else {
                format!("Couldn't start cloudflared: {e}")
            }
        })?;
        #[cfg(windows)]
        let job = job::Job::for_child(&child);

        // cloudflared logs to stderr. Both pipes are read to the end, or the
        // program would stall once a pipe's buffer is full.
        let (tx, rx) = mpsc::channel();
        if let Some(out) = child.stdout.take() {
            watch(out, tx.clone(), false);
        }
        if let Some(err) = child.stderr.take() {
            watch(err, tx, true);
        }

        let deadline = Instant::now() + timeout;
        let mut url = None;
        let mut errors: Vec<String> = Vec::new();
        let failed = loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match rx.recv_timeout(left) {
                Ok(Event::Url(u)) => url = Some(u),
                Ok(Event::Ready) if url.is_some() => break None,
                Ok(Event::Ready) => {}
                Ok(Event::Error(e)) => {
                    errors.push(e);
                    if errors.len() > KEEP_ERRORS {
                        errors.remove(0);
                    }
                }
                Ok(Event::Closed) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                    break Some(match errors.last() {
                        Some(e) => format!("cloudflared stopped: {e}"),
                        None => "cloudflared stopped before the link was ready.".to_string(),
                    })
                }
                // The address alone usually works, even if the "connected" line didn't show.
                Err(mpsc::RecvTimeoutError::Timeout) if url.is_some() => break None,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    break Some(format!(
                        "cloudflared didn't make a link within {} s. Check the internet connection and try again.",
                        timeout.as_secs()
                    ))
                }
            }
        };
        if let Some(message) = failed {
            let _ = child.kill();
            let _ = child.wait();
            return Err(message);
        }
        Ok(Tunnel {
            url: url.expect("set before success"),
            child,
            #[cfg(windows)]
            _job: job,
        })
    }

    /// Whether cloudflared is still running.
    pub fn is_running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    pub fn stop(self) {
        drop(self);
    }

    #[cfg(test)]
    pub(super) fn pid(&self) -> u32 {
        self.child.id()
    }

    #[cfg(test)]
    pub(super) fn kill_for_test(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// How long to keep checking that a new link works.
pub const CHECK_TIMEOUT: Duration = Duration::from_secs(90);
const CHECK_EVERY: Duration = Duration::from_secs(3);

/// Waits until the tunnel answers from the internet: the public address
/// resolves and `/health` comes back through Cloudflare. A brand-new address
/// takes a while to appear in DNS, and a browser that asks too early can
/// remember "not found" for minutes, so the link is only called ready once
/// this passes. It looks the address up through Cloudflare's public DNS, not
/// this PC's, so the check itself never caches a failure here.
pub async fn wait_until_reachable(public_url: &str, token: &str) -> bool {
    let (public_url, token) = (public_url.to_string(), token.to_string());
    poll_until(CHECK_EVERY, CHECK_TIMEOUT, || reachable(public_url.clone(), token.clone())).await
}

/// Runs `probe` every `every` until it says yes or `timeout` passes.
async fn poll_until<F, Fut>(every: Duration, timeout: Duration, mut probe: F) -> bool
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        if probe().await {
            return true;
        }
        if tokio::time::Instant::now() + every > deadline {
            return false;
        }
        tokio::time::sleep(every).await;
    }
}

async fn reachable(public_url: String, token: String) -> bool {
    let Some(host) = public_url.strip_prefix("https://").map(str::to_string) else { return false };
    let Ok(client) = http_client(None) else { return false };
    let Some(ip) = resolve_publicly(&client, &host).await else { return false };
    let Ok(client) = http_client(Some((&host, std::net::SocketAddr::new(ip, 443)))) else { return false };
    let health = format!("{public_url}/health?t={token}");
    matches!(client.get(health).send().await, Ok(res) if res.status().is_success())
}

fn http_client(pin: Option<(&str, std::net::SocketAddr)>) -> Result<reqwest::Client, reqwest::Error> {
    if rustls::crypto::CryptoProvider::get_default().is_none() {
        let _ = rustls::crypto::ring::default_provider().install_default();
    }
    let mut builder = reqwest::Client::builder().timeout(Duration::from_secs(8));
    if let Some((host, addr)) = pin {
        builder = builder.resolve(host, addr);
    }
    builder.build()
}

/// Looks `host` up with Cloudflare's DNS-over-HTTPS service.
async fn resolve_publicly(client: &reqwest::Client, host: &str) -> Option<std::net::IpAddr> {
    let res = client
        .get(format!("https://cloudflare-dns.com/dns-query?name={host}&type=A"))
        .header("accept", "application/dns-json")
        .send()
        .await
        .ok()?;
    first_address(&res.text().await.ok()?)
}

/// The first IPv4 address in a DNS-over-HTTPS JSON answer.
fn first_address(json: &str) -> Option<std::net::IpAddr> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    v["Answer"].as_array()?.iter().filter(|a| a["type"] == 1).find_map(|a| a["data"].as_str()?.parse().ok())
}

/// Reads a pipe line by line on its own thread, reporting what matters.
fn watch(pipe: impl Read + Send + 'static, tx: mpsc::Sender<Event>, report_close: bool) {
    std::thread::spawn(move || {
        for line in BufReader::new(pipe).lines() {
            let Ok(line) = line else { break };
            let event = if let Some(url) = tunnel_url(&line) {
                Event::Url(url)
            } else if is_ready(&line) {
                Event::Ready
            } else if let Some(e) = error_of(&line) {
                Event::Error(e.to_string())
            } else {
                continue;
            };
            // Nobody listens once the tunnel is up; keep reading anyway.
            let _ = tx.send(event);
        }
        if report_close {
            let _ = tx.send(Event::Closed);
        }
    });
}

#[cfg(windows)]
mod job {
    //! A Windows "job object" set to end its processes when it is closed.
    //! Windows closes it when the app exits, however it exits, so
    //! cloudflared never outlives the app.

    use std::os::windows::io::AsRawHandle;
    use std::process::Child;

    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    pub struct Job(HANDLE);

    // The handle is only closed, once, in `drop`; any thread may do that.
    unsafe impl Send for Job {}
    unsafe impl Sync for Job {}

    impl Job {
        /// `None` if Windows refuses; the tunnel then still stops with the
        /// share, just not on a crash.
        pub fn for_child(child: &Child) -> Option<Job> {
            // SAFETY: plain Win32 calls on handles we own; `info` outlives the call.
            unsafe {
                let job = Job(CreateJobObjectW(None, PCWSTR::null()).ok()?);
                let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                SetInformationJobObject(
                    job.0,
                    JobObjectExtendedLimitInformation,
                    &info as *const _ as *const std::ffi::c_void,
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                )
                .ok()?;
                AssignProcessToJobObject(job.0, HANDLE(child.as_raw_handle())).ok()?;
                Some(job)
            }
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            // SAFETY: the handle came from CreateJobObjectW and is closed only here.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A tunnel run by the stand-in below, acting out `scenario`.
    pub(in crate::engineer) fn fake(scenario: &str) -> Result<Tunnel, String> {
        Tunnel::run(stand_in(scenario), Duration::from_secs(20))
    }

    /// cloudflared 2026.12.0's log when a quick tunnel starts (trimmed).
    const STARTED: &str = "\
2026-12-11T01:02:47Z INF Thank you for trying Cloudflare Tunnel. Doing so, without a Cloudflare account, is a quick way to experiment and try it out. However, be aware that these account-less Tunnels have no uptime guarantee, are subject to the Cloudflare Online Services Terms of Use (https://www.cloudflare.com/website-terms/), and Cloudflare reserves the right to investigate your use of Tunnels for violations of such terms. If you intend to use Tunnels in production you should use a pre-created named tunnel by following: https://developers.cloudflare.com/cloudflare-one/connections/connect-apps
2026-12-11T01:02:47Z INF Requesting new quick Tunnel on trycloudflare.com...
2026-12-11T01:02:51Z INF +--------------------------------------------------------------------------------------------+
2026-12-11T01:02:51Z INF |  Your quick Tunnel has been created! Visit it at (it may take some time to be reachable):  |
2026-12-11T01:02:51Z INF |  https://therapeutic-carnival-lean-slot.trycloudflare.com                                  |
2026-12-11T01:02:51Z INF +--------------------------------------------------------------------------------------------+
2026-12-11T01:02:51Z INF Settings: map[ha-connections:1 no-autoupdate:true url:http://127.0.0.1:7899]
2026-12-11T01:02:52Z INF Starting metrics server on 127.0.0.1:20241/metrics
2026-12-11T01:02:52Z INF |  Cloudflare API    api.cloudflare.com:443     PASS    API is reachable              |
2026-12-11T01:02:52Z INF Registered tunnel connection connIndex=0 connection=2ad6460e-d26e-4008-895c-0384881e5189 event=0 ip=198.41.192.107 location=mrs01 protocol=quic";

    /// cloudflared's log when Cloudflare refuses a new quick tunnel.
    const REFUSED: &str = "\
2026-12-11T01:10:02Z INF Requesting new quick Tunnel on trycloudflare.com...
2026-12-11T01:10:03Z ERR failed to request quick Tunnel: Post \"https://api.trycloudflare.com/tunnel\": dial tcp: lookup api.trycloudflare.com: no such host";

    #[test]
    fn reads_the_address_from_real_output() {
        let urls: Vec<_> = STARTED.lines().filter_map(tunnel_url).collect();
        assert_eq!(urls, ["https://therapeutic-carnival-lean-slot.trycloudflare.com"]);
        assert!(STARTED.lines().last().is_some_and(is_ready));
        assert_eq!(STARTED.lines().filter(|l| is_ready(l)).count(), 1);
    }

    #[test]
    fn cloudflares_own_addresses_are_not_the_tunnel() {
        assert_eq!(REFUSED.lines().filter_map(tunnel_url).count(), 0);
        assert_eq!(tunnel_url("see https://trycloudflare.com/"), None);
        assert_eq!(tunnel_url("https://evil.example.com/?x=a.trycloudflare.com"), None);
        assert_eq!(tunnel_url("https://a-b-1.trycloudflare.com/").as_deref(), Some("https://a-b-1.trycloudflare.com"));
    }

    #[test]
    fn reads_a_public_dns_answer() {
        let found = r#"{"Status":0,"Answer":[{"name":"a.trycloudflare.com","type":5,"data":"x.cdn."},{"name":"a.trycloudflare.com","type":1,"TTL":300,"data":"104.16.230.132"}]}"#;
        assert_eq!(first_address(found), Some("104.16.230.132".parse().unwrap()));
        assert_eq!(first_address(r#"{"Status":3,"Authority":[]}"#), None, "not in DNS yet");
        assert_eq!(first_address("not json"), None);
    }

    #[tokio::test]
    async fn keeps_checking_until_the_link_works() {
        let tries = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let t = tries.clone();
        let ok = poll_until(Duration::from_millis(10), Duration::from_secs(2), move || {
            let n = t.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            async move { n >= 2 }
        })
        .await;
        assert!(ok);
        assert_eq!(tries.load(std::sync::atomic::Ordering::Relaxed), 3);

        let started = Instant::now();
        assert!(!poll_until(Duration::from_millis(20), Duration::from_millis(100), || async { false }).await);
        assert!(started.elapsed() < Duration::from_secs(1), "gives up after the timeout");
    }

    #[test]
    fn reads_error_lines() {
        let errors: Vec<_> = REFUSED.lines().filter_map(error_of).collect();
        assert_eq!(errors.len(), 1);
        assert!(errors[0].starts_with("failed to request quick Tunnel"), "{}", errors[0]);
        assert_eq!(error_of(STARTED.lines().next().unwrap()), None);
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mulsanne-tunnel-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn finds_cloudflared_on_path_or_in_the_install_folder() {
        let empty = temp_dir("empty");
        let installed = temp_dir("installed");
        std::fs::write(installed.join(EXE), b"").unwrap();

        let path = std::env::join_paths([&empty, &installed]).unwrap();
        assert_eq!(find_in(None, Some(path), &[]).unwrap(), installed.join(EXE), "on PATH");
        let path = std::env::join_paths([&empty]).unwrap();
        assert_eq!(find_in(None, Some(path), std::slice::from_ref(&installed)).unwrap(), installed.join(EXE), "install folder");
        let set = installed.join(EXE);
        assert_eq!(find_in(Some(&set), None, &[]).unwrap(), set, "a set path");
    }

    #[test]
    fn a_missing_cloudflared_says_how_to_install_it() {
        let empty = temp_dir("missing");
        let path = std::env::join_paths([&empty]).unwrap();
        let err = find_in(None, Some(path), std::slice::from_ref(&empty)).unwrap_err();
        assert!(err.contains("winget install Cloudflare.cloudflared"), "{err}");

        let err = find_in(Some(&empty.join("nope.exe")), None, &[]).unwrap_err();
        assert!(err.contains("nope.exe") && err.contains("winget"), "{err}");

        let err = Tunnel::start(&empty.join("nope.exe"), "http://127.0.0.1:1").err().unwrap();
        assert!(err.contains("winget"), "{err}");
    }

    // The lifecycle tests run a stand-in for cloudflared: this test program
    // itself, running only `stand_in` below, which acts out a scenario.

    const SCENARIO: &str = "MULSANNE_FAKE_CLOUDFLARED";

    fn stand_in(scenario: &str) -> Command {
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.args(["engineer::tunnel::tests::act_as_cloudflared", "--exact", "--ignored", "--nocapture", "--test-threads=1"]);
        cmd.env(SCENARIO, scenario);
        cmd
    }

    #[test]
    #[ignore = "only runs as the stand-in for cloudflared"]
    fn act_as_cloudflared() {
        let log = |line: &str| eprintln!("2026-12-11T01:00:00Z {line}");
        match std::env::var(SCENARIO).as_deref() {
            Ok("works") => {
                for line in STARTED.lines() {
                    eprintln!("{line}");
                }
                std::thread::sleep(Duration::from_secs(60));
            }
            Ok("fails") => {
                log("INF Requesting new quick Tunnel on trycloudflare.com...");
                log("ERR failed to request quick Tunnel: 429 Too Many Requests");
                std::process::exit(1);
            }
            Ok("hangs") => std::thread::sleep(Duration::from_secs(60)),
            _ => {}
        }
    }

    #[test]
    fn starts_reports_the_address_and_stops() {
        let mut tunnel = Tunnel::run(stand_in("works"), Duration::from_secs(20)).unwrap();
        assert_eq!(tunnel.url, "https://therapeutic-carnival-lean-slot.trycloudflare.com");
        assert!(tunnel.is_running());
        let pid = tunnel.child.id();
        tunnel.stop();
        assert!(!process_alive(pid), "the stand-in should be gone after stop");
    }

    #[test]
    fn reports_why_cloudflared_failed() {
        let err = Tunnel::run(stand_in("fails"), Duration::from_secs(20)).err().unwrap();
        assert!(err.contains("429 Too Many Requests"), "{err}");
    }

    #[test]
    fn gives_up_when_no_link_comes() {
        let started = Instant::now();
        let err = Tunnel::run(stand_in("hangs"), Duration::from_secs(2)).err().unwrap();
        assert!(err.contains("didn't make a link"), "{err}");
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[cfg(windows)]
    pub(in crate::engineer) fn process_alive(pid: u32) -> bool {
        let out = Command::new("tasklist").args(["/FI", &format!("PID eq {pid}"), "/NH"]).output().unwrap();
        String::from_utf8_lossy(&out.stdout).contains(&pid.to_string())
    }

    #[cfg(not(windows))]
    pub(in crate::engineer) fn process_alive(pid: u32) -> bool {
        Path::new(&format!("/proc/{pid}")).exists()
    }
}
