<script lang="ts">
  // A strip's plugin chain (a channel's inserts, or an FX bus's plugin effect): CLAP/VST3
  // plugins from the server's list, in order. Add, bypass, drag (or the arrows) to reorder,
  // remove; a plugin's parameters as plain sliders (no plugin windows: the server is
  // headless). Each plugin shows its share of the time for a block of sound (the worst in its
  // tooltip), marked when it is heavy; blocks the plugins didn't finish in time show as a
  // warning while their count grows. On an FX bus a plugin's dry/wet control gets a hint: the return must be all effect.
  import GripVertical from "lucide-svelte/icons/grip-vertical";
  import ChevronUp from "lucide-svelte/icons/chevron-up";
  import ChevronDown from "lucide-svelte/icons/chevron-down";
  import X from "lucide-svelte/icons/x";
  import type { Ctl } from "./channel";
  import { type InsertView, type PluginParam, type PluginStrip, WET_HINT, insertCmd, isMixParam, lateText, moveOp, pluginSetCmd } from "./fx";
  import { LOAD_POLL_MS, loadOf, loadTitle, pctText, pluginLoads } from "./pluginLoad";
  import { plugins } from "./plugins.svelte";
  import { session } from "../session.svelte";
  import Param from "./Param.svelte";
  import Tog from "./Tog.svelte";

  let {
    strip,
    inserts,
    ctl,
    late = 0,
    label = "Plugins",
  }: {
    strip: PluginStrip;
    inserts: InsertView[];
    ctl: Ctl;
    /** Blocks passed on dry just now (the meters' late count while it grows; 0: none). */
    late?: number;
    label?: string;
  } = $props();

  let stripKey = $derived("channel" in strip ? `ch:${strip.channel}` : `fx:${strip.fx}`);
  let pick = $state("");
  let openAt = $state<number | null>(null);
  let params = $state<PluginParam[]>([]);
  let paramsError = $state("");
  let dragFrom = $state<number | null>(null);
  let dropAt = $state<number | null>(null);
  let fxBus = $derived("fx" in strip);
  let lateWords = $derived(lateText(late, fxBus));

  $effect(() => {
    void plugins.load();
  });
  // What each plugin costs changes without an event: read again while there are any.
  let loads = $derived(pluginLoads(session.desk));
  let hasPlugins = $derived(inserts.length > 0);
  $effect(() => {
    if (!hasPlugins) return;
    const t = setInterval(() => void session.reread(), LOAD_POLL_MS);
    return () => clearInterval(t);
  });
  // The parameters close when the chain changes under them (a move, a removal elsewhere).
  let chainSig = $derived(inserts.map((p) => p.key).join("|"));
  let openSig = "";
  $effect(() => {
    if (openAt !== null && chainSig !== openSig) openAt = null;
  });

  const run = (what: string, op: Parameters<typeof insertCmd>[1]) => ctl.run(what, [insertCmd(strip, op)]);

  async function add() {
    const p = plugins.list.find((x) => x.key === pick);
    if (!p) return;
    if (await run(`Adding ${p.name}`, { op: "add", key: p.key })) pick = "";
  }
  function move(from: number, to: number) {
    const op = moveOp(from, to, inserts.length);
    if (op) void run(`Moving ${inserts[from]?.name ?? "the plugin"}`, op);
  }
  function remove(i: number) {
    void run(`Removing ${inserts[i]?.name ?? "the plugin"}`, { op: "remove", index: i });
  }
  async function toggleParams(i: number) {
    if (openAt === i) {
      openAt = null;
      return;
    }
    openAt = i;
    openSig = chainSig;
    params = [];
    paramsError = "";
    try {
      const got = await plugins.params(strip, i);
      if (openAt === i) params = got;
    } catch (e) {
      if (openAt === i) paramsError = e instanceof Error ? e.message : String(e);
    }
  }
  function setParam(i: number, p: PluginParam, v: number) {
    params = params.map((x) => (x.id === p.id ? { ...x, value: v, text: "" } : x));
    ctl.send(`plug:${stripKey}:${i}:${p.id}`, pluginSetCmd(strip, i, p.id, v), v);
  }
  const paramText = (p: PluginParam, v: number) => (p.text && v === p.value ? p.text : String(Math.round(v * 1000) / 1000));
