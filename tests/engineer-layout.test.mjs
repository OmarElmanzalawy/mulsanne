// The engineer page's widget layout (src/engineer/layout.ts) against the
// overlay's widgets, so a renamed or removed widget is caught here.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { OPTION_OVERRIDES, SECTIONS, widgetOptions } from "../src/engineer/layout.ts";

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
const components = read("src/overlay/widgets/index.ts");
const config = read("src/lib/config.svelte.ts");
const shown = SECTIONS.flatMap((s) => s.widgets);

test("every widget on the page exists in the overlay", () => {
  for (const id of shown) {
    assert.match(components, new RegExp(`^\\s+${id}: \\w+,$`, "m"), `${id} in COMPONENTS`);
    assert.match(config, new RegExp(`id: "${id}"`), `${id} in WIDGETS`);
  }
});

test("each widget appears once", () => {
  assert.equal(new Set(shown).size, shown.length);
});

test("every overlay widget is on the page", () => {
  const all = [...components.matchAll(/^\s+(\w+): \w+,$/gm)].map((m) => m[1]);
  assert.deepEqual([...all].sort(), [...shown].sort());
});

test("overrides only touch options the widgets have", () => {
  for (const [id, options] of Object.entries(OPTION_OVERRIDES)) {
    assert.ok(shown.includes(id), id);
    for (const key of Object.keys(options)) {
      assert.match(config, new RegExp(`key: "${key}"`), `${id}.${key}`);
    }
  }
});

test("the page's options are the defaults with its overrides on top", () => {
  assert.deepEqual(widgetOptions("damage", { showCar: true, other: 1 }), { showCar: false, other: 1 });
  assert.deepEqual(widgetOptions("weather", { a: 1 }), { a: 1 });
  assert.deepEqual(widgetOptions("weather", undefined), {});
});
