<script lang="ts">
  import { listen } from "@tauri-apps/api/event";
  import { onDestroy, onMount } from "svelte";
  import { api } from "../../lib/api";
  import type { EngineerStatus } from "../../lib/types";

  /**
   * Shares a view-only race engineer dashboard: the app serves it itself and
   * Cloudflare carries it to a friend's browser (src-tauri/src/engineer/).
   */

  /** While sharing, refresh the viewer count this often. */
  const POLL_MS = 2000;

  let share = $state<EngineerStatus | null>(null);
  let busy = $state(false);
  let error = $state("");
  let copied = $state(false);

  const link = $derived(share?.publicUrl ? `${share.publicUrl}/#t=${share.token}` : "");

  const refresh = async () => {
    share = await api.engineerShareStatus().catch(() => share);
  };
  onMount(refresh);
  const unlisten = listen<EngineerStatus | null>("engineer-share-changed", (e) => (share = e.payload));
  onDestroy(() => unlisten.then((f) => f()));

  $effect(() => {
    if (!share) return;
    const timer = setInterval(refresh, POLL_MS);
    return () => clearInterval(timer);
  });

  async function act(action: () => Promise<unknown>) {
    busy = true;
    error = "";
    try {
      await action();
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  const start = () => act(async () => (share = await api.engineerShareStart()));
  const stop = () =>
    act(async () => {
      await api.engineerShareStop();
      share = null;
    });

  async function copy() {
    if (!link) return;
    await navigator.clipboard.writeText(link);
    copied = true;
    setTimeout(() => (copied = false), 2000);
  }

  const viewers = $derived(share ? (share.viewers === 1 ? "1 person watching" : `${share.viewers} people watching`) : "");
</script>

<section class="flex flex-col gap-3 card p-4 text-sm">
  <div class="flex items-center justify-between">
    <div class="eyebrow">Race engineer link</div>
    {#if share?.linkReady}
      <span class="flex items-center gap-1.5 text-xs font-semibold text-good">
        <span class="size-2 animate-pulse rounded-full bg-good"></span>SHARING
      </span>
    {/if}
  </div>

  {#if !share}
    <p class="text-xs leading-relaxed text-muted">
      Give a friend a view-only engineer dashboard in their browser: your car's live telemetry, fuel and tyres, every
      car's sector times and your laps. Anyone with the link can watch until you stop; each start makes a new link.
    </p>
    <button class="btn btn-primary" disabled={busy} onclick={start}>{busy ? "Opening the link…" : "Start sharing"}</button>
  {:else}
    <div class="flex items-center gap-1 rounded-lg bg-surface-2 py-1 pr-1 pl-3">
      <span class="min-w-0 flex-1 truncate font-mono text-xs" title={share.publicUrl ?? ""}
        >{share.publicUrl?.replace("https://", "") ?? "No public link"}</span
      >
      <button class="btn-link text-accent-hi" disabled={!link} onclick={copy}>{copied ? "Copied" : "Copy"}</button>
      <button class="btn-link text-accent-hi" title="Open the dashboard on this PC" onclick={() => act(api.engineerShareOpen)}>Open</button>
    </div>
    {#if !share.publicUrl}
      <p class="text-xs text-bad">The Cloudflare tunnel stopped, so the link no longer works. Stop and start sharing for a new one.</p>
    {:else if !share.linkReady}
      <p class="flex items-center gap-2 text-xs text-muted">
        <span class="size-2 animate-pulse rounded-full bg-warn"></span>
        Checking the link works from the internet. Send it once this says it's ready (up to a minute).
      </p>
    {:else}
      <p class="text-xs text-muted"><span class="text-good">Ready to send.</span> {viewers}.</p>
    {/if}
    <p class="text-xs leading-relaxed text-faint">The link includes a secret; share it only with your engineer.</p>
    <button class="btn" disabled={busy} onclick={stop}>Stop sharing</button>
  {/if}
  {#if error}
    <p class="text-xs text-bad">{error}</p>
  {/if}
</section>
