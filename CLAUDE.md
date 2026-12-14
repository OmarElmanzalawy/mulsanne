# CLAUDE.md

Context for Claude sessions in this repo. Keep it short and current; update the **Progress** section after each subphase.

## What this is

A fork of **Mulsanne** (Tauri 2 + Rust + Svelte 5 + SQLite), an overlay and telemetry app for Le Mans Ultimate (LMU). Upstream: `github.com/fstabber/mulsanne`.

**The fork's goal:** a friend acts as a virtual race engineer over Discord. The app will serve its own view-only **engineer dashboard**:
- an HTTP + WebSocket server inside the app
- shared through a **Cloudflare quick tunnel**, with a secret token in the link
- the dashboard reuses the HUD widgets and adds a **sector board** (every car's S1/S2/S3, last and best), a compare-with-driver view, and AI/Human badges

Two-way pit calls are out of scope for now.

- Full phased plan, with tests per subphase: [docs/engineer-plan.md](docs/engineer-plan.md)
- Architecture diagram: [docs/engineer-architecture.html](docs/engineer-architecture.html)

## Working with the user

- The user has **no Rust experience**. Explain Rust changes in plain terms, and give exact commands to run (PowerShell).
- Every subphase ends with **automatic tests** (Claude runs them) and **manual test steps** for the user (exact clicks and commands). Wait for the user's OK, then make one conventional commit per subphase (`feat:`, `fix:`, `chore:`; release-please reads them).
- The user's PowerShell sometimes misbehaves; when asked, give **cmd.exe** equivalents (`set "VAR=1"`, `cd /d …`).
- Don't change the existing mulsanne.xyz live share (`live_share.rs`).

## Architecture (existing app)

- `src-tauri/src/lmu/`: reads LMU shared memory (`LMU_Data`) and parses it into a `Snapshot`.
  - `layout.rs` has the raw structs. `VehicleScoring` already contains `best_sector1/2`, `last_sector1/2`, `cur_sector1/2`, `best_lap_sector1/2`, `control`, `steam_id`.
  - S2 values are cumulative (S1 + S2); S3 = lap − S2.
- `src-tauri/src/model.rs`: the `Snapshot` sent to the UI (serde camelCase). TS mirror: `src/lib/types.ts`.
- `src-tauri/src/engine.rs` `run_loop`: game or demo → `Recorder` (`recorder.rs`: laps, delta, strategy) → emits a `snapshot` event at `emit_hz` → stores `Shared.latest`.
- `src-tauri/src/db.rs`: SQLite `laps.db` (laps, 30 Hz traces, track maps, results). Dev builds use a separate `…\xyz.mulsanne\dev` data folder.
- `src-tauri/src/live_share.rs`: the upstream live share. Sends a trimmed `frame()` to `api.mulsanne.xyz` once a second; the viewer page is upstream's, not in this repo.
- `src-tauri/src/demo.rs` `DemoSim`: a simulated Le Mans grid. Turn it on with **Demo data** on the Live page; use it for tests and manual checks without the game.
- Frontend: `src/main.ts` mounts `#overlay` → `src/overlay/` (HUD widgets in `overlay/widgets/`) or the companion (`src/companion/pages/`).
  - Widgets read data through `useLive()`. `provideLive()` (`src/lib/live.svelte.ts`) swaps the source.
  - Widget defaults: `WIDGETS` in `src/lib/config.svelte.ts`.
- Browser preview without Tauri: `pnpm dev` with `src/dev/mock.ts`. It needs fixtures from `cargo run --example export_fixtures -- ../src/dev/fixtures` (run from `src-tauri`).
- Probe tools for a running game: `src-tauri/examples/field_probe.rs` and `lmu_probe.rs`.

## Commands

| What | Command |
|---|---|
| Rust tests | `cargo test --manifest-path src-tauri/Cargo.toml --lib` |
| TS logic tests | `pnpm test` (Node ≥ 22.18; imports `.ts` directly) |
| Type check | `pnpm check` (1 existing a11y warning in `Companion.svelte` is expected) |
| Run the app | `pnpm tauri dev` |
| Installer | `pnpm tauri build` |
| Engineer page with demo data (no app) | `pnpm build`, then in `src-tauri`: `cargo run --example engineer_demo` |
| Performance log | set `MULSANNE_PERF` to a file path (or `1` for `perf.csv` in the data folder) before starting the app; `src-tauri/src/perf.rs` |

Environment: Windows 11, PowerShell. Tools: Node 26, pnpm 12, Rust stable MSVC, cloudflared, Visual Studio with the C++ workload. If a tool isn't found right after an install, reload PATH: `$env:Path = [Environment]::GetEnvironmentVariable('Path','Machine') + ';' + [Environment]::GetEnvironmentVariable('Path','User')`.

This machine's quirks:
- Cargo's package downloads stall when HTTP/2 multiplexing is on. Set `CARGO_HTTP_MULTIPLEXING=false` before any `cargo` command that downloads packages.
- 16 GB of RAM. The first build once ran out of memory, but only because WinDirStat was running at the same time; memory is normally fine. If a build fails with out-of-memory, retry with `-j 2` and `CARGO_PROFILE_DEV_DEBUG=0`. Run long Rust builds from **Bash** with output sent to a log file, as:
  `export PATH="$HOME/.cargo/bin:$PATH" CARGO_HTTP_MULTIPLEXING=false; cargo test --manifest-path src-tauri/Cargo.toml --lib`
- On Windows, connecting to a closed localhost port takes ~2 s (refused connections are retried), so tests that check "nothing listens" are slow by design.
- A full Rust build took about 4½ minutes at `-j 2`. Later builds are incremental.

Baseline (unchanged code, 2026-12-10):
- `pnpm test`: 20 pass, 3 skipped (Linux-only)
- `pnpm check`: 0 errors
- `cargo test --lib`: 50 pass

## Progress

- [x] Plan approved
- [x] 0.1 Toolchain installed and baseline tests pass
- [x] 0.2 Run the app from source
- [x] 0.3 Disable upstream auto-updates (`UPDATES_ENABLED` in `src/lib/updater.svelte.ts`; guarded by `tests/fork.test.mjs`)
- [x] Phase 1: sector data and driver kind — 1.1 (`sectors.rs`, `DriverKind`), 1.2 (demo `SplitClock`, mixed field), 1.3 (`SectorTracker` in `Shared.sectors`)
- [x] Phase 2: engineer server
  - [x] 2.1 axum server in `src-tauri/src/engineer/` (127.0.0.1:7878, fresh token per start, `?t=` or 401, `/health`); `EngineerShare` in `AppState`. Temporary dev hook: dev build + env `MULSANNE_ENGINEER=1` starts it and prints the URL
  - [x] 2.2 `/ws` streams built in `engineer/stream.rs`: `fast` (15/s, `player` + `timing`) and `slow` (2/s, session, field, strategy, `sectors` with new laps per viewer). Car/lap lists are tables `{fields, rows}`. Stopping closes open streams (close code 4000). Temporary `/raw` page shows the stream
  - [x] 2.3 `engineer/api.rs`: `/api/sectors` (full history), `/api/track-map` (current track), `/api/laps` (your laps, this track + car), `/api/laps/{id}/trace`. DB reads via `spawn_blocking`
- [x] Phase 3: engineer web page
  - [x] 3.1 `engineer.html` + `src/engineer/` (`merge.ts` pure logic tested in `tests/engineer-merge.test.mjs`; `stream.svelte.ts` connection/status; `bridge.ts` answers widget Tauri calls via `mockIPC`). Served at `/` by `engineer/page.rs` (rust-embed of `../dist`, no token: token is in `#t=`). Vite forwards `/ws` `/api` `/health` in `pnpm dev`. `cargo run --example engineer_demo` serves it with demo data, no app needed
  - [x] 3.2 widget grid: `src/engineer/layout.ts` (sections + option overrides, checked by `tests/engineer-layout.test.mjs`), `Fit.svelte` shrinks wide widgets on phones, units switch in the header (localStorage). `engineer_demo` takes a port argument
  - [x] 3.3 sector board and compare: pure logic in `src/lib/sectors.ts` (`tests/sectors.test.mjs`); `SectorBoard`, `SectorCompare` (+ `SectorChart` SVG trend), `DriverBadge` in `src/engineer/`. `Fit.svelte` clips until measured so phones don't zoom the page out
  - [x] 3.4 lap history: `LapHistory.svelte` (lap list from `/api/laps`, A/B overlay with the companion's `TraceChart` + `align`), picking logic in `src/engineer/laps.ts` (`tests/engineer-laps.test.mjs`), fetch helper `src/engineer/http.ts`
- [x] Phase 4: Cloudflare tunnel and Share card
  - [x] 4.1 `engineer/tunnel.rs`: finds cloudflared (PATH, then `Program Files (x86)\cloudflared`, or `MULSANNE_CLOUDFLARED`), runs a quick tunnel, reads the `trycloudflare.com` address, waits for "Registered tunnel connection". A Windows job object ends cloudflared with the app, even on a crash. Tests use the test binary as a stand-in cloudflared. `EngineerShare::open_tunnel`; `EngineerStatus.link()`. Dev hook `MULSANNE_ENGINEER=tunnel`; `engineer_demo -- 7879 --tunnel`. A new address can take ~30 s to resolve, and opening it too early gets cached as "not found"
  - [x] 4.2 Share card: `src/companion/components/EngineerShare.svelte` on the Live page (Start/Stop, Copy, Open = local link, viewer count polled every 2 s, errors). Commands `engineer_share_start/stop/status/open`; event `engineer-share-changed`. `start_public` runs server + tunnel or nothing; `wait_until_reachable` checks the link through Cloudflare DNS-over-HTTPS (never this PC's DNS) before `linkReady`. Server counts viewers. Mock: `?engineer`, `?engineer=fail`. Dev hook removed
  - [x] 4.3 safety and cleanup: `MAX_VIEWERS` 5 (sixth gets close 4001, page shows Full and retries every 15 s); closes wait for the viewer's reply so codes survive Cloudflare; stop ends the server before the tunnel (+0.5 s); `RunEvent::Exit` stops the share. `engineer_demo --stop-after N`. `tests/engineer-merge.test.mjs` checks the page's close codes and cap against `server.rs`
- [ ] Phase 5: real-game checks (5.1, 5.2)
  - 5.1 in progress. `field_probe` prints every car's driver fields and sectors (raw and as the page splits them). Offline AI all report `control` 1, `steamId` 0
  - Race lag: `perf.rs` log (loop steps, stream, own CPU/memory, one row per 5 s) plus `typeperf`. Release build: the app's own process ~1% CPU; its WebView2 windows ~22%, because the hidden HUD kept running. Fixed: windows listen per window (`startLive`), `engine.rs` `Audience` sends snapshots only to a shown overlay (or the layout editor) and a non-minimised companion; `Overlay.svelte` drops its widgets when Show overlay is off. WebView2 22% → 7.5% with Discord sharing, no stutter
