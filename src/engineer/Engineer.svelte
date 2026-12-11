<script lang="ts">
  import { onMount } from "svelte";
  import Logo from "../lib/Logo.svelte";
  import { WIDGETS, type Units } from "../lib/config.svelte";
  import { classOrder, clock, sessionLabel } from "../lib/format";
  import { provideLive } from "../lib/live.svelte";
  import { board, defaultRival } from "../lib/sectors";
  import { COMPONENTS } from "../overlay/widgets";
  import Fit from "./Fit.svelte";
  import LapHistory from "./LapHistory.svelte";
  import { SECTIONS, widgetOptions } from "./layout";
  import SectorBoard from "./SectorBoard.svelte";
  import SectorCompare from "./SectorCompare.svelte";
  import { FULL_RETRY_MS, MAX_VIEWERS } from "./merge";
  import { EngineerStream, type LinkStatus } from "./stream.svelte";

  let { token }: { token: string | null } = $props();

  // One connection for the page's lifetime; the token comes from the link.
  // svelte-ignore state_referenced_locally
  const stream = token ? new EngineerStream(token) : null;
  // The widgets below read this stream instead of the app's own data.
  if (stream) provideLive(stream);
  onMount(() => {
    stream?.start();
    return () => stream?.stop();
  });

  const snap = $derived(stream?.snap ?? null);
  const status = $derived<LinkStatus | "nolink">(stream?.status ?? "nolink");

  // Sector board and compare. The rival is the car ahead in your class until the viewer picks one.
  const classes = $derived(snap ? board(snap.vehicles, stream?.sectors.cars ?? [], classOrder) : []);
  const yourCar = $derived(snap?.vehicles.find((v) => v.isPlayer) ?? null);
  const you = $derived(yourCar?.id ?? null);
  let picked = $state<number | null>(null);
  const rival = $derived(
    picked != null && snap?.vehicles.some((v) => v.id === picked) ? picked : snap && you != null ? defaultRival(snap.vehicles, you) : null,
  );

  // Each viewer picks their own units; remembered in this browser only.
  const UNITS_KEY = "mulsanne-engineer-units";
  let units = $state<Units>(readUnits());
  function readUnits(): Units {
    try {
      return localStorage.getItem(UNITS_KEY) === "imperial" ? "imperial" : "metric";
    } catch {
      return "metric";
    }
  }
  function setUnits(next: Units) {
    units = next;
    try {
      localStorage.setItem(UNITS_KEY, next);
    } catch {
      // Private window or storage blocked: the choice lasts until reload.
    }
  }

  const STATUS: Record<LinkStatus | "nolink", { label: string; tone: string }> = {
    connecting: { label: "Connecting", tone: "bg-amber-500" },
    live: { label: "Live", tone: "bg-green-500" },
    reconnecting: { label: "Reconnecting", tone: "bg-amber-500 animate-pulse" },
    ended: { label: "Share ended", tone: "bg-neutral-500" },
    denied: { label: "Link not valid", tone: "bg-red-500" },
    full: { label: "Full", tone: "bg-amber-500" },
    nolink: { label: "No link", tone: "bg-red-500" },
  };

  const MESSAGES: Partial<Record<LinkStatus | "nolink", string>> = {
    nolink: "This page needs the full link from the driver, including the part after #.",
    denied: "This link is no longer valid. Ask the driver for the current one.",
    ended: "The driver stopped sharing. Ask for a new link when they share again.",
    reconnecting: "Lost the connection to the driver's PC. Trying again…",
    full: `This dashboard already has ${MAX_VIEWERS} viewers, the most it allows. Trying again every ${FULL_RETRY_MS / 1000} seconds…`,
  };

  const options = (id: string) => widgetOptions(id, WIDGETS.find((w) => w.id === id)?.optionDefaults);
</script>

<div class="mx-auto flex min-h-full max-w-[1600px] flex-col gap-4 p-3 sm:p-4">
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
    <div class="ml-auto flex items-center gap-4 text-sm">
      <div class="flex overflow-hidden rounded border border-line text-xs" role="group" aria-label="Units">
        {#each [["metric", "Metric"], ["imperial", "Imperial"]] as [value, label] (value)}
          <button
            class="px-2 py-1 {units === value ? 'bg-surface-3 text-fg' : 'text-muted hover:text-soft'}"
            aria-pressed={units === value}
            onclick={() => setUnits(value as Units)}>{label}</button
          >
        {/each}
      </div>
      <div class="flex items-center gap-2" data-status={status}>
        <span class="size-2.5 rounded-full {STATUS[status].tone}"></span>
        <span>{STATUS[status].label}</span>
      </div>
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
    {#each SECTIONS as section, i (section.title)}
      <section class="flex flex-col gap-2">
        <h2 class="text-xs font-semibold tracking-wider text-muted uppercase">{section.title}</h2>
        <div class="flex flex-wrap items-start gap-3">
          {#each section.widgets as id (id)}
            {@const Widget = COMPONENTS[id]}
            <Fit>
              <Widget opts={options(id)} {units} edit={false} />
            </Fit>
          {/each}
        </div>
      </section>
      {#if i === 0}
        <section class="flex flex-col gap-2">
          <h2 class="text-xs font-semibold tracking-wider text-muted uppercase">Sectors</h2>
          <SectorCompare
            {classes}
            vehicles={snap.vehicles}
            laps={stream?.sectors.laps ?? []}
            {you}
            {rival}
            onselect={(id) => (picked = id)}
          />
          <SectorBoard {classes} selected={rival} onselect={(id) => (picked = id === you ? null : id)} />
        </section>
      {/if}
    {/each}
    {#if token}
      <section class="flex flex-col gap-2">
        <h2 class="text-xs font-semibold tracking-wider text-muted uppercase">Your laps</h2>
        <LapHistory {token} {units} track={snap.session.track} lapsDone={yourCar?.totalLaps ?? null} />
      </section>
    {/if}
  {/if}
</div>
