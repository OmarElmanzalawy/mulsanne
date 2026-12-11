<script lang="ts">
  import type { Snippet } from "svelte";

  // HUD widgets have fixed sizes made for a monitor. On a narrow screen (a
  // phone) a widget wider than the space is shrunk to fit, never enlarged.
  let { children }: { children: Snippet } = $props();

  let outer: HTMLDivElement;
  let inner: HTMLDivElement;
  let zoom = $state(1);

  function measure() {
    const room = outer.parentElement?.clientWidth ?? 0;
    // The widget's own width, undoing the current zoom.
    const natural = inner.getBoundingClientRect().width / zoom;
    if (!room || !natural) return;
    const next = Math.min(1, Math.floor((room / natural) * 100) / 100);
    if (next !== zoom) zoom = next;
  }

  $effect(() => {
    const observer = new ResizeObserver(measure);
    observer.observe(inner);
    if (outer.parentElement) observer.observe(outer.parentElement);
    return () => observer.disconnect();
  });
</script>

<!-- Clipped, so a widget never sticks out before its first measurement: a phone
     browser seeing a too-wide page on load zooms the whole page out. -->
<div bind:this={outer} class="max-w-full min-w-0 overflow-hidden">
  <div bind:this={inner} class="w-max" style:zoom>
    {@render children()}
  </div>
</div>
