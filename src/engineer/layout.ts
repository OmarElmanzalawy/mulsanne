// What the engineer page shows, in which groups, and how each HUD widget is
// set up there. Ids are the overlay's widget ids (WIDGETS in
// src/lib/config.svelte.ts, COMPONENTS in src/overlay/widgets/index.ts);
// tests/engineer-layout.test.mjs checks they exist.

export interface Section {
  title: string;
  widgets: string[];
}

export const SECTIONS: Section[] = [
  { title: "Car", widgets: ["dashboard", "inputs", "delta", "laptiming", "electronics"] },
  { title: "Strategy & health", widgets: ["fuel", "tyres", "damage"] },
  { title: "Race", widgets: ["standings", "relative", "trackmap", "flags", "weather", "session"] },
];

/**
 * Options that differ from the overlay's defaults on this page.
 * - damage: the car picture comes from the game's files on the driver's PC,
 *   which a viewer's browser can't reach.
 * - inputs: a longer trace, since the engineer isn't glancing at it mid-corner.
 */
export const OPTION_OVERRIDES: Record<string, Record<string, unknown>> = {
  damage: { showCar: false },
  inputs: { seconds: 10 },
};

/** A widget's options on this page: the overlay's defaults, then this page's overrides. */
export function widgetOptions(id: string, defaults: Record<string, unknown> | undefined): Record<string, unknown> {
  return { ...defaults, ...OPTION_OVERRIDES[id] };
}
