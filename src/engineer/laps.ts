// Picking laps for the engineer page's lap history (tested in
// tests/engineer-laps.test.mjs). The laps come from /api/laps: the driver's
// recorded laps at the current track in the current car, fastest first.

import type { LapRecord } from "../lib/types";

/** A lap that says something about pace: complete, valid, not leaving or entering the pits. */
export function isClean(l: LapRecord): boolean {
  return l.valid && !l.outLap && !l.inLap;
}

/** Short tags for a lap that isn't clean: "out", "in", "invalid". */
export function lapTags(l: LapRecord): string[] {
  return [l.outLap && "out", l.inLap && "in", !l.valid && "invalid"].filter((t): t is string => !!t);
}

/** Newest first, the order an engineer reads them in. */
export function byRecent(laps: LapRecord[]): LapRecord[] {
  return [...laps].sort((a, b) => b.recordedAt - a.recordedAt || b.lapNumber - a.lapNumber);
}

/** The fastest clean lap, or `null`. */
export function bestLap(laps: LapRecord[]): LapRecord | null {
  return laps.reduce<LapRecord | null>((best, l) => (isClean(l) && (!best || l.lapTime < best.lapTime) ? l : best), null);
}

export interface Pair {
  a: number | null;
  b: number | null;
}

/**
 * What to compare when nothing is picked yet: the latest lap (A) against the
 * fastest clean lap (B). When the latest lap is the fastest, B is the next
 * fastest clean lap.
 */
export function defaultPair(laps: LapRecord[]): Pair {
  const latest = byRecent(laps)[0] ?? null;
  if (!latest) return { a: null, b: null };
  const best = bestLap(laps.filter((l) => l.id !== latest.id));
  return { a: latest.id, b: best?.id ?? null };
}

/**
 * The viewer's picks after the list reloads: a pick stays while its lap is
 * still listed. With no A left, everything goes back to the default pair.
 */
export function keepPair(laps: LapRecord[], picked: Pair): Pair {
  const has = (id: number | null) => id != null && laps.some((l) => l.id === id);
  if (!has(picked.a)) return defaultPair(laps);
  return { a: picked.a, b: has(picked.b) && picked.b !== picked.a ? picked.b : null };
}

/**
 * Pick a lap as A or B. Picking the other slot's lap swaps them; picking the
 * lap already in B again clears B.
 */
export function pick(pair: Pair, slot: "a" | "b", id: number): Pair {
  if (slot === "a") {
    if (pair.a === id) return pair;
    return { a: id, b: pair.b === id ? pair.a : pair.b };
  }
  if (pair.b === id) return { a: pair.a, b: null };
  if (pair.a === id) return { a: pair.b ?? id, b: pair.b == null ? null : id };
  return { a: pair.a, b: id };
}
