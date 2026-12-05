<p>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/brand/logo-dark.png">
    <img alt="Mulsanne" src="docs/brand/logo-light.png" width="316">
  </picture>
</p>

<p>
  <a href="https://github.com/fstabber/mulsanne/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/fstabber/mulsanne?style=for-the-badge&labelColor=131317&color=e3101f&label=Latest&logo=data%3Aimage%2Fsvg%2Bxml%3Bbase64%2CPHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjQgMTAgNTggNDQiPjxwYXRoIGQ9Ik02IDUyIDIyIDEyaDEwTDE2IDUyeiIgZmlsbD0iI2ZmZiIvPjxwYXRoIGQ9Ik0yMCA1MiAzNiAxMmgxMEwzMCA1MnoiIGZpbGw9IiNlMzEwMWYiLz48cGF0aCBkPSJNMzQgNTIgNTAgMTJoMTBMNDQgNTJ6IiBmaWxsPSIjZTMxMDFmIiBvcGFjaXR5PSIuNTUiLz48L3N2Zz4%3D"></a>
  <a href="https://github.com/fstabber/mulsanne/releases/latest"><img alt="Windows x64 installer" src="https://img.shields.io/badge/Windows-x64%20installer-24242b?style=for-the-badge&labelColor=131317&logo=data%3Aimage%2Fsvg%2Bxml%3Bbase64%2CPHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCI%2BPHBhdGggZD0iTTAgMGgxMS40djExLjRIMHpNMTIuNiAwSDI0djExLjRIMTIuNnpNMCAxMi42aDExLjRWMjRIMHpNMTIuNiAxMi42SDI0VjI0SDEyLjZ6IiBmaWxsPSIjZjRmNGY2Ii8%2BPC9zdmc%2B"></a>
  <a href="docs/linux.md"><img alt="Linux: deb, rpm and Nix packages (experimental)" src="https://img.shields.io/badge/Linux-deb%20%C2%B7%20rpm%20%C2%B7%20nix-24242b?style=for-the-badge&labelColor=131317&logo=linux&logoColor=f4f4f6"></a>
</p>

# Mulsanne — Free Le Mans Ultimate Overlay & Telemetry

Mulsanne is a free, open-source in-game overlay and telemetry app for **Le Mans Ultimate (LMU)**. Customize your HUD, record laps, compare telemetry, and share live timing with your team. It reads the game's built-in shared memory, so no game plugin is needed.

**[Download for Windows](https://github.com/fstabber/mulsanne/releases/latest)** · **[Website](https://mulsanne.xyz)** · **[Linux installation](docs/linux.md)** · **[Report an issue](https://github.com/fstabber/mulsanne/issues/new/choose)**

## Guides

- [Le Mans Ultimate overlay setup](https://mulsanne.xyz/guides/le-mans-ultimate-overlay-setup): install Mulsanne, arrange widgets, save profiles, and troubleshoot the HUD.
- [Le Mans Ultimate telemetry and lap comparison](https://mulsanne.xyz/guides/le-mans-ultimate-telemetry): record laps and compare braking, throttle, speed, and time gain.

## Features

- A movable, scalable HUD with live timing, standings, relative gaps, fuel and energy estimates, tyres, flags, and a track map.
- Automatic lap recording with personal bests, telemetry traces, and lap comparison in the companion app.
- Full race results: where every driver finished, with laps, best laps and gaps, filterable by class.
- Live timing sharing: send a link and others follow your session in a browser, with standings, the track map and your fuel and tyres.
- An upcoming daily race schedule from RaceControl, shown in your local time without running the game.
- Demo data for arranging the overlay without running the game.

## Screenshots

<img alt="Mulsanne overlay with standings, relative gaps, fuel, tyres and a track map" src="docs/screenshots/overlay.jpg">

<details>
<summary><strong>More screenshots</strong></summary>
<br>

<img alt="Comparing two laps on the Analysis page" src="docs/screenshots/analysis.png">

<img alt="Live page" src="docs/screenshots/live.png" width="49%"> <img alt="Overlays page" src="docs/screenshots/overlays.png" width="49%">
<img alt="Sessions page" src="docs/screenshots/sessions.png" width="49%"> <img alt="Daily race schedule" src="docs/screenshots/schedule.png" width="49%">

</details>

Screenshots use the built-in demo data, shown as a session at Le Mans (`?screenshot` in the browser preview), with car renders from a Le Mans Ultimate install.

## Use

1. Run Le Mans Ultimate. On Windows, use **borderless** or windowed mode; see the Linux section below for experimental fullscreen support.
2. Start Mulsanne. The companion app opens, and the overlay appears on your primary monitor.
3. Press **Ctrl+Shift+F9** to edit the layout. Drag widgets to move them and scroll to resize one (Shift + scroll resizes all of them); press it again to finish.
4. Press **Ctrl+Shift+F10** to show or hide the overlay. Both shortcuts can be changed in **Settings**. Configure widgets on the **Overlays** page.

Use **Demo data** on the **Live** page to arrange the overlay without running the game. Laps are saved locally in `%APPDATA%\xyz.mulsanne\laps.db`; valid laps count toward your personal bests.

## Experimental Linux support

Experimental native Linux packages include the Proton bridge and a fullscreen HUD for Wayland desktops with layer shell (tested on Hyprland). Install from the apt or dnf/zypper repository or the Nix flake; see [Linux installation](docs/linux.md).

## Feedback

Use **Report issue** at the bottom of the companion sidebar or [open an issue on GitHub](https://github.com/fstabber/mulsanne/issues/new/choose) to report a bug or request a feature. For bugs, include your Mulsanne version (shown in Settings), operating system and display session (X11/Wayland on Linux), and steps to reproduce the problem.

## Development

Built with Tauri 2, Rust, Svelte 5, and SQLite.

```bash
pnpm install
pnpm tauri dev
```

Run checks with `pnpm check` and `cargo test --manifest-path src-tauri/Cargo.toml`.

## Releases

Download the installer from [GitHub Releases](https://github.com/fstabber/mulsanne/releases/latest). On Windows, the app checks for updates on launch and offers to install them. On Linux, update through your package manager.

Releases are automated with [release-please](https://github.com/googleapis/release-please). Use [conventional commits](https://www.conventionalcommits.org/) (`feat:`, `fix:`, `feat!:`) on `master`. release-please keeps a release PR open with the next version and changelog, and merging that PR tags the release and builds the signed installer. The version lives in `package.json`; release-please also updates the copy in `src-tauri/Cargo.toml`.

Versions follow [Semantic Versioning](https://semver.org/):

- **Patch** (`1.0.1`): only `fix:` commits.
- **Minor** (`1.1.0`): at least one `feat:` commit.
- **Major** (`2.0.0`): a breaking change, marked `feat!:` / `fix!:` or with a `BREAKING CHANGE:` footer. A change is breaking when it drops support for existing saved data or settings, needs a newer game or online server than users may have, or removes a feature.

## License

[MIT](LICENSE)
