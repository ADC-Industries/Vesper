<script lang="ts">
  // Config ▸ Output ▸ Multiview: which layout the engine's multiview draws (`PUT
  // /api/v1/transept/multiview`, admins; saved at once, no restart, never touches program). The
  // multiview is the picture the live thumbnails are cut from; a scene it leaves out shows a
  // picture the engine draws every few seconds instead (./SceneStill).
  import type { MultiviewLayout, PutMultiviewLayout, TranseptStatus } from "$protocol";
  import { session } from "./session.svelte";
  import { toasts } from "./toasts.svelte";
  import { MULTIVIEW_LAYOUTS, checkOnly } from "./sceneThumb";

  let t = $derived(session.transept);
  let canEdit = $derived(session.role === "admin");
  let offered = $derived(session.server?.capabilities.includes("transeptThumbs") ?? false);
  let busy = $state(false);
  let current = $derived<MultiviewLayout>(t?.multiviewLayout ?? "all");
  let group = $state<HTMLElement | null>(null);

  async function pick(layout: MultiviewLayout) {
    const conn = session.conn;
    if (!conn || busy || layout === current) return;
    busy = true;
    try {
      const st = await conn.rest.request<TranseptStatus>("PUT", "/transept/multiview", { layout } satisfies PutMultiviewLayout);
      if (session.conn === conn) session.transept = st;
    } catch (e) {
      if (session.conn === conn) toasts.error("Couldn't change the multiview", e);
    } finally {
      busy = false;
      // Refused (or another change won): the ticks follow the layout in use.
      if (group) checkOnly(group.querySelectorAll<HTMLInputElement>("input[type=radio]"), current);
    }
  }
</script>

{#if offered}
  <section class="card" aria-label="Multiview" data-testid="config-multiview">
    <h2>Multiview</h2>
    <p class="sub">The picture the live thumbnails in Switcher and Library are cut from. Scenes it leaves out show a picture drawn every few seconds.</p>
    <div class="layouts" role="radiogroup" aria-label="Multiview layout" bind:this={group}>
      {#each MULTIVIEW_LAYOUTS as l (l.value)}
        {@const on = current === l.value}
        <label class="lay" class:on>
          <input type="radio" name="multiview-layout" value={l.value} checked={on} disabled={!canEdit || busy} onchange={() => void pick(l.value)} />
          <span class="draw" class:buses={l.boxes === 0} aria-hidden="true">
            <span class="big pvw"></span><span class="big pgm"></span>
            {#each { length: l.boxes } as _, i (i)}<span class="small"></span>{/each}
          </span>
          <span class="vt"><span class="vname">{l.label}</span><span class="vsub">{l.note}</span></span>
        </label>
      {/each}
    </div>
  </section>
{/if}

<style>
  .card {
    padding: 16px;
    border-radius: var(--r-card);
    background: var(--surface-panel);
    border: 1px solid var(--line);
    display: flex;
    flex-direction: column;
    gap: 12px;
    max-width: 1000px;
    box-sizing: border-box;
  }
  h2 {
    margin: 0;
    font-size: var(--fs);
    font-weight: 800;
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: var(--text-2);
  }
  .sub {
    margin: 0;
    color: var(--text-meta);
    font-size: var(--fs-sm);
    line-height: 1.45;
  }
  .layouts {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(210px, 1fr));
    gap: 8px;
  }
  .lay {
    position: relative;
    display: flex;
    gap: 12px;
    align-items: flex-start;
    padding: 10px 12px;
    border-radius: var(--r-card);
    border: 1px solid var(--line);
    background: var(--surface-sunk);
    cursor: pointer;
  }
  .lay:hover:not(.on) {
    background: var(--surface-raised);
  }
  .lay.on {
    border-color: var(--accent);
    background: var(--accent-sel-2);
  }
  .lay:has(input:disabled) {
    cursor: default;
  }
  .lay input {
    position: absolute;
    opacity: 0;
    pointer-events: none;
  }
  .lay:has(input:focus-visible) {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .draw {
    flex: none;
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    grid-template-rows: 2fr 1fr 1fr;
    gap: 2px;
    width: 64px;
    height: 36px;
    padding: 2px;
    border-radius: 3px;
    background: #000;
    box-sizing: border-box;
  }
  .draw.buses {
    grid-template-rows: 1fr 2fr 1fr;
  }
  .big {
    grid-column: span 2;
    border-radius: 1px;
  }
  .draw.buses .big {
    grid-row: 2;
  }
  .pvw {
    background: #2f6b46;
  }
  .pgm {
    background: #8a2f36;
  }
  .small {
    background: var(--text-faint);
    border-radius: 1px;
  }
  .vt {
    display: flex;
    flex-direction: column;
    gap: 3px;
    min-width: 0;
  }
  .vname {
    font-weight: 700;
    color: var(--text);
  }
  .vsub {
    color: var(--text-meta);
    font-size: var(--fs-sm);
    line-height: 1.4;
  }
</style>
