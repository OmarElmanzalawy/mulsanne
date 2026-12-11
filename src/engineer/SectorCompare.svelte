<script lang="ts">
  import { classColor, classLabel, delta, lapTime, sectorTime } from "../lib/format";
  import { gaps, lapGap, neighbours, recentLaps, type BoardClass, type BoardRow, type LapSectors } from "../lib/sectors";
  import type { Vehicle } from "../lib/types";
  import DriverBadge from "./DriverBadge.svelte";
  import SectorChart from "./SectorChart.svelte";

  // You against one other car, sector by sector: last lap, best, and the
  // trend over the last few laps.
  let {
    classes,
    vehicles,
    laps,
    you,
    rival,
    onselect,
  }: {
    classes: BoardClass[];
    vehicles: Vehicle[];
    laps: LapSectors[];
    you: number | null;
    rival: number | null;
    onselect: (id: number) => void;
  } = $props();

  /** Laps shown in the trend charts. */
  const TREND_LAPS = 10;

  const rows = $derived(classes.flatMap((c) => c.rows));
  const me = $derived(rows.find((r) => r.id === you) ?? null);
  const them = $derived(rows.find((r) => r.id === rival) ?? null);
  const near = $derived(you != null ? neighbours(vehicles, you) : { ahead: null, behind: null });

  type Line = { label: string; you: (number | null)[]; them: (number | null)[] };
  const lines = $derived<Line[]>(
    me && them
      ? [
          { label: "Last lap", you: [...me.last, me.lastLap], them: [...them.last, them.lastLap] },
          { label: "Best", you: [...me.best, me.bestLap], them: [...them.best, them.bestLap] },
          { label: "Ideal", you: [null, null, null, me.theoretical], them: [null, null, null, them.theoretical] },
        ]
      : [],
  );
  const gapOf = (l: Line) => [...gaps(l.you.slice(0, 3) as BoardRow["last"], l.them.slice(0, 3) as BoardRow["last"]), lapGap(l.you[3], l.them[3])];
  const gapTone = (g: number | null) => (g == null ? "text-faint" : g < -0.0005 ? "text-good" : g > 0.0005 ? "text-bad" : "text-soft");

  const trend = (id: number | null, sector: number) =>
    id == null ? [] : recentLaps(laps, id, TREND_LAPS).map((l) => ({ t: sector < 3 ? l.sectors[sector] : l.lapTime, pit: l.pit }));
</script>

<div class="flex flex-col gap-3 rounded border border-line bg-surface p-3">
  <div class="flex flex-wrap items-center gap-2 text-sm">
    <span class="font-semibold">You vs</span>
    <select
      class="max-w-full min-w-0 rounded border border-line bg-surface-2 px-2 py-1"
      value={rival ?? ""}
      onchange={(e) => onselect(Number(e.currentTarget.value))}
      aria-label="Driver to compare with"
    >
      {#if rival == null}<option value="" disabled>Pick a driver</option>{/if}
      {#each classes as cls (cls.class)}
        <optgroup label={classLabel(cls.class)}>
          {#each cls.rows.filter((r) => r.id !== you) as r (r.id)}
            <option value={r.id}>P{r.classPlace} #{r.number} {r.driver}{r.kind === "ai" ? " (AI)" : r.kind === "human" ? " (Human)" : ""}</option>
          {/each}
        </optgroup>
      {/each}
    </select>
    <button class="btn px-2! py-1! text-xs!" disabled={near.ahead == null} onclick={() => near.ahead != null && onselect(near.ahead)}
      >Car ahead</button
    >
    <button class="btn px-2! py-1! text-xs!" disabled={near.behind == null} onclick={() => near.behind != null && onselect(near.behind)}
      >Car behind</button
    >
  </div>

  {#if !me}
    <p class="text-sm text-muted">Your car isn't on track, so there's nothing to compare yet.</p>
  {:else if !them}
    <p class="text-sm text-muted">Pick a driver, or click one in the sector board below.</p>
  {:else}
    <div class="max-w-3xl overflow-x-auto">
      <table class="w-full min-w-[520px] text-sm tabular-nums">
        <thead class="text-xs text-muted">
          <tr>
            <th></th>
            <th></th>
            <th class="px-2 py-1 text-right font-medium">S1</th>
            <th class="px-2 py-1 text-right font-medium">S2</th>
            <th class="px-2 py-1 text-right font-medium">S3</th>
            <th class="px-2 py-1 text-right font-medium">Lap</th>
          </tr>
        </thead>
        {#each lines as l (l.label)}
          {@const g = gapOf(l)}
          <tbody class="border-t border-line">
            <tr>
              <th rowspan="3" class="w-20 px-2 py-1 text-left align-top text-xs font-medium text-muted">{l.label}</th>
              <td class="px-2 py-0.5 whitespace-nowrap"><span class="text-xs text-muted">You</span></td>
              {#each l.you as t, i (i)}
                <td class="px-2 py-0.5 text-right">{i < 3 ? (l.label === "Ideal" ? "" : sectorTime(t)) : lapTime(t)}</td>
              {/each}
            </tr>
            <tr>
              <td class="px-2 py-0.5 whitespace-nowrap">
                <span class="inline-flex items-center gap-1.5">
                  <span class="max-w-36 truncate" style:color={classColor(them.class)}>{them.driver}</span>
                  <DriverBadge kind={them.kind} />
                </span>
              </td>
              {#each l.them as t, i (i)}
                <td class="px-2 py-0.5 text-right">{i < 3 ? (l.label === "Ideal" ? "" : sectorTime(t)) : lapTime(t)}</td>
              {/each}
            </tr>
            <tr>
              <td class="px-2 py-0.5 text-xs text-muted">Gap</td>
              {#each g as d, i (i)}
                <td class="px-2 py-0.5 text-right font-semibold {gapTone(d)}">{l.label === "Ideal" && i < 3 ? "" : delta(d)}</td>
              {/each}
            </tr>
          </tbody>
        {/each}
      </table>
    </div>
    <p class="text-xs text-muted">Gap is your time minus theirs: <span class="text-good">green</span> where you're faster, <span class="text-bad">red</span> where they are.</p>

    <div class="flex flex-wrap gap-3">
      {#each ["S1", "S2", "S3", "Lap"] as title, s (title)}
        <SectorChart {title} you={trend(you, s)} them={trend(rival, s)} themColor={classColor(them.class)} />
      {/each}
    </div>
    <p class="text-xs text-muted">
      Last {TREND_LAPS} laps, newest on the right; lower is faster. <span class="text-fg">White</span> is you. Hollow dots are laps through the pits.
    </p>
  {/if}
</div>
