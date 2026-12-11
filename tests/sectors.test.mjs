// Sector board and compare calculations (src/lib/sectors.ts).
import assert from "node:assert/strict";
import { test } from "node:test";
import { board, defaultRival, fastest, gaps, lapGap, mark, neighbours, recentLaps, total } from "../src/lib/sectors.ts";

const close = (a, b) => assert.ok(Math.abs(a - b) < 1e-9, `${a} ≠ ${b}`);

const car = (id, cls, classPlace, { last = [null, null, null], bestLap = [null, null, null], kind = "ai", place = classPlace, isPlayer = false } = {}) => ({
  id,
  place,
  classPlace,
  class: cls,
  number: String(id),
  driver: `Driver ${id}`,
  driverKind: isPlayer ? "player" : kind,
  isPlayer,
  inPits: false,
  lastSectors: last,
  lastLap: total(last) ?? 0,
  bestLapSectors: bestLap,
  bestLap: total(bestLap) ?? 0,
});

test("sectors add up only when all three are known", () => {
  close(total([70.1, 62.2, 75.0]), 207.3);
  assert.equal(total([70.1, null, 75.0]), null);
  assert.equal(total([70.1, 0, 75.0]), null, "0 means no time");
});

test("the faster time per sector, ignoring gaps", () => {
  assert.deepEqual(fastest([70, 63, null], [71, 62, 75]), [70, 62, 75]);
  assert.deepEqual(fastest(null, [71, null, 75]), [71, null, 75]);
  assert.deepEqual(fastest(undefined, undefined), [null, null, null]);
});

test("sector gaps add up to the lap time gap", () => {
  const you = [70.1, 62.25, 75.0];
  const them = [69.9, 62.5, 74.6];
  const g = gaps(you, them);
  close(g[0], 0.2);
  close(g[1], -0.25);
  close(g[2], 0.4);
  close(g[0] + g[1] + g[2], lapGap(total(you), total(them)));
});

test("no gap where either time is missing", () => {
  assert.deepEqual(gaps([70, null, 75], [null, 62, 74]), [null, null, 1]);
  assert.equal(lapGap(0, 207), null);
  assert.equal(lapGap(208, 207), 1);
});

test("purple is fastest in class, green is the driver's own best", () => {
  assert.equal(mark(70.0, 70.0, 70.0), "purple");
  assert.equal(mark(70.2, 70.2, 70.0), "green");
  assert.equal(mark(70.4, 70.2, 70.0), null);
  assert.equal(mark(70.0004, 70.2, 70.0), "purple", "rounding noise still counts");
  assert.equal(mark(null, 70, 70), null);
});

test("the board groups cars by class, in class position order", () => {
  const rows = board(
    [car(3, "LMP2", 2, { place: 5 }), car(1, "Hypercar", 1, { place: 1 }), car(2, "LMP2", 1, { place: 4 }), car(4, "Hypercar", 2, { place: 2 })],
    [],
  );
  assert.deepEqual(rows.map((c) => c.class), ["Hypercar", "LMP2"], "the leading class first by default");
  assert.deepEqual(rows[1].rows.map((r) => r.id), [2, 3]);

  const ranked = board([car(1, "Hypercar", 1), car(2, "LMP2", 1)], [], (cls) => (cls === "LMP2" ? 0 : 1));
  assert.deepEqual(ranked.map((c) => c.class), ["LMP2", "Hypercar"], "a given class order wins");
});

test("best sectors combine the history and the game's best lap", () => {
  const [cls] = board([car(1, "GT3", 1, { bestLap: [80, 70, 90] })], [{ carId: 1, best: [79.5, 71, null] }]);
  assert.deepEqual(cls.rows[0].best, [79.5, 70, 90]);
  assert.equal(cls.rows[0].theoretical, 239.5);
});

test("the board marks class bests purple and personal bests green", () => {
  const [cls] = board(
    [
      car(1, "GT3", 1, { last: [80.0, 71.0, 90.0], bestLap: [80.0, 70.5, 90.0] }),
      car(2, "GT3", 2, { last: [80.5, 70.0, 91.0], bestLap: [80.5, 70.0, 91.0] }),
    ],
    [],
  );
  assert.deepEqual(cls.best, [80.0, 70.0, 90.0]);
  const [a, b] = cls.rows;
  assert.deepEqual(a.lastMarks, ["purple", null, "purple"]);
  assert.deepEqual(b.lastMarks, ["green", "purple", "green"]);
  assert.deepEqual(a.bestMarks, ["purple", null, "purple"]);
  assert.deepEqual(b.bestMarks, [null, "purple", null]);
});

test("cars without times show none and get no colour", () => {
  const [cls] = board([car(1, "GT3", 1)], []);
  const r = cls.rows[0];
  assert.deepEqual(r.last, [null, null, null]);
  assert.equal(r.lastLap, null);
  assert.equal(r.theoretical, null);
  assert.deepEqual(r.lastMarks, [null, null, null]);
});

test("AI and human badges come through", () => {
  const [cls] = board([car(1, "GT3", 1, { kind: "human" }), car(2, "GT3", 2, { kind: "ai" }), car(3, "GT3", 3, { isPlayer: true })], []);
  assert.deepEqual(cls.rows.map((r) => r.kind), ["human", "ai", "player"]);
});

test("car ahead and behind are in the same class", () => {
  const field = [car(1, "Hypercar", 1), car(2, "Hypercar", 2), car(3, "Hypercar", 3), car(4, "LMP2", 2)];
  assert.deepEqual(neighbours(field, 2), { ahead: 1, behind: 3 });
  assert.deepEqual(neighbours(field, 1), { ahead: null, behind: 2 });
  assert.deepEqual(neighbours(field, 4), { ahead: null, behind: null });
  assert.deepEqual(neighbours(field, 99), { ahead: null, behind: null });
});

test("you're compared with the car ahead, or behind when you lead", () => {
  const field = [car(1, "Hypercar", 1), car(2, "Hypercar", 2), car(3, "Hypercar", 3)];
  assert.equal(defaultRival(field, 2), 1);
  assert.equal(defaultRival(field, 1), 2);
  assert.equal(defaultRival([car(1, "Hypercar", 1)], 1), null);
});

test("recent laps are one car's last few, oldest first", () => {
  const laps = [1, 2, 3, 4, 5].flatMap((n) => [
    { carId: 1, lap: n, sectors: [1, 2, 3], lapTime: 6, pit: false },
    { carId: 2, lap: n, sectors: [1, 2, 3], lapTime: 6, pit: false },
  ]);
  assert.deepEqual(recentLaps(laps, 1, 3).map((l) => l.lap), [3, 4, 5]);
  assert.equal(recentLaps(laps, 1, 10).length, 5);
  assert.deepEqual(recentLaps(laps, 9, 3), []);
});
