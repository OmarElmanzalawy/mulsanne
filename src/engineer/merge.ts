// Turns the engineer server's WebSocket messages back into a `Snapshot` for
// the HUD widgets, and keeps the session's sector history. Pure functions, so
// `tests/engineer-merge.test.mjs` can run them in Node.
// The message format is documented in src-tauri/src/engineer/stream.rs.

import type { Player, Sectors, Snapshot, Strategy, Timing, Vehicle } from "../lib/types.ts";

/** A list of objects sent as field names once plus one row of values each. */
export interface Table {
  fields: string[];
  rows: unknown[][];
}

/** One completed lap of one car. */
export interface LapRow {
  carId: number;
  /** The car's completed-lap count after this lap. */
  lap: number;
  sectors: Sectors;
  lapTime: number;
  /** In the pit lane at some point on this lap. */
  pit: boolean;
}

/** A car's best sectors this session, each from whichever lap it came from. */
export interface CarSectors {
  carId: number;
  driver: string;
  class: string;
  laps: number;
  best: Sectors;
  theoreticalBest: number | null;
}

/** The fastest time in each sector within one class, and the car that set it. */
export interface ClassSectors {
  class: string;
  best: Sectors;
  holder: [number | null, number | null, number | null];
}

export interface FastMessage {
  type: "fast";
  frame: number;
  player: Player | null;
  timing: Timing;
}

export interface SlowMessage {
  type: "slow";
  frame: number;
  source: Snapshot["source"];
  connected: boolean;
  inRealtime: boolean;
  gameVersion: number;
  session: Snapshot["session"];
  vehicles: Table;
  strategy: Strategy;
  sectors: {
    session: number;
    reset: boolean;
    laps: Table;
    behind: number;
    cars: Table;
    classes: ClassSectors[];
  };
}

export type Message = FastMessage | SlowMessage;

/** Everything in a snapshot except your car and lap timing, from the latest slow message. */
export type Field = Omit<Snapshot, "player" | "timing">;

/** The session's sector history as received so far. */
export interface SectorHistory {
  session: number | null;
  laps: LapRow[];
  cars: CarSectors[];
  classes: ClassSectors[];
  /** Laps the server still has to send. */
  behind: number;
}

export function untable<T>(table: Table): T[] {
  const { fields, rows } = table;
  return rows.map((row) => Object.fromEntries(fields.map((f, i) => [f, row[i]])) as T);
}

export function fieldOf(msg: SlowMessage): Field {
  return {
    source: msg.source,
    connected: msg.connected,
    inRealtime: msg.inRealtime,
    frame: msg.frame,
    gameVersion: msg.gameVersion,
    session: msg.session,
    // The game's raw cumulative splits aren't sent; no widget reads them.
    vehicles: untable<Vehicle>(msg.vehicles),
    strategy: msg.strategy,
  };
}

/** The snapshot the widgets read: the field from slow messages plus your car from fast ones. */
export function snapshotOf(field: Field | null, fast: FastMessage | null): Snapshot | null {
  if (!field) return null;
  return {
    ...field,
    frame: Math.max(field.frame, fast?.frame ?? 0),
    player: fast?.player ?? null,
    timing: fast?.timing ?? EMPTY_TIMING,
  };
}

export const emptyHistory = (): SectorHistory => ({ session: null, laps: [], cars: [], classes: [], behind: 0 });

/** Adds a slow message's sectors to the history; keeps the same `laps` array when nothing is new. */
export function addSectors(history: SectorHistory, sectors: SlowMessage["sectors"]): SectorHistory {
  const fresh = untable<LapRow>(sectors.laps);
  const restart = sectors.reset || history.session !== sectors.session;
  const laps = restart ? fresh : fresh.length ? [...history.laps, ...fresh] : history.laps;
  return {
    session: sectors.session,
    laps,
    cars: untable<CarSectors>(sectors.cars),
    classes: sectors.classes,
    behind: sectors.behind,
  };
}

/** Wait before reconnect attempt `attempt` (0-based): 0.5 s, doubling, at most 10 s. */
export function retryDelay(attempt: number): number {
  return Math.min(10_000, 500 * 2 ** Math.max(0, attempt));
}

/**
 * The share's token from the page address: `#t=<token>` (kept out of the
 * request, so it never reaches server or proxy logs), or `?t=<token>`.
 */
export function tokenFrom(hash: string, search: string): string | null {
  for (const part of [hash.replace(/^#/, ""), search.replace(/^\?/, "")]) {
    const t = new URLSearchParams(part).get("t");
    if (t) return t;
  }
  return null;
}

/** Close code the server sends when the share stops (`CLOSE_SHARE_ENDED` in server.rs). */
export const CLOSE_SHARE_ENDED = 4000;
/** Close code the server sends when it already has its most viewers (`CLOSE_FULL` in server.rs). */
export const CLOSE_FULL = 4001;
/** Most viewers at once (`MAX_VIEWERS` in server.rs), for the message. */
export const MAX_VIEWERS = 5;
/** While the dashboard is full, look for a free place this often. */
export const FULL_RETRY_MS = 15_000;

const EMPTY_TIMING: Timing = {
  currentLapTime: 0,
  lastLapTime: 0,
  lastLapValid: false,
  sessionBest: 0,
  personalBest: 0,
  personalBestSectors: [0, 0, 0],
  sessionBestSectors: [0, 0, 0],
  lastSectors: [0, 0, 0],
  currentSectors: [0, 0, 0],
  deltaPb: null,
  predictedLap: null,
  stintLaps: 0,
  stintTime: 0,
};
