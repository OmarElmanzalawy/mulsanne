<script lang="ts">
  import { sectorTime } from "../lib/format";

  // One sector's time over the last few laps for two cars. Lower is faster.
  // Laps through the pits are drawn hollow and left out of the scale, so one
  // slow pit lap doesn't flatten everything else.
  interface Point {
    t: number | null;
    pit: boolean;
  }
  let { title, you, them, themColor }: { title: string; you: Point[]; them: Point[]; themColor: string } = $props();

  const W = 220;
  const H = 90;
  const PAD = { l: 4, r: 4, t: 8, b: 8 };

  const count = $derived(Math.max(you.length, them.length, 2));
  const values = $derived([...you, ...them].filter((p) => p.t != null && !p.pit).map((p) => p.t!));
  const lo = $derived(values.length ? Math.min(...values) : 0);
  const hi = $derived(values.length ? Math.max(...values) : 1);
  // Keep a little room even when every lap is the same.
  const span = $derived(Math.max(hi - lo, 0.2));

  // Laps line up by how long ago they were: the newest lap of each car on the right.
  const x = (i: number, n: number) => PAD.l + ((count - n + i) / (count - 1)) * (W - PAD.l - PAD.r);
  const y = (t: number) => {
    const clamped = Math.min(Math.max(t, lo), lo + span);
    return PAD.t + ((clamped - lo) / span) * (H - PAD.t - PAD.b);
  };

  function path(points: Point[]): string {
    let d = "";
    points.forEach((p, i) => {
      if (p.t == null || p.pit) return;
      d += `${d ? "L" : "M"}${x(i, points.length).toFixed(1)},${y(p.t).toFixed(1)}`;
    });
    return d;
  }
</script>

<figure class="flex flex-col gap-1">
  <figcaption class="flex justify-between text-xs text-muted">
    <span class="font-semibold text-soft">{title}</span>
    {#if values.length}<span class="tabular-nums">{sectorTime(lo)} – {sectorTime(hi)}</span>{/if}
  </figcaption>
  <svg width={W} height={H} viewBox="0 0 {W} {H}" class="max-w-full rounded bg-surface-2" role="img" aria-label="{title} over the last laps">
    {#if values.length}
      {#each [{ pts: them, color: themColor }, { pts: you, color: "#f4f4f6" }] as series, s (s)}
        <path d={path(series.pts)} fill="none" stroke={series.color} stroke-width="1.75" stroke-linejoin="round" />
        {#each series.pts as p, i (i)}
          {#if p.t != null}
            <circle
              cx={x(i, series.pts.length)}
              cy={y(p.t)}
              r="2.5"
              fill={p.pit ? "none" : series.color}
              stroke={series.color}
              stroke-width="1.25"
            >
              <title>{sectorTime(p.t)}{p.pit ? " (pit)" : ""}</title>
            </circle>
          {/if}
        {/each}
      {/each}
    {:else}
      <text x={W / 2} y={H / 2 + 4} text-anchor="middle" fill="#63636e" font-size="11">No laps yet</text>
    {/if}
  </svg>
</figure>
