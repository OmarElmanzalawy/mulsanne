<script lang="ts">
  import { classColor, classLabel, lapTime, sectorTime } from "../lib/format";
  import type { BoardClass, Mark } from "../lib/sectors";
  import DriverBadge from "./DriverBadge.svelte";

  // Every car's last and best sectors, per class. Click a row to compare it with you.
  let { classes, selected, onselect }: { classes: BoardClass[]; selected: number | null; onselect: (id: number) => void } = $props();

  const TONE: Record<Exclude<Mark, null>, string> = { purple: "text-best font-semibold", green: "text-good" };
  const tone = (m: Mark) => (m ? TONE[m] : "");
</script>

<div class="overflow-x-auto rounded border border-line bg-surface">
  <table class="w-full min-w-[760px] text-sm tabular-nums">
    <thead class="text-xs text-muted">
      <tr class="border-b border-line">
        <th class="px-2 py-1.5 text-left font-medium" rowspan="2">P</th>
        <th class="px-2 py-1.5 text-left font-medium" rowspan="2">Driver</th>
        <th class="border-l border-line px-2 pt-1.5 text-center font-medium" colspan="4">Last lap</th>
        <th class="border-l border-line px-2 pt-1.5 text-center font-medium" colspan="5">Best this session</th>
      </tr>
      <tr class="border-b border-line">
        <th class="border-l border-line px-2 pb-1.5 text-right font-medium">S1</th>
        <th class="px-2 pb-1.5 text-right font-medium">S2</th>
        <th class="px-2 pb-1.5 text-right font-medium">S3</th>
        <th class="px-2 pb-1.5 text-right font-medium">Lap</th>
        <th class="border-l border-line px-2 pb-1.5 text-right font-medium">S1</th>
        <th class="px-2 pb-1.5 text-right font-medium">S2</th>
        <th class="px-2 pb-1.5 text-right font-medium">S3</th>
        <th class="px-2 pb-1.5 text-right font-medium" title="Best sectors added up">Ideal</th>
        <th class="px-2 pb-1.5 text-right font-medium">Lap</th>
      </tr>
    </thead>
    {#each classes as cls (cls.class)}
      <tbody>
        <tr>
          <td colspan="11" class="px-2 pt-3 pb-1 text-xs font-semibold tracking-wide uppercase" style:color={classColor(cls.class)}>
            {classLabel(cls.class)}
          </td>
        </tr>
        {#each cls.rows as r (r.id)}
          <tr
            class="cursor-pointer border-t border-line/50 hover:bg-surface-2 {r.isPlayer ? 'bg-accent/10' : ''} {selected === r.id
              ? 'outline outline-1 -outline-offset-1 outline-soft/60'
              : ''}"
            onclick={() => onselect(r.id)}
            title="Compare with you"
          >
            <td class="px-2 py-1 text-muted">{r.classPlace}</td>
            <td class="px-2 py-1">
              <div class="flex items-center gap-2 whitespace-nowrap">
                <span class="w-7 text-right text-xs text-muted">#{r.number}</span>
                <span class="max-w-44 truncate">{r.driver}</span>
                <DriverBadge kind={r.kind} />
                {#if r.inPits}<span class="text-[10px] font-semibold text-amber-400">PIT</span>{/if}
              </div>
            </td>
            {#each r.last as t, i (i)}
              <td class="px-2 py-1 text-right {i === 0 ? 'border-l border-line' : ''} {tone(r.lastMarks[i])}">{sectorTime(t)}</td>
            {/each}
            <td class="px-2 py-1 text-right">{lapTime(r.lastLap)}</td>
            {#each r.best as t, i (i)}
              <td class="px-2 py-1 text-right {i === 0 ? 'border-l border-line' : ''} {tone(r.bestMarks[i])}">{sectorTime(t)}</td>
            {/each}
            <td class="px-2 py-1 text-right text-soft">{lapTime(r.theoretical)}</td>
            <td class="px-2 py-1 text-right">{lapTime(r.bestLap)}</td>
          </tr>
        {/each}
      </tbody>
    {/each}
  </table>
</div>
<p class="mt-1.5 text-xs text-muted">
  <span class="text-best">Purple</span>: fastest in class this session. <span class="text-good">Green</span>: the driver's own best.
  Click a driver to compare with you.
</p>
