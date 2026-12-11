// Lap history picking on the engineer page (src/engineer/laps.ts).
import assert from "node:assert/strict";
import { test } from "node:test";
import { bestLap, byRecent, defaultPair, isClean, keepPair, lapTags, pick } from "../src/engineer/laps.ts";

let next = 1;
const lap = (lapTime, recordedAt, flags = {}) => ({
  id: next++,
  sessionId: 1,
  lapNumber: recordedAt,
  lapTime,
  s1: null,
  s2: null,
  s3: null,
  valid: true,
  outLap: false,
  inLap: false,
  fuelUsed: null,
  veUsed: null,
  maxSpeed: 300,
  track: "Le Mans",
  car: "Car",
  carClass: "Hypercar",
  recordedAt,
  sessionType: "Practice",
  ...flags,
});

test("clean laps are valid and not out or in laps", () => {
  assert.ok(isClean(lap(210, 1)));
  assert.ok(!isClean(lap(210, 1, { valid: false })));
  assert.ok(!isClean(lap(250, 1, { outLap: true })));
  assert.ok(!isClean(lap(240, 1, { inLap: true })));
  assert.deepEqual(lapTags(lap(250, 1, { outLap: true, valid: false })), ["out", "invalid"]);
  assert.deepEqual(lapTags(lap(210, 1)), []);
});

test("laps list newest first", () => {
  const laps = [lap(209, 2), lap(212, 3), lap(250, 1)];
  assert.deepEqual(byRecent(laps).map((l) => l.recordedAt), [3, 2, 1]);
});

test("the best lap is the fastest clean one", () => {
  const fastButOut = lap(200, 1, { outLap: true });
  const best = lap(209, 2);
  assert.equal(bestLap([fastButOut, best, lap(211, 3)]), best);
  assert.equal(bestLap([fastButOut]), null);
  assert.equal(bestLap([]), null);
});

test("by default the latest lap is compared with the best", () => {
  const best = lap(209, 2);
  const latest = lap(212, 3);
  assert.deepEqual(defaultPair([best, latest, lap(250, 1, { outLap: true })]), { a: latest.id, b: best.id });
});

test("when the latest lap is the best, it's compared with the next best", () => {
  const second = lap(210, 1);
  const latest = lap(209, 2);
  assert.deepEqual(defaultPair([latest, second]), { a: latest.id, b: second.id });
  assert.deepEqual(defaultPair([latest]), { a: latest.id, b: null }, "a single lap has nothing to compare");
  assert.deepEqual(defaultPair([]), { a: null, b: null });
});

test("picks survive a reload while their laps are still listed", () => {
  const [x, y, z] = [lap(209, 1), lap(210, 2), lap(211, 3)];
  assert.deepEqual(keepPair([x, y, z, lap(208, 4)], { a: x.id, b: y.id }), { a: x.id, b: y.id }, "a new lap doesn't change the picks");
  assert.deepEqual(keepPair([x, z], { a: x.id, b: y.id }), { a: x.id, b: null }, "a gone B is dropped");
  assert.deepEqual(keepPair([y, z], { a: x.id, b: y.id }), defaultPair([y, z]), "a gone A starts over");
  assert.deepEqual(keepPair([y, z], { a: null, b: null }), defaultPair([y, z]));
});

test("picking a lap as A or B", () => {
  assert.deepEqual(pick({ a: 1, b: 2 }, "a", 3), { a: 3, b: 2 });
  assert.deepEqual(pick({ a: 1, b: 2 }, "b", 3), { a: 1, b: 3 });
  assert.deepEqual(pick({ a: 1, b: 2 }, "a", 2), { a: 2, b: 1 }, "taking B's lap as A swaps");
  assert.deepEqual(pick({ a: 1, b: 2 }, "b", 1), { a: 2, b: 1 }, "taking A's lap as B swaps");
  assert.deepEqual(pick({ a: 1, b: 2 }, "b", 2), { a: 1, b: null }, "picking B again clears it");
  assert.deepEqual(pick({ a: 1, b: null }, "b", 1), { a: 1, b: null }, "A can't also be B");
  assert.deepEqual(pick({ a: 1, b: 2 }, "a", 1), { a: 1, b: 2 });
});
