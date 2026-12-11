<script lang="ts">
  import { align, type Aligned } from "../lib/analysis";
  import type { Units } from "../lib/config.svelte";
  import { dateTime, delta, lapTime, sectorTime, speed as toSpeed, speedUnit } from "../lib/format";
  import type { LapRecord, LapTrace } from "../lib/types";
  import TraceChart, { ChartGroup, type Series } from "../companion/components/TraceChart.svelte";
  import { apiJson } from "./http";
  import { bestLap, byRecent, keepPair, lapTags, pick, type Pair } from "./laps";

  // The driver's recorded laps at this track in this car, and two of them
  // overlaid: speed, throttle and brake along the lap, plus the time gap.
  let { token, units, track, lapsDone }: { token: string; units: Units; track: string; lapsDone: number | null } = $props();

  const A = "#ff3341";
  const B = "#38bdf8";
  /** After a lap ends, give the app a moment to save it before asking. */
  const SAVE_DELAY_MS = 2000;

  let laps = $state<LapRecord[]>([]);
  let car = $state<string | null>(null);
  let listError = $state("");
  let pair = $state<Pair>({ a: null, b: null });
  let traceA = $state.raw<LapTrace | null>(null);
  let traceB = $state.raw<LapTrace | null>(null);
  let traceError = $state("");
  let loadingTraces = $state(false);
  let cursorIdx = $state<number | null>(null);
  const group = new ChartGroup();
  // Traces are large (30 samples a second); fetch each one once.
  const traces = new Map<number, Promise<LapTrace>>();

  async function loadList() {
    try {
      const res = await apiJson<{ track: string; car: string | null; laps: LapRecord[] }>(token, "/api/laps");
      laps = res.laps;
      car = res.car;
      listError = "";
      pair = keepPair(laps, pair);
    } catch (e) {
      listError = String(e);
    }
  }

  // Reload when the track changes or another lap is done. The props come from
  // the live snapshot, which changes 15 times a second; this only changes
  // when one of the two values does.
  const reloadKey = $derived(`${track}\n${lapsDone}`);
  $effect(() => {
    void reloadKey;
    const timer = setTimeout(loadList, lapsDone ? SAVE_DELAY_MS : 0);
    return () => clearTimeout(timer);
  });

  function trace(id: number): Promise<LapTrace> {
    let p = traces.get(id);
    if (!p) {
      p = apiJson<LapTrace>(token, `/api/laps/${id}/trace`);
      p.catch(() => traces.delete(id));
      traces.set(id, p);
    }
    return p;
  }

  $effect(() => {
    const { a, b } = pair;
    loadingTraces = true;
    traceError = "";
    Promise.all([a != null ? trace(a) : null, b != null ? trace(b) : null])
      .then(([ta, tb]) => {
        if (pair.a !== a || pair.b !== b) return;
        traceA = ta;
        traceB = tb;
        cursorIdx = null;
      })
      .catch((e) => {
        if (pair.a === a && pair.b === b) traceError = String(e);
      })
      .finally(() => {
        if (pair.a === a && pair.b === b) loadingTraces = false;
      });
  });

  const recent = $derived(byRecent(laps));
  const best = $derived(bestLap(laps));
  const lapA = $derived(laps.find((l) => l.id === pair.a) ?? null);
  const lapB = $derived(laps.find((l) => l.id === pair.b) ?? null);

  const data: Aligned | null = $derived(traceA && traceA.d.length > 10 ? align(traceA, traceB, 2) : null);
  const pct = (arr: Float64Array) => Array.from(arr, (v) => v * 100);
  const charts = $derived.by(() => {
    if (!data) return [];
    const { a, b } = data;
    const list: { title: string; series: Series[]; height?: number; yRange?: [number, number]; format?: (v: number) => string }[] = [];
    if (data.delta) {
      list.push({
        title: "Gap (A − B, s)",
        series: [{ label: "Δ", data: data.delta, color: "#e8eaf0", fill: "rgb(232 234 240 / 0.06)" }],
        height: 100,
        format: (v) => (isFinite(v) ? (v > 0 ? "+" : "") + v.toFixed(3) : ""),
      });
    }
    list.push({
      title: `Speed (${speedUnit(units)})`,
      series: [
        { label: "A", data: Array.from(a.speed, (v) => toSpeed(v, units)), color: A },
        ...(b ? [{ label: "B", data: Array.from(b.speed, (v) => toSpeed(v, units)), color: B }] : []),
      ],
      height: 160,
    });
    list.push({
      title: "Throttle (%)",
      series: [{ label: "A", data: pct(a.throttle), color: A }, ...(b ? [{ label: "B", data: pct(b.throttle), color: B, dash: [4, 3] }] : [])],
      yRange: [0, 102],
      height: 110,
    });
    list.push({
      title: "Brake (%)",
      series: [{ label: "A", data: pct(a.brake), color: A }, ...(b ? [{ label: "B", data: pct(b.brake), color: B, dash: [4, 3] }] : [])],
      yRange: [0, 102],
      height: 110,
    });
    return list;
  });

  const slotTone = (on: boolean, color: string) => (on ? `background:${color};color:#fff;border-color:${color}` : "");
</script>

