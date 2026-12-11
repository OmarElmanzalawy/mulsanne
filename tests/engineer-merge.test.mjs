// The engineer page's handling of the server's WebSocket messages
// (src/engineer/merge.ts; format in src-tauri/src/engineer/stream.rs).
import assert from "node:assert/strict";
import { test } from "node:test";
import { addSectors, emptyHistory, fieldOf, retryDelay, snapshotOf, tokenFrom, untable } from "../src/engineer/merge.ts";

const table = (objects) => {
  const fields = objects.length ? Object.keys(objects[0]) : [];
  return { fields, rows: objects.map((o) => fields.map((f) => o[f])) };
};

const lap = (carId, n, time) => ({ carId, lap: n, sectors: [30, 40, time - 70], lapTime: time, pit: false });

const slow = ({ frame = 10, vehicles = [], session = 1, reset = false, laps = [], behind = 0, cars = [], classes = [] } = {}) => ({
  type: "slow",
  frame,
  source: "demo",
  connected: true,
  inRealtime: true,
  gameVersion: 0,
  session: { track: "Le Mans", kind: "race" },
  vehicles: table(vehicles),
  strategy: { fuelPerLap: 3.2 },
  sectors: { session, reset, laps: table(laps), behind, cars: table(cars), classes },
});

const fast = (frame, speed) => ({ type: "fast", frame, player: { speed }, timing: { deltaPb: -0.2 } });

test("tables turn back into the objects they came from", () => {
  const cars = [
    { id: 1, driver: "A", lastSectors: [30.1, 40.2, null], driverKind: "ai" },
    { id: 2, driver: "B", lastSectors: [null, null, null], driverKind: "human" },
  ];
  assert.deepEqual(untable(table(cars)), cars);
  assert.deepEqual(untable({ fields: [], rows: [] }), []);
});

test("a snapshot is the field from slow messages plus your car from fast ones", () => {
  const field = fieldOf(slow({ frame: 10, vehicles: [{ id: 1, driver: "A" }] }));
  assert.equal(snapshotOf(null, fast(12, 50)), null, "nothing until the field has arrived");

  const snap = snapshotOf(field, fast(12, 50));
  assert.equal(snap.session.track, "Le Mans");
  assert.deepEqual(snap.vehicles, [{ id: 1, driver: "A" }]);
  assert.equal(snap.player.speed, 50);
  assert.equal(snap.timing.deltaPb, -0.2);
  assert.equal(snap.strategy.fuelPerLap, 3.2);
  assert.equal(snap.frame, 12, "the newer frame of the two");
});

test("before the first fast message there is no player and timing is empty", () => {
  const snap = snapshotOf(fieldOf(slow()), null);
  assert.equal(snap.player, null);
  assert.equal(snap.timing.lastLapTime, 0);
  assert.equal(snap.timing.deltaPb, null);
});

test("laps add up across messages, each once", () => {
  let h = emptyHistory();
  h = addSectors(h, slow({ reset: true, laps: [lap(1, 1, 210), lap(2, 1, 212)], behind: 1 }).sectors);
  assert.equal(h.laps.length, 2);
  assert.equal(h.behind, 1);
  h = addSectors(h, slow({ laps: [lap(1, 2, 209)] }).sectors);
  assert.deepEqual(h.laps.map((l) => [l.carId, l.lap]), [[1, 1], [2, 1], [1, 2]]);
  assert.equal(h.behind, 0);
  assert.equal(h.laps[2].sectors[2], 139);
});

test("a message with no new laps keeps the same list, so nothing redraws", () => {
  let h = addSectors(emptyHistory(), slow({ reset: true, laps: [lap(1, 1, 210)] }).sectors);
  const before = h.laps;
  h = addSectors(h, slow({ laps: [] }).sectors);
  assert.equal(h.laps, before);
});

test("a reset or a new session starts the laps over", () => {
  let h = addSectors(emptyHistory(), slow({ session: 1, reset: true, laps: [lap(1, 1, 210)] }).sectors);
  h = addSectors(h, slow({ session: 1, reset: true, laps: [lap(3, 1, 200)] }).sectors);
  assert.deepEqual(h.laps.map((l) => l.carId), [3], "a reconnect resends everything");
  h = addSectors(h, slow({ session: 2, laps: [] }).sectors);
  assert.deepEqual(h.laps, []);
  assert.equal(h.session, 2);
});

test("best sectors per car and per class come from the latest message", () => {
  const cars = [{ carId: 1, driver: "A", class: "Hypercar", laps: 3, best: [30, 40, 139], theoreticalBest: 209 }];
  const classes = [{ class: "Hypercar", best: [30, 40, 139], holder: [1, 1, 1] }];
  const h = addSectors(emptyHistory(), slow({ reset: true, cars, classes }).sectors);
  assert.deepEqual(h.cars, cars);
  assert.deepEqual(h.classes, classes);
});

test("reconnects back off from half a second to ten", () => {
  assert.deepEqual([0, 1, 2, 3, 4, 5, 10].map(retryDelay), [500, 1000, 2000, 4000, 8000, 10_000, 10_000]);
});

test("the token comes from the link's # part, or ?t=", () => {
  assert.equal(tokenFrom("#t=abc_-1", ""), "abc_-1");
  assert.equal(tokenFrom("", "?t=xyz"), "xyz");
  assert.equal(tokenFrom("#t=abc", "?t=xyz"), "abc");
  assert.equal(tokenFrom("#other=1&t=abc", ""), "abc");
  assert.equal(tokenFrom("", ""), null);
  assert.equal(tokenFrom("#t=", ""), null);
});

test("close codes and the viewer cap match the server", async () => {
  const { readFile } = await import("node:fs/promises");
  const { CLOSE_FULL, CLOSE_SHARE_ENDED, MAX_VIEWERS } = await import("../src/engineer/merge.ts");
  const rust = await readFile(new URL("../src-tauri/src/engineer/server.rs", import.meta.url), "utf8");
  const constant = (name) => Number(rust.match(new RegExp(`const ${name}: \\w+ = (\\d+);`))?.[1]);
  assert.equal(CLOSE_SHARE_ENDED, constant("CLOSE_SHARE_ENDED"));
  assert.equal(CLOSE_FULL, constant("CLOSE_FULL"));
  assert.equal(MAX_VIEWERS, constant("MAX_VIEWERS"));
});
