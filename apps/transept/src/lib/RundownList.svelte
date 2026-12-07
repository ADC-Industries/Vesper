<script lang="ts">
  // Library ▸ Rundowns, the list column: every rundown with its date, items and planned length,
  // the switcher's active one marked, and New (admins: a rundown for today). The one picked is
  // edited by RundownEditor (shared through `rundownPick`; none picked: the first).
  import Plus from "lucide-svelte/icons/plus";
  import Button from "@vesper/ui/Button.svelte";
  import * as run from "./rundownActions";
  import { rundownPick } from "./rundownPick.svelte";
  import { session } from "./session.svelte";
  import { toasts } from "./toasts.svelte";
  import { unsaved } from "./unsaved.svelte";
  import { clock, totalLength } from "./rundown";

  let rundowns = $derived(session.transept?.rundowns ?? []);
  let canEdit = $derived(session.role === "admin");
  let pickedId = $derived((rundowns.find((r) => r.id === rundownPick.id) ?? rundowns[0])?.id ?? null);
  let busy = $state(false);

  function freeName(): string {
    const taken = new Set(rundowns.map((r) => r.name.toLowerCase()));
    for (let n = rundowns.length + 1; ; n++) if (!taken.has(`rundown ${n}`)) return `Rundown ${n}`;
  }

  /** Picks a rundown; the editor's unsaved changes are asked about first. */
  function pick(id: string) {
    if (id !== pickedId) unsaved.leave(() => (rundownPick.id = id));
  }

  async function create() {
    if (busy) return;
    if (unsaved.pending) return unsaved.leave(() => void create());
    busy = true;
    try {
      const d = new Date();
      const date = `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
      const r = await run.saveRundown(null, { name: freeName(), date, items: [] });
      if (r) rundownPick.id = r.id;
    } catch (e) {
      toasts.error("Couldn't make a rundown", e);
    } finally {
      busy = false;
    }
  }
</script>

<div class="rundowns" data-testid="rundown-list">
  <div class="shead">
    <h2 class="label">Rundowns</h2>
    {#if canEdit}<Button size="sm" variant="primary" icon={Plus} disabled={busy || rundowns.length >= 64} onclick={() => void create()} data-testid="rundown-new">New</Button>{/if}
  </div>
  {#if !rundowns.length}
    <p class="quiet">{canEdit ? "No rundowns yet. New makes one for today." : "No rundowns yet. A site admin makes them here."}</p>
  {:else}
    <ul class="rlist">
      {#each rundowns as r (r.id)}
        {@const t = totalLength(r.items)}
        <li>
          <button type="button" class="rrow" class:on={r.id === pickedId} aria-pressed={r.id === pickedId} onclick={() => pick(r.id)} data-testid="rundown-row">
            <span class="rname"><span class="rn">{r.name}</span>{#if r.id === session.transept?.rundown?.rundown}<span class="active">Active</span>{/if}</span>
            <span class="rmeta">{r.date ?? "No date"} · {r.items.length} item{r.items.length === 1 ? "" : "s"}{t.seconds ? ` · ${clock(t.seconds)}` : ""}</span>
          </button>
        </li>
      {/each}
    </ul>
  {/if}
</div>

<style>
  .rundowns {
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-height: 0;
  }
  .shead {
    display: flex;
    align-items: center;
    gap: 10px;
    min-height: 30px;
  }
  .label {
    margin: 0;
    flex: 1;
    font-size: var(--fs-xs);
    font-weight: 600;
    letter-spacing: var(--label-tracking);
    text-transform: uppercase;
    color: var(--text-label);
  }
  .quiet {
    margin: 0;
    color: var(--text-meta);
    font-size: var(--fs-sm);
  }
  .rlist {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .rrow {
    width: 100%;
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 8px 10px;
    border: 0;
    border-radius: var(--r);
    background: transparent;
    color: var(--text);
    text-align: left;
    font: inherit;
    cursor: pointer;
  }
  .rrow:hover {
    background: var(--surface-raised);
  }
  .rrow.on {
    background: var(--accent-sel);
  }
  .rname {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    font-weight: 600;
  }
  .rn {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .active {
    flex: none;
    padding: 0 5px;
    border-radius: var(--r-xs);
    background: #1e6b3a;
    color: #fff;
    font-size: var(--fs-2xs);
    font-weight: 800;
    letter-spacing: 0.06em;
    text-transform: uppercase;
  }
  .rmeta {
    font-size: var(--fs-xs);
    color: var(--text-label);
  }
</style>
