<script lang="ts">
  // The header's Marker button (Cantor Live 3), shown while the desk records: a click, or the
  // M key anywhere in the app (not while typing), drops a marker in the recording at that moment
  // (the time from the press to the server's answer is taken off: `agoMs`); a small popover then
  // takes its name (Enter keeps it) and a colour, and goes by itself after a while untouched.
  import Flag from "lucide-svelte/icons/flag";
  import { recorder } from "./recorder.svelte";
  import { MARKER_SWATCHES, clockText, isTyping, markerColor } from "./recordings";

  let rec = $derived(recorder.recording);
  let open = $derived(recorder.dropped && rec && recorder.dropped.recording === rec.name ? recorder.dropped : null);
  let name = $state("");
  let input = $state<HTMLInputElement | null>(null);
  let idle: ReturnType<typeof setTimeout> | null = null;
  let pressing = false;

  async function drop(pressedAt: number) {
    if (pressing) return;
    pressing = true;
    try {
      const m = await recorder.markNow(performance.now() - pressedAt);
      if (m) {
        name = m.name;
        arm();
        queueMicrotask(() => input?.select());
      }
    } finally {
      pressing = false;
    }
  }

  function arm() {
    if (idle) clearTimeout(idle);
    idle = setTimeout(close, 8000);
  }
  function close() {
    if (idle) clearTimeout(idle);
    idle = null;
    recorder.dropped = null;
  }
  async function save(color?: string) {
    const d = open;
    if (!d) return;
    const change = { ...(name.trim() !== d.marker.name ? { name: name.trim() } : {}), ...(color ? { color } : {}) };
    if (Object.keys(change).length) await recorder.editMarker(d.recording, d.marker.id, change);
    if (color) recorder.dropped = { ...d, marker: { ...d.marker, color } };
    if (!color) close();
    else arm();
  }

  function key(e: KeyboardEvent) {
    if (!rec || e.repeat || e.ctrlKey || e.metaKey || e.altKey || isTyping(e.target)) return;
    if (e.key === "m" || e.key === "M") {
      e.preventDefault();
      // The event's time is on performance.now()'s clock.
      void drop(e.timeStamp || performance.now());
    }
  }
</script>

<svelte:window onkeydown={key} />

{#if rec}
  <span class="wrap">
    <button class="mk" title="Drop a marker in the recording now (M)" onpointerdown={() => void drop(performance.now())} data-testid="marker-button">
      <Flag size={13} aria-hidden="true" /> Marker <kbd>M</kbd>
    </button>
    {#if open}
      <div class="pop" role="dialog" aria-label="Name the marker" data-testid="marker-popover">
        <div class="head">
          <span class="sw" style:background={markerColor(open.marker)}></span>
          Marker at {clockText(open.marker.at)}
        </div>
        <input
          bind:this={input}
          type="text"
          maxlength="120"
          bind:value={name}
          oninput={arm}
          onkeydown={(e) => {
            e.stopPropagation();
            if (e.key === "Enter") void save();
            if (e.key === "Escape") close();
          }}
          aria-label="Marker name"
        />
        <div class="swatches" role="group" aria-label="Colour">
          {#each MARKER_SWATCHES as c (c)}
            <button class="swb" class:on={markerColor(open.marker) === c} style:background={c} aria-label={`Colour ${c}`} onclick={() => void save(c)}></button>
          {/each}
          <span class="spacer"></span>
          <button class="ok" onclick={() => void save()}>Keep</button>
        </div>
      </div>
    {/if}
  </span>
{/if}

<style>
  .wrap {
    position: relative;
  }
  .mk {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 30px;
    padding: 0 10px;
    border-radius: var(--r-pill);
    border: 1px solid var(--danger);
    background: color-mix(in srgb, var(--danger) 14%, var(--surface-sunk));
    color: var(--text);
    font-weight: 600;
    white-space: nowrap;
  }
  .mk:active {
    background: color-mix(in srgb, var(--danger) 40%, var(--surface-sunk));
  }
  kbd {
    font-family: var(--mono);
    font-size: var(--fs-xs);
    padding: 0 4px;
    border: 1px solid var(--line);
    border-radius: 3px;
    color: var(--text-meta);
  }
  .pop {
    position: absolute;
    top: calc(100% + 6px);
    right: 0;
    width: 260px;
    padding: 10px;
    background: var(--bg-1);
    border: 1px solid var(--line);
    border-radius: var(--r-card);
    box-shadow: var(--shadow-dialog);
    display: flex;
    flex-direction: column;
    gap: 8px;
    z-index: 60;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: var(--fs-sm);
    color: var(--text-label);
  }
  .sw {
    width: 10px;
    height: 10px;
    border-radius: 2px;
  }
  .swatches {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .swb {
    width: 20px;
    height: 20px;
    border-radius: 50%;
    border: 2px solid transparent;
    padding: 0;
  }
  .swb.on {
    border-color: var(--text-strong);
  }
  .spacer {
    flex: 1;
  }
  .ok {
    height: 26px;
    padding: 0 10px;
    border-radius: var(--r-sm);
    border: 1px solid var(--line);
    background: var(--surface-sunk);
    color: var(--text);
  }
</style>
