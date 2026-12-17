<script lang="ts">
  // What goes into the matrix mixes (IDN's matrix `sources`: the main bus, the auxes, the groups
  // and the FX returns, each on or off at a level). `grid`: every matrix mix side by side, a
  // source a row (the Matrix tab's "Contents" screen); a cell's dot switches the source on or off,
  // dragging its level up or down sets it, a double-click puts it at 0 dB. One matrix (the bus
  // editor's Contents tab): a slider a source, in three columns.
  import type { Ctl } from "./channel";
  import { gainText } from "./channel";
  import { type MatrixSource, matrixSourceCmd, sourceCode, sourceName, sourceLevel } from "./bus";
  import { OFF_DB, dbText } from "./law";
  import DragValue from "./DragValue.svelte";
  import Param from "./Param.svelte";

  type Names = Parameters<typeof sourceName>[1];
  interface Matrix {
    index: number;
    name: string;
    color: string;
    sources: MatrixSource[];
    /** The sources the desk holds for it. */
    held: number;
  }

  let { matrices, names, ctl, grid = false, onopen = undefined }: { matrices: Matrix[]; names: Names; ctl: Ctl; grid?: boolean; onopen?: (index: number) => void } = $props();

  const key = (m: number, i: number) => `bus:matrix:${m}:src${i}`;
  /** A source's level as shown (−∞ while off). */
  const levelOf = (m: Matrix, s: MatrixSource) => ctl.shown(key(m.index, s.i), s.on ? s.level : OFF_DB);
  /** The matrix's sources as shown (changes on their way included): a whole list sent to a
   *  desk holding fewer keeps them. */
  const shownSources = (m: Matrix): MatrixSource[] =>
    m.sources.map((s) => {
      const db = levelOf(m, s);
      return db > OFF_DB ? { ...s, on: true, level: db } : { ...s, on: false };
    });
  function setLevel(m: Matrix, s: MatrixSource, db: number) {
    ctl.send(key(m.index, s.i), matrixSourceCmd(m.index, shownSources(m), s, sourceLevel(db), m.held), db);
  }
  function toggle(m: Matrix, s: MatrixSource) {
    const on = levelOf(m, s) > OFF_DB;
    const lv = on ? OFF_DB : s.level > OFF_DB ? s.level : 0;
    ctl.send(key(m.index, s.i), matrixSourceCmd(m.index, shownSources(m), s, on ? { on: false } : { on: true, level: lv }, m.held), lv);
  }
  /** The sources in their families, for the headings. */
  const FAMILIES: { kind: MatrixSource["kind"]; title: string }[] = [
    { kind: "main", title: "Main" },
    { kind: "group", title: "Groups" },
    { kind: "aux", title: "Aux buses" },
    { kind: "fx", title: "FX returns" },
  ];
  let rows = $derived(FAMILIES.map((f) => ({ ...f, list: (matrices[0]?.sources ?? []).filter((s) => s.kind === f.kind) })).filter((f) => f.list.length));
  /** One matrix's three columns: Main and the FX returns, the groups, the auxes. */
  let columns = $derived([["main", "fx"], ["group"], ["aux"]].map((kinds) => rows.filter((r) => kinds.includes(r.kind))).filter((c) => c.length));
  const levelText = (db: number) => (db <= OFF_DB ? "off" : `${dbText(db)} dB`);
  // The slider's range for a level (the off position below its bottom).
  const MIN = -60;
</script>

