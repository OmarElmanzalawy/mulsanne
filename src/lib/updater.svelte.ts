import { getVersion } from "@tauri-apps/api/app";
import { relaunch } from "@tauri-apps/plugin-process";
import { check, type Update } from "@tauri-apps/plugin-updater";
import changelog from "../../CHANGELOG.md?raw";
import { compareVersions, parseChangelog, type ChangelogRelease } from "./changelog";
import { config, saveConfig } from "./config.svelte";
import { api } from "./api";

/**
 * Off in this fork: the updater would install upstream's signed releases over
 * this build and remove the fork's changes. Turn it back on only after pointing
 * `plugins.updater` in tauri.conf.json at the fork's own signed releases.
 */
export const UPDATES_ENABLED = false;

export type UpdatePhase = "idle" | "checking" | "available" | "downloading" | "upToDate" | "error" | "outdated" | "disabled";

export const updater = $state({
  version: "",
  phase: "idle" as UpdatePhase,
  /** Version offered by the latest GitHub release. */
  available: "",
  notes: "",
  /** Download progress, 0..1 (0 while the total size is unknown). */
  progress: 0,
  error: "",
  /** Releases since the version the user last saw, newest first. */
  changelog: [] as ChangelogRelease[],
  changelogOpen: false,
});

let pending: Update | null = null;

const inTauri = () => "__TAURI_INTERNALS__" in window;

/** Native Linux packages can't self-update; only report whether a newer release exists. */
async function checkLatestRelease() {
  const latest = await api.latestRelease();
  if (compareVersions(latest.version, updater.version) > 0) {
    updater.available = latest.version;
    updater.notes = latest.notes;
    updater.phase = "outdated";
  } else {
    updater.phase = "upToDate";
  }
}

export async function checkForUpdate() {
  if (!inTauri() || updater.phase === "checking" || updater.phase === "downloading") return;
  if (!UPDATES_ENABLED) {
    updater.phase = "disabled";
    return;
  }
  updater.version ||= await getVersion();
  updater.phase = "checking";
  updater.error = "";
  try {
    if ((await api.getStatus()).experimentalLinux) {
      await checkLatestRelease();
      return;
    }
    pending = await check();
    if (pending) {
      updater.available = pending.version;
      updater.notes = pending.body ?? "";
      updater.phase = "available";
    } else {
      updater.phase = "upToDate";
    }
  } catch (e) {
    updater.error = String(e);
    updater.phase = "error";
  }
}

/** Downloads and runs the installer. On Windows the installer closes the app itself. */
export async function installUpdate() {
  if (!pending || updater.phase === "downloading") return;
  updater.phase = "downloading";
  updater.progress = 0;
  let total = 0;
  let received = 0;
  try {
    await pending.downloadAndInstall((event) => {
      if (event.event === "Started") total = event.data.contentLength ?? 0;
      else if (event.event === "Progress") {
        received += event.data.chunkLength;
        if (total) updater.progress = received / total;
      }
    });
    await relaunch();
  } catch (e) {
    updater.error = String(e);
    updater.phase = "error";
  }
}

export async function initUpdater() {
  if (!inTauri()) return;
  updater.version = await getVersion();
  const general = config.value.general;
  // Include every release since the last one the user saw, in case they skipped updates.
  updater.changelog = parseChangelog(changelog, updater.version, general.lastSeenVersion);
  if (general.lastSeenVersion !== updater.version) {
    updater.changelogOpen = general.showChangelog && updater.changelog.length > 0;
    general.lastSeenVersion = updater.version;
    saveConfig();
  }
  await checkForUpdate();
}