<div class="flex flex-col gap-3">
  {#if listError}
    <p class="rounded border border-line bg-surface px-4 py-3 text-sm text-bad">Couldn't load the laps: {listError}</p>
  {:else if !car}
    <p class="rounded border border-line bg-surface px-4 py-3 text-sm text-muted">The driver isn't in a car, so there are no laps to show.</p>
  {:else if !laps.length}
    <p class="rounded border border-line bg-surface px-4 py-3 text-sm text-muted">
      No laps recorded yet at {track} in the {car}. They appear here as the driver completes them.
    </p>
  {:else}
    <p class="text-xs text-muted">
      {laps.length} lap{laps.length === 1 ? "" : "s"} at {track} in the {car}, from every session. Pick lap
      <span class="font-semibold" style:color={A}>A</span> and lap <span class="font-semibold" style:color={B}>B</span> to overlay them.
    </p>
    <div class="max-h-80 overflow-auto rounded border border-line bg-surface">
      <table class="w-full min-w-[640px] text-sm tabular-nums">
        <thead class="sticky top-0 bg-surface text-xs text-muted">
          <tr class="border-b border-line">
            <th class="px-2 py-1.5 text-center font-medium">A</th>
            <th class="px-2 py-1.5 text-center font-medium">B</th>
            <th class="px-2 py-1.5 text-left font-medium">Lap</th>
            <th class="px-2 py-1.5 text-right font-medium">Time</th>
            <th class="px-2 py-1.5 text-right font-medium">S1</th>
            <th class="px-2 py-1.5 text-right font-medium">S2</th>
            <th class="px-2 py-1.5 text-right font-medium">S3</th>
            <th class="px-2 py-1.5 text-left font-medium">Session</th>
            <th class="px-2 py-1.5 text-left font-medium">When</th>
          </tr>
        </thead>
        <tbody>
          {#each recent as l (l.id)}
            {@const tags = lapTags(l)}
            <tr class="border-t border-line/50 {pair.a === l.id || pair.b === l.id ? 'bg-surface-2' : ''}">
              <td class="px-2 py-1 text-center">
                <button
                  class="size-6 rounded border border-line text-xs font-semibold text-muted hover:text-fg"
                  style={slotTone(pair.a === l.id, A)}
                  aria-label="Use lap {l.lapNumber} as A"
                  aria-pressed={pair.a === l.id}
                  onclick={() => (pair = pick(pair, "a", l.id))}>A</button
                >
              </td>
              <td class="px-2 py-1 text-center">
                <button
                  class="size-6 rounded border border-line text-xs font-semibold text-muted hover:text-fg"
                  style={slotTone(pair.b === l.id, B)}
                  aria-label="Use lap {l.lapNumber} as B"
                  aria-pressed={pair.b === l.id}
                  onclick={() => (pair = pick(pair, "b", l.id))}>B</button
                >
              </td>
              <td class="px-2 py-1 whitespace-nowrap">
                L{l.lapNumber}
                {#if best?.id === l.id}<span class="ml-1 text-[10px] font-semibold text-best uppercase">Best</span>{/if}
                {#each tags as t (t)}<span class="ml-1 text-[10px] text-muted uppercase">{t}</span>{/each}
              </td>
              <td class="px-2 py-1 text-right {best?.id === l.id ? 'font-semibold text-best' : tags.length ? 'text-muted' : ''}">{lapTime(l.lapTime)}</td>
              <td class="px-2 py-1 text-right">{sectorTime(l.s1)}</td>
              <td class="px-2 py-1 text-right">{sectorTime(l.s2)}</td>
              <td class="px-2 py-1 text-right">{sectorTime(l.s3)}</td>
              <td class="px-2 py-1 text-muted">{l.sessionType}</td>
              <td class="px-2 py-1 whitespace-nowrap text-muted">{dateTime(l.recordedAt)}</td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>

    {#if lapA}
      <div class="flex flex-wrap items-baseline gap-x-5 gap-y-1 text-sm tabular-nums">
        <span><span class="font-semibold" style:color={A}>A</span> L{lapA.lapNumber} {lapTime(lapA.lapTime)}</span>
        {#if lapB}
          <span><span class="font-semibold" style:color={B}>B</span> L{lapB.lapNumber} {lapTime(lapB.lapTime)}</span>
          {@const gap = lapA.lapTime - lapB.lapTime}
          <span class="font-semibold {gap > 0 ? 'text-bad' : gap < 0 ? 'text-good' : ''}">{delta(gap)}</span>
        {:else}
          <span class="text-xs text-muted">Pick a lap B to compare.</span>
        {/if}
      </div>
    {/if}

    {#if traceError}
      <p class="text-sm text-bad">Couldn't load the lap telemetry: {traceError}</p>
    {:else if !data}
      <p class="text-sm text-muted">{loadingTraces ? "Loading telemetry…" : "This lap has no telemetry."}</p>
    {:else}
      <div class="flex min-w-0 flex-col gap-2">
        {#each charts as c (c.title)}
          <TraceChart
            title={c.title}
            x={data.d}
            series={c.series}
            height={c.height}
            yRange={c.yRange}
            format={c.format}
            {group}
            syncKey="engineer-laps"
            {cursorIdx}
            oncursor={(i) => (cursorIdx = i)}
          />
        {/each}
      </div>
      <p class="text-xs text-muted">
        Along the lap in metres. Gap above zero: A is behind B at that point. Drag across a chart to zoom in; double-click to zoom out.
      </p>
    {/if}
  {/if}
</div>
