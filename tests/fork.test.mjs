// Guards for this fork. Upstream's updater would install upstream releases over
// the fork's build, so a merge from upstream must not quietly turn it back on.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");

test("the app never checks upstream for updates", () => {
  const updater = read("src/lib/updater.svelte.ts");
  assert.match(updater, /export const UPDATES_ENABLED = false;/);
  // The switch must be checked before the updater plugin is called.
  const body = updater.slice(updater.indexOf("export async function checkForUpdate"));
  assert.ok(body.indexOf("UPDATES_ENABLED") < body.indexOf("await check()"), "the switch must come before check()");
});

test("builds don't need upstream's updater signing key", () => {
  const conf = JSON.parse(read("src-tauri/tauri.conf.json"));
  assert.equal(conf.bundle.createUpdaterArtifacts, false);
});
