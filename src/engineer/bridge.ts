// The HUD widgets were written for the app window, where they can call the
// app directly (Tauri commands and events). On the engineer page there is no
// app, so this answers those calls instead, from the engineer server's
// /api endpoints. It is the same mechanism as the browser preview's
// src/dev/mock.ts. Only TrackMap needs it today.

import { emit } from "@tauri-apps/api/event";
import { mockIPC } from "@tauri-apps/api/mocks";
import type { TrackMap } from "../lib/types";

/** While a track has no recorded outline yet, look again this often. */
const MAP_RETRY_MS = 30_000;

export function installBridge(token: string) {
  const api = (path: string) => fetch(`${path}?t=${encodeURIComponent(token)}`, { cache: "no-store" });
  let waiting: ReturnType<typeof setTimeout> | undefined;

  /** The server only has the current track's map. */
  async function trackMap(track: string): Promise<TrackMap | null> {
    const res = await api("/api/track-map");
    const map = res.ok ? ((await res.json()) as TrackMap | null) : null;
    clearTimeout(waiting);
    if (!map || map.track !== track) {
      // TrackMap reloads on this event, as it does in the app after a lap is recorded.
      waiting = setTimeout(() => void emit("track-map-updated", track), MAP_RETRY_MS);
      return null;
    }
    return map;
  }

  mockIPC(
    (cmd, args) => {
      switch (cmd) {
        case "get_track_map":
          return trackMap((args as { track: string }).track);
        default:
          // Nothing else is needed on this page; answer quietly rather than fail.
          return null;
      }
    },
    { shouldMockEvents: true },
  );
}
