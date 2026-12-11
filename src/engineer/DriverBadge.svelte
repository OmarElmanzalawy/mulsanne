<script lang="ts">
  import type { DriverKind } from "../lib/types";

  // Who drives a car: the driver sharing (You), the game's AI, another player,
  // or unknown (an online car whose Steam account the game didn't share).
  let { kind }: { kind: DriverKind } = $props();

  const BADGE: Record<DriverKind, { label: string; title: string; tone: string }> = {
    player: { label: "You", title: "The driver sharing this page", tone: "bg-accent text-white" },
    ai: { label: "AI", title: "Driven by the game's AI", tone: "bg-surface-3 text-soft" },
    human: { label: "Human", title: "Another player", tone: "bg-sky-600/80 text-white" },
    unknown: { label: "?", title: "Can't tell whether a player or the AI drives this car", tone: "bg-surface-2 text-muted" },
  };
</script>

<span class="inline-block rounded px-1 py-px text-[10px] leading-tight font-semibold uppercase {BADGE[kind].tone}" title={BADGE[kind].title}
  >{BADGE[kind].label}</span
>
