# Race Engineer Dashboard: phased implementation plan

## Context

Your friend follows your Le Mans Ultimate sessions through Mulsanne's live share. That page (`mulsanne.xyz/live`) is limited, and it isn't in this repo:
- it updates once a second
- it gets a trimmed copy of the data (`frame()` in `src-tauri/src/live_share.rs`)
- it has no sector times and no history

**Goal:** the app serves its own **view-only engineer dashboard**.
- An HTTP + WebSocket server inside the Mulsanne app streams the full telemetry.
- A **Cloudflare quick tunnel** gives your friend an HTTPS link with a secret token, pasted into Discord each session.
- The page reuses the existing HUD widgets, and adds a **sector board** (every car's S1/S2/S3, last and best) with a **compare-with-driver** view and **AI / Human badges**.
- The existing mulsanne.xyz share is not touched.
- Out of scope for now: two-way pit calls.

**How we work, given no Rust experience:**
- I write all the code and run the automatic tests at the end of every subphase.
- You do a short manual check, using exact commands I'll give you.
- Each subphase ends in its own git commit, after your OK. Every step can be undone.

**Test commands used throughout** (from CI, `.github/workflows/check.yml`):
- `cargo test --manifest-path src-tauri/Cargo.toml --lib` runs the Rust unit tests. They live in `#[cfg(test)] mod tests` blocks inside each `.rs` file.
- `pnpm test` runs the TypeScript logic tests (`node --test tests/*.test.mjs`).
- `pnpm check` runs the Svelte/TypeScript type check.

**Testing without the game:** the **Demo data** switch on the Live page (`demo.rs` `DemoSim`) feeds a simulated Le Mans grid through the same pipeline. Almost every manual test uses it; only Phase 5 needs LMU running.

---

## Phase 0: Tooling and baseline

Findings: Rust, pnpm and the MSVC C++ build tools are missing. Node is 22.1, but the tests import `.ts` files directly, which needs Node 22.18 or newer (CI uses current LTS).

### 0.1 Install the toolchain (you run these; I give you the exact commands)
- Visual Studio 2022 Build Tools with the "Desktop development with C++" workload (`winget install Microsoft.VisualStudio.2022.BuildTools`, with the workload added).
- Rust: `winget install Rustlang.Rustup`, which sets up the stable MSVC toolchain.
- Node LTS (`winget install OpenJS.NodeJS.LTS`), then `corepack enable` for pnpm.
- `cloudflared` (`winget install Cloudflare.cloudflared`). Not needed until Phase 4, but it's easiest to install now.
- `pnpm install` in the repo.
- **Automatic (me):** `cargo --version`, `pnpm --version`, `node --version`, `cloudflared --version`; then `pnpm check`, `pnpm test` and `cargo test --lib` all pass on unchanged code. That's the baseline.
- **Manual (you):** none beyond running the installers. The first `cargo test` compiles everything and takes about 5–10 minutes.

### 0.2 Run the app from source
- `pnpm tauri dev`. Dev builds keep their own data folder (`…\xyz.mulsanne\dev`), so your installed app's laps are safe.
- Generate the browser-preview fixtures: `cargo run --example export_fixtures -- ../src/dev/fixtures`, run from `src-tauri`.
- **Automatic:** `pnpm build` succeeds, and the fixtures file exists.
- **Manual:**
  1. The companion window opens.
  2. Turn on **Demo data** on the Live page.
  3. The HUD shows moving cars.
  4. `pnpm dev`, then open `http://localhost:1420`: the browser preview shows demo data.

### 0.3 Fork hygiene: stop upstream auto-updates replacing your build
- Turn off the updater check in `src/lib/updater.svelte.ts` (`checkForUpdate`).
- Set `createUpdaterArtifacts: false` in `src-tauri/tauri.conf.json`, so `pnpm tauri build` works without upstream's signing key.
- Point `latest_release` in `src-tauri/src/commands.rs` at your fork, or turn it off.
- **Automatic:** `pnpm check`, `cargo test --lib`, and `pnpm tauri build` produces an installer.
- **Manual:** launch the app; there's no "update available" prompt, and Settings still shows the version.

---

## Phase 1: Sector data and driver type in the backend (Rust, no UI yet)

### 1.1 Read the extra fields and split sectors
- In `src-tauri/src/lmu/mod.rs` `parse_vehicle`: read `best_lap_sector1/2` and `steam_id` (already in `layout.rs` `VehicleScoring`) into `Vehicle` in `src-tauri/src/model.rs`.
- Add a `driver_kind` field (`player | ai | human | unknown`), worked out from `control` (0 = you, 1 = local AI, 2 = remote) and `steam_id` (non-zero means human).
- Add helpers that turn the game's cumulative S2 into separate S1/S2/S3, with S3 = lap − S2. Values of 0 or −1 become "no time".
- **Automatic:** new unit tests with made-up `VehicleScoring` values:
  - cumulative → split
  - S3 calculation
  - missing values
  - every `control` / `steam_id` combination for `driver_kind`
- **Manual:** none (no visible change). I'll show you the test output and explain it.

### 1.2 Demo data gets real sector times and a mix of drivers
- `src-tauri/src/demo.rs`: opponents get believable best, last and current sectors as they cross each split. Some are marked AI and some human, so the badges can be tested without the game.
- **Automatic:** a demo test runs the sim for several laps, then checks:
  - every car has sectors
  - S1 + S2 + S3 ≈ lap time
  - both AI and human cars exist
  - the existing tests still pass, including `frames_fit_the_server_limit_with_a_full_grid` in `live_share.rs`
- **Manual:** turn on Demo data; the HUD Standings and Lap Timing still work as before.

### 1.3 Session sector history
- New `src-tauri/src/sectors.rs` `SectorTracker`:
  - watches each car's `last_s1/last_s2/last_lap` change, and records one row per completed lap: lap number, S1/S2/S3, lap time, pit in/out
  - clears itself when a new session starts (track or session code changes)
  - works out the best sector per class and each driver's theoretical best
- Hooked into `engine.rs` `run_loop` right after `recorder.update`, and stored in `engine::Shared`, next to `latest`.
- **Automatic:** tests feed made-up snapshot sequences:
  - lap completion
  - pit laps flagged
  - car joins or leaves mid-session
  - session reset
  - class bests correct
  - a demo-driven test for about 5 laps of a full grid
- **Manual:** none.

---

## Phase 2: Engineer server (Rust)

New module `src-tauri/src/engineer/`. It uses `axum`, a web server library that runs on the `tokio` runtime the app already has, plus `rand` for the token. It listens on **127.0.0.1 only**, so nothing is exposed until the tunnel exists.

### 2.1 Server skeleton and token check
- The server starts and stops through a new `EngineerShare` held in `AppState` (`src-tauri/src/lib.rs`), modelled on `live_share::LiveShare`.
- Each start creates a fresh random token. Every request needs `?t=<token>` (or the token from the `#` part of the link, which the page passes on); without it the server answers 401.
- `GET /health` returns OK.
- **Automatic:** a Rust test starts the server on a random port, then checks:
  - 401 without the token, 401 with a wrong one, 200 with the right one
  - the old token stops working after a stop/start
- **Manual:** I start it from a temporary dev hook. You paste `http://127.0.0.1:7878/health?t=<token>` into a browser and see `ok`; with the token removed you see 401.

### 2.2 Live WebSocket streams
- `GET /ws` streams two kinds of messages, built by pure functions in the style of `live_share::frame`:
  - **fast**, about 15 per second: your car only. Speed, gear, RPM, inputs, delta, tyre zone temps, pressures, brakes, fuel, energy, damage, electronics.
  - **slow**, about 2 per second: session, weather, timing, strategy, the whole field with sectors and `driver_kind`, the class bests, and the sector rows changed since the last message.
- The rates are set in one place.
- **Automatic:**
  - payload tests: fast < 4 KB, slow < 48 KB with a 70-car grid of long names
  - a WebSocket test client receives both message types at roughly the right rates
  - a wrong token is rejected
- **Manual:** open a temporary page `/raw?t=…` that prints the incoming JSON. With Demo data on, the numbers move and the sector rows grow each lap.

### 2.3 History endpoints
- `GET /api/sectors` returns the full sector history for the session.
- `GET /api/track-map` reuses `db.track_map`.
- `GET /api/laps` and `GET /api/laps/:id/trace` reuse the functions behind `list_laps` and `get_lap_trace` in `commands.rs` / `db.rs`, for your own lap comparison.
- **Automatic:** tests against a temporary database filled with demo laps (the pattern from `engine.rs` `preview_is_warmed_up_and_not_recorded`): each endpoint returns the expected JSON, and the token is enforced.
- **Manual:** open each URL in a browser and check the JSON looks sensible.

---

## Phase 3: Engineer web page (Svelte)

### 3.1 Page shell and live connection
- New page `engineer.html`, with `src/engineer/main.ts` and `Engineer.svelte`, added as a second page in `vite.config.ts`.
- `src/engineer/stream.svelte.ts`:
  - connects the WebSocket and reconnects with back-off
  - merges fast + slow messages into the `Snapshot` shape from `src/lib/types.ts`
  - provides it as a `LiveSource` through `provideLive()` (`src/lib/live.svelte.ts`), so existing widgets read it unchanged
- The built page is packed into the app (`rust-embed`) and served at `/`.
- Widget settings come from the `WIDGETS` defaults in `src/lib/config.svelte.ts`. `TrackMap.svelte` is the only widget that calls the app's internal API, so a small stand-in (the same idea as `src/dev/demo-tauri/core.ts`) answers it from `/api/track-map`.
- **Automatic:**
  - `pnpm test` cases for the merge and reconnect logic (pure TS in `src/engineer/merge.ts`)
  - `pnpm check`
  - `pnpm build` outputs `engineer.html`
  - a Rust test that `/` serves it
  - I also open the page in the built-in browser with Demo data on and take a screenshot to check
- **Manual:** open `http://127.0.0.1:7878/#t=<token>`. The status shows "Live", and pulling the plug (stopping the app) shows "Reconnecting".

### 3.2 Dashboard layout from existing widgets
- A responsive grid of `Dashboard`, `Inputs`, `Delta`, `LapTiming`, `Fuel`, `Tyres`, `Damage`, `Electronics`, `Standings`, `Relative`, `TrackMap`, `Weather` and `Flags` (`src/overlay/widgets/index.ts` `COMPONENTS`).
- It works on desktop and phone widths.
- **Automatic:** `pnpm check`; a screenshot comparison in the built-in browser at desktop and mobile sizes.
- **Manual:** with Demo data on, put the page next to the HUD; the values match. Then open it on your phone on the same Wi-Fi, using your PC's local address; this step temporarily also listens on your local network, behind a dev flag.

### 3.3 Sector board and comparison
- `src/lib/sectors.ts` (pure functions): splitting, gap per sector, fastest in class (purple) and personal best (green), theoretical best.
- `SectorBoard.svelte`: per class, each driver's last and best S1/S2/S3, theoretical best, and an AI/Human badge.
- `SectorCompare.svelte`: pick any driver.
  - shows the gap per sector against you, for the last lap and best lap
  - a uPlot chart of the last N laps per sector (reusing `src/companion/components/TraceChart.svelte` / uPlot)
  - quick buttons for "car ahead" and "car behind"
- **Automatic:** `pnpm test` cases in `tests/sectors.test.mjs` for every calculation; `pnpm check`; a screenshot check.
- **Manual:** with Demo data on, compare against the car ahead. The gaps add up to the lap-time difference, the badges show, and the colours follow the fastest times.

### 3.4 Your lap history
- A lap list from `/api/laps`, plus an overlay of two laps' traces (speed, throttle, brake) reusing `src/lib/analysis.ts` helpers.
- **Automatic:** `pnpm check`, and tests for any new helper.
- **Manual:** after a few demo laps, pick two laps and compare them.

---

## Phase 4: Sharing through a Cloudflare quick tunnel

### 4.1 Tunnel management (Rust)
- `src-tauri/src/engineer/tunnel.rs`:
  - finds `cloudflared` on PATH, or at a path set in config
  - runs `cloudflared tunnel --url http://127.0.0.1:7878`
  - reads the `https://….trycloudflare.com` address from its output
  - stops it when sharing stops or the app closes
  - gives a clear error if it's missing ("Install with `winget install Cloudflare.cloudflared`")
- **Automatic:**
  - unit tests for reading the address from real sample `cloudflared` output
  - the missing-executable error
  - a process lifecycle test using a stand-in executable
- **Manual:** start sharing from a dev hook. Open the printed link on your phone **on mobile data, not Wi-Fi**; the dashboard loads.

### 4.2 Share card in the Companion
- New `EngineerShare.svelte` on the Live page, next to `LiveShare.svelte`, in the same style:
  - Start/Stop
  - the link with the token, with Copy and Open buttons
  - number of viewers
  - errors
- New Tauri commands `engineer_share_start/stop/status/open` in `commands.rs`, registered in `lib.rs`.
- A mock in `src/dev/mock.ts`, so the browser preview shows the card.
- **Automatic:** `pnpm check`; Rust tests for the commands' state changes; a screenshot of the card in the browser preview.
- **Manual:** the full flow. Click Start, then Copy, send the link to your friend on Discord. They watch the demo session, and the viewer count goes up.

### 4.3 Safety and cleanup
- A cap on viewers (for example 5).
- Stopping sharing closes all connections, and the old link stops working.
- The server only runs while sharing is on.
- Closing the app ends the tunnel, with no leftover `cloudflared` process.
- **Automatic:** tests that old tokens are rejected, connections are closed on stop, and extra viewers are refused.
- **Manual:**
  - stop sharing: your friend's page shows "Session ended"
  - close the app: Task Manager shows no `cloudflared.exe`

---

## Phase 5: Real-game checks (needs LMU)

### 5.1 Offline session against AI
- **Automatic (me, with LMU running):** extend `src-tauri/examples/field_probe.rs` to print `control`, `steam_id` and the sector fields for every car.
- **Manual:** run a practice session against AI. Check that:
  - the sector board times match the in-game timing screen
  - every AI car has the AI badge
  - you're marked as you

### 5.2 Online multiplayer session
- **Manual:** join an online race. Run `cargo run --example field_probe` once (I'll give you the command) and send me the output. We confirm how humans and server AI show up; if `steam_id` isn't reliable, I adjust `driver_kind`, and its tests, from your real data.
- **Final check:** with the full engineer link, your friend follows a real race on Discord.

---

## Critical files

- **Modified:** `src-tauri/src/lmu/mod.rs`, `src-tauri/src/model.rs`, `src-tauri/src/demo.rs`, `src-tauri/src/engine.rs`, `src-tauri/src/lib.rs`, `src-tauri/src/commands.rs`, `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, `vite.config.ts`, `src/lib/types.ts`, `src/lib/updater.svelte.ts`, `src/companion/pages/Live.svelte`, `src/dev/mock.ts`
- **New:** `src-tauri/src/sectors.rs`, `src-tauri/src/engineer/{mod,server,stream,tunnel}.rs`, `engineer.html`, `src/engineer/*`, `src/lib/sectors.ts`, `tests/sectors.test.mjs`, `tests/engineer-merge.test.mjs`
- **Reused:**
  - `live_share::frame` style and rounding helper `r()`
  - `LiveShare` start/stop pattern
  - `provideLive` / `useLive`
  - `WIDGETS` defaults
  - the `demo-tauri` stand-in pattern
  - `db.track_map`, `list_laps`, `lap_trace`
  - `TraceChart` / uPlot
  - `DemoSim` for tests

## Verification (end to end)

1. All three suites pass: `cargo test --manifest-path src-tauri/Cargo.toml --lib`, `pnpm test`, `pnpm check`.
2. `pnpm tauri dev` with Demo data on → Start engineer share → open the link on a phone on mobile data. The dashboard, sector board and compare view are all live.
3. Stop sharing: the page shows it ended, and no `cloudflared` is left running.
4. Phase 5 real-game checks, offline and online.