{#if grid}
  <div class="grid" style:--cols={matrices.length} role="table" aria-label="Matrix contents" data-testid="matrix-grid">
    <div class="row head" role="row">
      <span class="src" role="columnheader">Source</span>
      {#each matrices as m (m.index)}
        <span class="mh" role="columnheader">
          <button type="button" class="mname" style:border-top-color={m.color || "#7a5bd6"} title={`Open ${m.name}'s editor`} onclick={() => onopen?.(m.index)}>
            <span class="code">M{m.index}</span>
            <span class="nm">{m.name}</span>
          </button>
        </span>
      {/each}
    </div>
    {#each rows as f (f.kind)}
      <div class="row fam" role="row"><span class="famname" role="rowheader">{f.title}</span></div>
      {#each f.list as s (s.i)}
        <div class="row" role="row">
          <span class="src" role="rowheader" title={sourceName(s, names)}><span class="scode">{sourceCode(s)}</span>{sourceName(s, names)}</span>
          {#each matrices as m (m.index)}
            {@const ms = m.sources.find((x) => x.i === s.i) ?? s}
            {@const db = levelOf(m, ms)}
            {@const on = db > OFF_DB}
            <span class="cell" class:on role="cell" data-testid={`mx-${m.index}-${s.i}`}>
              <button type="button" class="dot" class:on aria-pressed={on} aria-label={`${sourceName(s, names)} into ${m.name}: ${on ? "on" : "off"}`} title={`${sourceName(s, names)} into ${m.name}: ${on ? "click to take it out" : "click to put it in"}`} onclick={() => toggle(m, ms)}></button>
              {#if on}
                <DragValue label={`${sourceName(s, names)} into ${m.name}`} value={db} min={MIN} max={10} step={0.5} per={3} format={(v) => gainText(v).replace(" dB", "")} onchange={(v) => setLevel(m, ms, v)} onreset={() => setLevel(m, ms, 0)} />
              {:else}
                <span class="offtxt" aria-hidden="true">—</span>
              {/if}
            </span>
          {/each}
        </div>
      {/each}
    {/each}
  </div>
{:else if matrices[0]}
  {@const m = matrices[0]}
  <div class="single" data-testid="matrix-single">
    {#each columns as col, ci (ci)}
      <div class="col">
        {#each col as f (f.kind)}
          <section class="fam1" aria-label={f.title}>
            <h4>{f.title}</h4>
            <div class="list">
              {#each f.list as s (s.i)}
                {@const ms = m.sources.find((x) => x.i === s.i) ?? s}
                {@const db = levelOf(m, ms)}
                {@const on = db > OFF_DB}
                <div class="srow" class:on>
                  <button type="button" class="dot" class:on aria-pressed={on} aria-label={`${sourceName(s, names)}: ${on ? "on" : "off"}`} title={on ? "Take it out of this mix" : "Put it in this mix"} onclick={() => toggle(m, ms)}></button>
                  <span class="scode">{sourceCode(s)}</span>
                  <Param label={sourceName(s, names)} min={MIN - 0.5} max={10} step={0.5} value={on ? Math.max(db, MIN) : MIN - 0.5} format={() => levelText(db)} reset={0} onchange={(v) => setLevel(m, ms, v < MIN ? OFF_DB : v)} />
                </div>
              {/each}
            </div>
          </section>
        {/each}
      </div>
    {/each}
  </div>
{/if}

<style>
  .grid {
    display: flex;
    flex-direction: column;
    min-width: max-content;
  }
  .row {
    display: grid;
    grid-template-columns: 180px repeat(var(--cols), minmax(92px, 1fr));
    align-items: stretch;
    border-bottom: 1px solid #1f2127;
  }
  .row.head {
    position: sticky;
    top: 0;
    z-index: 1;
    background: var(--surface-panel);
    border-bottom: 1px solid var(--line);
  }
  .row.fam {
    display: block;
    border-bottom: 0;
  }
  .famname {
    display: block;
    padding: 10px 8px 4px;
    font-size: 11px;
    font-weight: 600;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: var(--text-label);
  }
  .src {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    padding: 3px 8px;
    font-size: 12.5px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .scode {
    flex: none;
    min-width: 28px;
    color: #8a8e9a;
    font-size: 11px;
    font-weight: 700;
  }
  .mh {
    padding: 4px;
  }
  .mname {
    width: 100%;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 1px;
    padding: 4px 4px 5px;
    border-radius: 5px;
    border: 1px solid #3a3d46;
    border-top: 3px solid;
    background: #22252b;
    color: var(--text);
    cursor: pointer;
  }
  .mname:hover {
    background: #2a2d35;
  }
  .mname .code {
    font-size: 11px;
    color: #8a8e9a;
    font-weight: 700;
  }
  .mname .nm {
    max-width: 100%;
    font-size: 12.5px;
    font-weight: 700;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .cell {
    height: 30px;
    box-sizing: border-box;
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 2px 6px;
    border-left: 1px solid #1f2127;
  }
  .cell.on {
    background: rgba(122, 91, 214, 0.12);
  }
  .cell :global(.dv) {
    flex: 1;
  }
  .dot {
    flex: none;
    width: 16px;
    height: 16px;
    padding: 0;
    border-radius: 50%;
    border: 2px solid #4a4e59;
    background: transparent;
    cursor: pointer;
  }
  .dot.on {
    border-color: #a99bff;
    background: #7a5bd6;
  }
  .offtxt {
    color: #4a4e59;
    font-size: 12px;
  }
  .single {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 12px;
    align-items: start;
  }
  .fam1 {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 10px 12px;
    border-radius: 8px;
    background: #15161a;
    border: 1px solid var(--line);
  }
  .col {
    display: flex;
    flex-direction: column;
    gap: 12px;
    min-width: 0;
  }
  h4 {
    margin: 0;
    font-size: 11px;
    font-weight: 600;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: var(--text-label);
  }
  .list {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .srow {
    display: grid;
    grid-template-columns: 16px 30px minmax(0, 1fr);
    align-items: center;
    gap: 6px;
    padding: 2px 4px;
    border-radius: 5px;
  }
  .srow.on {
    background: rgba(122, 91, 214, 0.1);
  }
</style>
