// Sector times for the engineer page's sector board and compare view.
// Pure functions over the live field (`Vehicle`) and the session's sector
// history (from the engineer stream), tested in tests/sectors.test.mjs.
// Sector times are split (S1, S2, S3 each on its own); `null` means no time.

import type { DriverKind, Sectors, Vehicle } from "./types";

/** Times within half a millisecond count as equal (the stream rounds to 1 ms). */
const EPS = 0.0005;

/** A car's best sectors this session, as the engineer server's sector history sends them. */
export interface CarBest {
  carId: number;
  best: Sectors;
}

/** One completed lap of one car, from the sector history. */
export interface LapSectors {
  carId: number;
  lap: number;
  sectors: Sectors;
  lapTime: number;
  pit: boolean;
}

/** `purple`: fastest in the class this session. `green`: the driver's own best. */
export type Mark = "purple" | "green" | null;

export interface BoardRow {
  id: number;
  place: number;
  classPlace: number;
  number: string;
  driver: string;
  class: string;
  kind: DriverKind;
  isPlayer: boolean;
  inPits: boolean;
  last: Sectors;
  lastLap: number | null;
  /** Fastest S1, S2 and S3 this session, each from whichever lap. */
  best: Sectors;
  bestLap: number | null;
  /** `best` added up: the lap the driver could do with every sector at their best. */
  theoretical: number | null;
  lastMarks: [Mark, Mark, Mark];
  bestMarks: [Mark, Mark, Mark];
}

export interface BoardClass {
  class: string;
  /** The class's fastest time in each sector. */
  best: Sectors;
  rows: BoardRow[];
}

const time = (x: number | null | undefined): number | null => (x != null && Number.isFinite(x) && x > 0 ? x : null);

/** The three sectors added up, or `null` unless all three are known. */
export function total(s: Sectors): number | null {
  const [a, b, c] = s.map(time);
  return a != null && b != null && c != null ? a + b + c : null;
}

/** The faster of two times per sector, ignoring missing ones. */
export function fastest(a: Sectors | null | undefined, b: Sectors | null | undefined): Sectors {
  const pick = (x: number | null | undefined, y: number | null | undefined) => {
    const [tx, ty] = [time(x), time(y)];
    return tx == null ? ty : ty == null ? tx : Math.min(tx, ty);
  };
  return [pick(a?.[0], b?.[0]), pick(a?.[1], b?.[1]), pick(a?.[2], b?.[2])];
}

/**
 * Your time minus theirs, per sector: negative where you are faster.
 * `null` where either time is missing.
 */
export function gaps(you: Sectors, them: Sectors): Sectors {
  const gap = (i: number) => {
    const [y, t] = [time(you[i]), time(them[i])];
    return y != null && t != null ? y - t : null;
  };
  return [gap(0), gap(1), gap(2)];
}

/** Your lap time minus theirs, or `null`. */
export function lapGap(you: number | null | undefined, them: number | null | undefined): number | null {
  const [y, t] = [time(you), time(them)];
  return y != null && t != null ? y - t : null;
}

export function mark(t: number | null, personalBest: number | null, classBest: number | null): Mark {
  if (t == null) return null;
  if (classBest != null && t <= classBest + EPS) return "purple";
  if (personalBest != null && t <= personalBest + EPS) return "green";
  return null;
}

/**
 * The sector board: every car, grouped by class, in class position order.
 * A car's best sectors combine the session history with the game's own best
 * lap, so cars that set their best before the app was watching still show it.
 * `classRank` orders the classes (lower first); by default, by each class's
 * best track position.
 */
export function board(vehicles: Vehicle[], history: CarBest[], classRank?: (cls: string) => number): BoardClass[] {
  const tracked = new Map(history.map((c) => [c.carId, c.best]));
  const groups = new Map<string, BoardRow[]>();
  for (const v of vehicles) {
    const best = fastest(tracked.get(v.id), v.bestLapSectors);
    const row: BoardRow = {
      id: v.id,
      place: v.place,
      classPlace: v.classPlace,
      number: v.number,
      driver: v.driver,
      class: v.class,
      kind: v.driverKind,
      isPlayer: v.isPlayer,
      inPits: v.inPits,
      last: [time(v.lastSectors[0]), time(v.lastSectors[1]), time(v.lastSectors[2])],
      lastLap: time(v.lastLap),
      best,
      bestLap: time(v.bestLap),
      theoretical: total(best),
      lastMarks: [null, null, null],
      bestMarks: [null, null, null],
    };
    const rows = groups.get(v.class) ?? [];
    rows.push(row);
    groups.set(v.class, rows);
  }

  const classes: BoardClass[] = [...groups].map(([cls, rows]) => {
    rows.sort((a, b) => a.classPlace - b.classPlace || a.place - b.place);
    const best = rows.reduce<Sectors>((acc, r) => fastest(acc, r.best), [null, null, null]);
    for (const r of rows) {
      r.lastMarks = [0, 1, 2].map((i) => mark(r.last[i], r.best[i], best[i])) as BoardRow["lastMarks"];
      r.bestMarks = [0, 1, 2].map((i) => mark(r.best[i], null, best[i])) as BoardRow["bestMarks"];
    }
    return { class: cls, best, rows };
  });
  const rank = classRank ?? ((cls: string) => Math.min(...groups.get(cls)!.map((r) => r.place)));
  return classes.sort((a, b) => rank(a.class) - rank(b.class));
}

/** The cars just ahead of and behind `id` in its class, by class position. */
export function neighbours(vehicles: Vehicle[], id: number): { ahead: number | null; behind: number | null } {
  const me = vehicles.find((v) => v.id === id);
  if (!me) return { ahead: null, behind: null };
  const at = (place: number) => vehicles.find((v) => v.class === me.class && v.classPlace === place)?.id ?? null;
  return { ahead: at(me.classPlace - 1), behind: at(me.classPlace + 1) };
}

/** Who to compare you with first: the car ahead in your class, or behind when you lead. */
export function defaultRival(vehicles: Vehicle[], you: number): number | null {
  const { ahead, behind } = neighbours(vehicles, you);
  return ahead ?? behind;
}

/** A car's last `n` completed laps, oldest first. */
export function recentLaps(laps: LapSectors[], carId: number, n: number): LapSectors[] {
  const own = laps.filter((l) => l.carId === carId);
  return own.slice(Math.max(0, own.length - n));
}