</script>

<div class="chain" data-testid={`plugins-${stripKey}`}>
  <div class="chead">
    <span class="ch">{label}</span>
    {#if lateWords}<span class="late" role="status" title={lateWords}>{lateWords}</span>{/if}
  </div>
  <ol class="list" aria-label={label}>
    {#each inserts as p, i (`${p.key}#${i}`)}
      {@const load = loadOf(loads, strip, i)}
      <li
        class="item"
        class:bypassed={p.bypass}
        class:drop={dropAt === i && dragFrom !== null && dragFrom !== i}
        draggable="true"
        ondragstart={(e) => {
          dragFrom = i;
          e.dataTransfer?.setData("text/plain", String(i));
        }}
        ondragover={(e) => {
          if (dragFrom === null) return;
          e.preventDefault();
          dropAt = i;
        }}
        ondragleave={() => dropAt === i && (dropAt = null)}
        ondrop={(e) => {
          e.preventDefault();
          if (dragFrom !== null) move(dragFrom, i);
          dragFrom = null;
          dropAt = null;
        }}
        ondragend={() => {
          dragFrom = null;
          dropAt = null;
        }}
      >
        <div class="row">
          <span class="grip" aria-hidden="true" title="Drag to reorder"><GripVertical size={14} /></span>
          <span class="pos">{i + 1}</span>
          <span class="pname" title={p.key}>{p.name}</span>
          {#if load && !p.bypass}<span class="load" class:heavy={load.heavy} title={loadTitle(load)} data-testid="plugin-load">{pctText(load.pct)}</span>{/if}
          <span class="fmt">{p.format}</span>
          <Tog label="Bypass" color="#9a5f1a" on={ctl.shownOn(`plug:${stripKey}:${i}:bypass`, p.bypass)} title="Bypassed: kept loaded, the sound passing round it" onclick={() => {
            const on = !ctl.shownOn(`plug:${stripKey}:${i}:bypass`, p.bypass);
            ctl.send(`plug:${stripKey}:${i}:bypass`, insertCmd(strip, { op: "bypass", index: i, on }), on ? 1 : 0);
          }} />
          <button type="button" class="ib" aria-label={`Move ${p.name} up`} disabled={i === 0} onclick={() => move(i, i - 1)}><ChevronUp size={14} /></button>
          <button type="button" class="ib" aria-label={`Move ${p.name} down`} disabled={i === inserts.length - 1} onclick={() => move(i, i + 1)}><ChevronDown size={14} /></button>
          <button type="button" class="btn small" aria-expanded={openAt === i} onclick={() => toggleParams(i)}>{openAt === i ? "Hide" : "Parameters"}</button>
          <button type="button" class="ib del" aria-label={`Remove ${p.name}`} title="Remove" onclick={() => remove(i)}><X size={14} /></button>
        </div>
        {#if openAt === i}
          <div class="params">
            {#if paramsError}
              <p class="err">The parameters couldn't be read: {paramsError}</p>
            {:else if !params.length}
              <p class="none">Reading the parameters…</p>
            {:else}
              {#each params as pp (pp.id)}
                <Param label={pp.name} min={pp.min} max={pp.max} step={(pp.max - pp.min) / 1000 || 0.001} value={ctl.shown(`plug:${stripKey}:${i}:${pp.id}`, pp.value)} format={(v) => paramText(pp, v)} reset={pp.default} onchange={(v) => setParam(i, pp, v)} />
                {#if fxBus && isMixParam(pp.name)}<p class="wet" data-testid="wet-hint">{WET_HINT}</p>{/if}
              {/each}
            {/if}
          </div>
        {/if}
      </li>
    {:else}
      <li class="none">No plugins.</li>
    {/each}
  </ol>
  <div class="add">
    {#if plugins.loaded && !plugins.list.length}
      <span class="none">No CLAP or VST3 plugins on the server.</span>
    {:else}
      <select aria-label="Plugin to add" bind:value={pick} disabled={!plugins.list.length}>
        <option value="">{plugins.loaded ? "Add a plugin…" : plugins.error ? "The plugin list couldn't be read" : "Reading the plugin list…"}</option>
        {#each plugins.list as p (p.key)}<option value={p.key}>{p.name}{p.vendor ? ` · ${p.vendor}` : ""} ({p.format})</option>{/each}
      </select>
      <button type="button" class="btn small" disabled={!pick} onclick={add}>Add</button>
    {/if}
    {#if ctl.admin}
      <button type="button" class="btn small" disabled={plugins.busy} title="Look for plugins on the server again" onclick={() => plugins.load(true)}>{plugins.busy ? "Looking…" : "Rescan"}</button>
    {/if}
  </div>
</div>

<style>
  .chain {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .chead {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }
  .ch {
    font-size: 12px;
    font-weight: 700;
    color: #c5c8d1;
  }
  .late {
    padding: 2px 6px;
    border-radius: 4px;
    background: #4a2a12;
    border: 1px solid #9a5f1a;
    color: #f0c27a;
    font-size: 11.5px;
  }
  .list {
    margin: 0;
    padding: 0;
    list-style: none;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .item {
    border-radius: 6px;
    background: var(--surface-panel);
    border: 1px solid var(--line);
  }
  .item.bypassed .pname {
    color: var(--text-label);
    text-decoration: line-through;
  }
  .item.drop {
    border-color: #7a6be0;
    box-shadow: 0 -2px 0 #7a6be0;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 4px 6px;
  }
  .grip {
    display: flex;
    color: #6b6f7a;
    cursor: grab;
  }
  .pos {
    width: 14px;
    color: var(--text-label);
    font-size: 11px;
    text-align: right;
  }
  .pname {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 12.5px;
    font-weight: 600;
  }
  .load {
    color: var(--text-label);
    font-size: 11.5px;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .load.heavy {
    padding: 1px 5px;
    border-radius: 4px;
    background: #4a2a12;
    border: 1px solid #9a5f1a;
    color: #f0c27a;
    font-weight: 700;
  }
  .fmt {
    padding: 0 4px;
    border-radius: 3px;
    background: #0f1014;
    border: 1px solid var(--line);
    color: #8a8e9a;
    font-size: 10px;
    font-weight: 800;
  }
  .ib {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 24px;
    height: 24px;
    padding: 0;
    border-radius: 5px;
    border: 1px solid #3a3d46;
    background: #22252b;
    color: var(--text);
    cursor: pointer;
  }
  .ib:disabled {
    opacity: 0.4;
    cursor: default;
  }
  .ib.del:hover {
    background: #5a1f24;
  }
  .btn {
    padding: 4px 10px;
    min-height: 24px;
    border-radius: 5px;
    border: 1px solid #3a3d46;
    background: #22252b;
    color: var(--text);
    cursor: pointer;
    font-size: 12px;
    font-weight: 600;
    white-space: nowrap;
  }
  .btn:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .params {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 6px 12px;
    padding: 6px 10px 10px;
    border-top: 1px solid var(--line);
  }
  .add {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  select {
    flex: 1;
    min-width: 0;
    padding: 4px 6px;
    border-radius: 5px;
    border: 1px solid #3a3d46;
    background: #0f1014;
    color: var(--text);
    font-size: 12px;
  }
  .none,
  .err {
    margin: 0;
    padding: 4px 2px;
    color: var(--text-label);
    font-size: 12px;
  }
  .err {
    color: #f0a0a0;
  }
  .wet {
    margin: 0;
    align-self: center;
    padding: 4px 8px;
    border-left: 2px solid #b8456b;
    color: #e6c7d3;
    font-size: 11.5px;
    line-height: 1.35;
  }
</style>
