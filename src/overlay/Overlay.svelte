<script lang="ts">
  import Select from "../companion/components/Select.svelte";
  import { onMount } from "svelte";
  import { api } from "../lib/api";
  import { config, loadConfig, resetLayout, switchProfile, WIDGETS } from "../lib/config.svelte";
  import { live, startLive } from "../lib/live.svelte";
  import { handleLocalShortcuts } from "../lib/shortcuts";
  import SoftwareRepaint from "./SoftwareRepaint.svelte";
  import Logo from "../lib/Logo.svelte";
  import WidgetFrame from "./WidgetFrame.svelte";
  import { COMPONENTS } from "./widgets";

  onMount(() => {
    startLive();
    loadConfig();
    return handleLocalShortcuts();
  });

  const edit = $derived(live.status.editMode);
  const onTrack = $derived(!!live.snap?.player && live.snap.inRealtime);
  const trackOk = $derived(!config.value.general.onlyOnTrack || onTrack);
  // A Wayland HUD sits above every window on its monitor, so it always hides
  // with the game in the background.
  const hideUnfocused = $derived(config.value.general.hideUnfocused || live.status.waylandOverlay);
  const focusOk = $derived(!hideUnfocused || live.status.gameFocused || live.status.demo);
  // "Show overlay" off means really off: no widgets running behind the hidden
  // window. The app stops sending it data too (engine.rs `Audience`).
  const show = $derived(config.loaded && (edit || (live.status.overlayVisible && trackOk && focusOk)));
</script>

<SoftwareRepaint active={show} />

{#if edit}
  <div
    class="pointer-events-none fixed inset-0"
    style="background-image: linear-gradient(rgb(255 255 255 / 0.04) 1px, transparent 1px), linear-gradient(90deg, rgb(255 255 255 / 0.04) 1px, transparent 1px); background-size: 40px 40px; background-color: rgb(0 0 0 / 0.25);"
  ></div>
  <div
    class="hud fixed top-1/2 left-1/2 z-20 flex -translate-x-1/2 -translate-y-1/2 items-center gap-4 px-4 py-3 text-sm shadow-2xl"
  >
    <Logo size={22} />
    <div class="h-8 w-px bg-white/10"></div>
    <div>
      <div class="hud-title">Edit layout</div>
      <div class="text-xs text-muted">Drag to move · scroll to resize · <kbd class="kbd">Shift</kbd> + scroll to resize all · <kbd class="kbd">{config.value.general.editShortcut}</kbd> to finish</div>
    </div>
    {#if !live.snap?.player}
      <button class="btn px-3! py-1.5! text-xs!" onclick={() => api.setDemoMode(true)}>Demo data</button>
    {/if}
    {#if Object.keys(config.value.profiles).length > 1}
      <Select
        size="sm"
        label="Profile"
        title="Profile"
        value={config.value.activeProfile}
        options={Object.entries(config.value.profiles).map(([id, p]) => ({ value: id, label: p.name }))}
        onchange={switchProfile}
      />
    {/if}
    <button class="btn px-3! py-1.5! text-xs!" onclick={resetLayout}>Reset</button>
    <button class="btn btn-primary px-4! py-1.5! text-xs!" onclick={() => api.setEditMode(false)}>Done</button>
  </div>
{/if}

{#if show}
  {#each WIDGETS as meta (meta.id)}
    {@const cfg = config.value.widgets[meta.id]}
    {#if cfg?.enabled}
      {@const Widget = COMPONENTS[meta.id]}
      <WidgetFrame id={meta.id} name={meta.name} {edit}>
        <Widget opts={cfg.options} units={config.value.general.units} {edit} />
      </WidgetFrame>
    {/if}
  {/each}
{/if}
