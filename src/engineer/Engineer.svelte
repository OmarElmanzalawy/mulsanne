<script lang="ts">
  import { onMount } from "svelte";
  import Logo from "../lib/Logo.svelte";
  import { WIDGETS } from "../lib/config.svelte";
  import { clock, lapTime, sessionLabel } from "../lib/format";
  import { provideLive } from "../lib/live.svelte";
  import TrackMap from "../overlay/widgets/TrackMap.svelte";
  import { EngineerStream, type LinkStatus } from "./stream.svelte";

  let { token }: { token: string | null } = $props();

  // One connection for the page's lifetime; the token comes from the link.
  // svelte-ignore state_referenced_locally
  const stream = token ? new EngineerStream(token) : null;
  // Widgets below read this stream instead of the app's own data.
  if (stream) provideLive(stream);
  onMount(() => {
    stream?.start();
    return () => stream?.stop();
  });

  const snap = $derived(stream?.snap ?? null);
  const status = $derived<LinkStatus | "nolink">(stream?.status ?? "nolink");
  const me = $derived(snap?.vehicles.find((v) => v.isPlayer) ?? null);

  const STATUS: Record<LinkStatus | "nolink", { label: string; tone: string }> = {
    connecting: { label: "Connecting", tone: "bg-amber-500" },
    live: { label: "Live", tone: "bg-green-500" },
    reconnecting: { label: "Reconnecting", tone: "bg-amber-500 animate-pulse" },
    ended: { label: "Share ended", tone: "bg-neutral-500" },
    denied: { label: "Link not valid", tone: "bg-red-500" },
    nolink: { label: "No link", tone: "bg-red-500" },
  };

  const MESSAGES: Partial<Record<LinkStatus | "nolink", string>> = {
    nolink: "This page needs the full link from the driver, including the part after #.",
    denied: "This link is no longer valid. Ask the driver for the current one.",
    ended: "The driver stopped sharing. Ask for a new link when they share again.",
    reconnecting: "Lost the connection to the driver's PC. Trying again…",
  };

  const widgetOpts = (id: string) => WIDGETS.find((w) => w.id === id)?.optionDefaults ?? {};
</script>

<div class="mx-auto flex min-h-full max-w-6xl flex-col gap-4 p-4">
  <header class="flex flex-wrap items-center gap-x-6 gap-y-2 border-b border-line pb-3">
    <div class="flex items-center gap-3">
      <Logo size={22} />
      <span class="text-sm font-semibold tracking-wide text-muted uppercase">Engineer</span>
    </div>
    {#if snap?.session.track}
      <div class="flex flex-wrap items-baseline gap-x-4 gap-y-1 text-sm">
        <span class="font-semibold">{snap.session.track}</span>
        <span class="text-muted">{sessionLabel(snap.session.kind)}</span>
        {#if snap.session.timeRemaining > 0}
          <span class="text-muted tabular-nums">{clock(snap.session.timeRemaining)} left</span>
        {/if}
        {#if snap.source === "demo"}
          <span class="rounded bg-surface-3 px-1.5 py-0.5 text-xs text-soft">Demo data</span>
        {/if}
      </div>
    {/if}
    <div class="ml-auto flex items-center gap-2 text-sm" data-status={status}>
      <span class="size-2.5 rounded-full {STATUS[status].tone}"></span>
      <span>{STATUS[status].label}</span>
    </div>
  </header>

  {#if MESSAGES[status]}
    <p class="rounded border border-line bg-surface px-4 py-3 text-sm text-soft">{MESSAGES[status]}</p>
  {/if}

  {#if snap}
    {#if !snap.connected}
      <p class="rounded border border-line bg-surface px-4 py-3 text-sm text-soft">
        Le Mans Ultimate isn't running on the driver's PC right now.
      </p>
    {/if}
    <!-- Phase 3.2 replaces this with the full widget grid. -->
    <section class="grid gap-4 sm:grid-cols-[auto_1fr]">
      <TrackMap opts={widgetOpts("trackmap")} units="metric" edit={false} />
      <dl class="grid grid-cols-2 content-start gap-x-6 gap-y-2 text-sm sm:grid-cols-3">
        <div><dt class="text-muted">Position</dt><dd class="text-lg tabular-nums">{me ? `P${me.place}` : "–"}</dd></div>
        <div><dt class="text-muted">Lap</dt><dd class="text-lg tabular-nums">{snap.player?.lapNumber ?? "–"}</dd></div>
        <div><dt class="text-muted">Speed</dt><dd class="text-lg tabular-nums">{snap.player ? `${Math.round(snap.player.speed * 3.6)} km/h` : "–"}</dd></div>
        <div><dt class="text-muted">Last lap</dt><dd class="text-lg tabular-nums">{lapTime(snap.timing.lastLapTime)}</dd></div>
        <div><dt class="text-muted">Cars</dt><dd class="text-lg tabular-nums">{snap.vehicles.length}</dd></div>
        <div><dt class="text-muted">Laps in sector history</dt><dd class="text-lg tabular-nums">{stream?.sectors.laps.length ?? 0}</dd></div>
      </dl>
    </section>
  {/if}
</div>
