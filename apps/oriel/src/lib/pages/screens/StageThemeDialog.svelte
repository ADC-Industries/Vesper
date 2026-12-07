<script lang="ts">
  // A stage screen's theme (a stage layout), opened from the Looks view's Theme picker ("Edit
  // theme…", and after "New theme…"): its name, picture, "On this layout" checkboxes that add or
  // remove its data-link elements (../stage/compose.ts) with their settings, the chord view for
  // musicians, "Design freely…" (the slide editor), Duplicate and Delete. What the Stage page
  // had beside its layout list.
  import type { Accidentals, ChordView, DataLink, StageLayoutEntry } from "$protocol";
  import { chordViewText } from "../../edit/chords";
  import { Button, Dialog, SectionLabel, Slider } from "@vesper/ui";
  import type { Connection } from "@vesper/client";
  import { shell } from "../../state/shell.svelte";
  import { stageState } from "../../state/stage.svelte";
  import { timersState } from "../../state/timers.svelte";
  import { STAGE_ELEMENTS, composition, compositionText, currentTextSize, layoutClock24, layoutTimer, relinkOps, textSizeOps, toggleOps, type StageElementKind } from "../stage/compose";

  let {
    conn,
    layoutId,
    onclose,
    onduplicated,
  }: {
    conn: Connection;
    layoutId: string;
    onclose: () => void;
    /** A copy was made (the caller may show it on the screen). */
    onduplicated?: (e: StageLayoutEntry) => void;
  } = $props();

  // svelte-ignore state_referenced_locally
  const timerValues = conn.timerValues;

  let layout = $derived<StageLayoutEntry | null>(stageState.stageLayoutDocs.find((l) => l.id === layoutId) ?? null);
  let comp = $derived(composition(layout?.slide));
  let timerId = $derived(layoutTimer(layout?.slide));
  let clock24 = $derived(layoutClock24(layout?.slide));
  let textSize = $derived(currentTextSize(layout?.slide));
  let view = $derived<ChordView>(layout?.chords ?? {});
  let hasChordLinks = $derived((layout?.slide?.elements ?? []).some((e) => e.dataLink?.type === "chordChart" || e.dataLink?.type === "songKey"));
  let confirmDelete = $state(false);

  async function guard(what: string, fn: () => Promise<unknown>) {
    try {
      await fn();
    } catch (e) {
      conn.pushNotice("error", `${what} failed: ${e instanceof Error ? e.message : String(e)}`);
    }
    await stageState.load();
  }

  function rename(name: string) {
    const l = layout;
    const n = name.trim();
    if (!l || !n || n === l.name) return;
    const { revision, ...doc } = l;
    void guard("Rename", () => conn.rest.updateStageLayout({ ...doc, name: n }, revision));
  }

  function setView(patch: Partial<ChordView>) {
    const l = layout;
    if (!l) return;
    const next: ChordView = { ...(l.chords ?? {}), ...patch };
    for (const k of Object.keys(next) as (keyof ChordView)[]) if (next[k] === undefined) delete next[k];
    const { revision, ...doc } = l;
    void guard("Chords", () => conn.rest.updateStageLayout({ ...doc, chords: next }, revision));
  }

  const size = () => ({ width: layout?.size?.width ?? 1920, height: layout?.size?.height ?? 1080 });

  function toggle(kind: StageElementKind, on: boolean) {
    if (!layout) return;
    const first = timersState.timerDocs[0];
    const ops = toggleOps(layout.slide, kind, on, { ...size(), timer: first ? { id: first.id, ...(first.name ? { name: first.name } : {}) } : null, use24Hour: timersState.clock24 });
    const label = STAGE_ELEMENTS.find((x) => x.kind === kind)!.label;
    void stageState.editStageLayout(layout.id, on ? `Add ${label}` : `Remove ${label}`, ops);
  }

  function setTimer(id: string) {
    if (!layout) return;
    const t = timersState.timerDocs.find((x) => x.id === id);
    const ops = relinkOps(layout.slide, "timer", (old): DataLink => {
      const { timer: _old, ...base } = old.type === "timer" ? old : { type: "timer" as const };
      return t ? { ...base, timer: { id: t.id, ...(t.name ? { name: t.name } : {}) } } : base;
    });
    void stageState.editStageLayout(layout.id, "Stage Timer", ops);
  }

  function setClock(use24: boolean) {
    if (!layout) return;
    const ops = relinkOps(layout.slide, "clock", (old) => ({ ...(old.type === "clock" ? old : {}), type: "clock", format: { ...(old.type === "clock" ? old.format : {}), use24Hour: use24 } }));
    void stageState.editStageLayout(layout.id, "Clock Format", ops);
  }

  function setSize(px: number) {
    if (layout) void stageState.editStageLayout(layout.id, "Text Size", textSizeOps(layout.slide, Math.round(px)));
  }

  function duplicate() {
    const l = layout;
    if (!l) return;
    const { id: _id, revision: _r, sortKey: _s, import: _i, ...rest } = l;
    void guard("Duplicate", async () => {
      const e = await conn.rest.createStageLayout({ ...rest, name: `${l.name || "Theme"} copy` });
      await stageState.load();
      onduplicated?.(e);
    });
  }

  function remove() {
    const l = layout;
    confirmDelete = false;
    if (!l) return;
    void guard("Delete", () => conn.rest.deleteStageLayout(l.id, l.revision)).then(onclose);
  }

  function design() {
    const id = layout?.id;
    if (!id) return;
    onclose();
    void stageState.openStageLayout(id);
  }
</script>

<Dialog title="Stage theme" width={780} onclose={onclose}>
  {#if layout}
    <div class="body" data-testid="stage-theme-dialog">
      <div class="left">
        {#key layout.revision}
          <input class="name" aria-label="Theme name" value={layout.name ?? ""} maxlength={64} onchange={(e) => rename(e.currentTarget.value)} onkeydown={(e) => e.stopPropagation()} data-testid="stage-theme-name" />
        {/key}
        <div class="frame" style:aspect-ratio={`${layout.size?.width ?? 1920} / ${layout.size?.height ?? 1080}`}>
          <img src={conn.rest.stageLayoutThumbnailUrl(layout.id, 640, layout.revision)} alt={`${layout.name || "Theme"} as designed`} />
        </div>
        <p class="hint">{compositionText(layout.slide)}</p>
        <div class="acts">
          <Button variant="primary" onclick={design} title="Open the theme in the slide editor: place, size and style anything, add any data link" data-testid="design-freely">Design freely…</Button>
          <Button onclick={duplicate} data-testid="stage-theme-duplicate">Duplicate</Button>
          <Button variant="danger" onclick={() => (confirmDelete = true)} data-testid="stage-theme-delete">Delete</Button>
        </div>
        <p class="hint">Move, resize and style the elements in the slide editor; the checkboxes add and remove them.</p>
        {#if confirmDelete}
          <div class="confirm" role="alert">
            <span>Delete “{layout.name || "Theme"}”? Looks that show it on a stage screen show the screen's default instead.</span>
            <Button size="sm" onclick={() => (confirmDelete = false)}>Cancel</Button>
            <Button size="sm" variant="danger" onclick={remove} data-testid="stage-theme-delete-ok">Delete</Button>
          </div>
        {/if}
      </div>

      <div class="right">
        <SectionLabel>On this theme</SectionLabel>
        {#each STAGE_ELEMENTS as el (el.kind)}
          <label class="erow">
            <input type="checkbox" checked={comp[el.kind]} onchange={(e) => toggle(el.kind, e.currentTarget.checked)} data-testid={`stage-el-${el.kind}`} />
            <span class="ename">{el.label}</span>
            {#if el.kind === "timer" && timerId !== null}
              <span class="ehint">{timerId ? (timersState.timerDocs.find((t) => t.id === timerId)?.name ?? "missing timer") : "last started"}</span>
            {/if}
          </label>
        {/each}

        <SectionLabel>Element settings</SectionLabel>
        <label class="f">
          Timer to show
          <select value={timerId ?? ""} disabled={timerId === null} onchange={(e) => setTimer(e.currentTarget.value)}>
            <option value="">Most recently started</option>
            {#each timersState.timerDocs as t (t.id)}
              {@const v = $timerValues[t.id]}
              <option value={t.id}>{t.name || "Timer"}{v ? ` · ${v.display}` : ""}</option>
            {/each}
          </select>
        </label>
        <button
          class="link"
          onclick={() => {
            onclose();
            shell.appAction("pageTimers");
          }}>Create or edit timers in Timers</button
        >
        <label class="f">
          Clock format
          <select value={clock24 ? "24" : "12"} disabled={clock24 === null} onchange={(e) => setClock(e.currentTarget.value === "24")}>
            <option value="12">12-hour</option>
            <option value="24">24-hour</option>
          </select>
        </label>
        <div class="f">
          <span>Current slide text size</span>
          {#key `${layout.revision}`}
            <Slider label="Current slide text size" value={textSize ?? 110} min={40} max={200} step={2} disabled={textSize === null} format={(v) => `${v} px`} onchange={setSize} />
          {/key}
        </div>

        <SectionLabel>Chords for musicians</SectionLabel>
        <div class="chordview" data-testid="stage-chords">
          <label class="f">
            Capo
            <select value={view.capo ?? 0} onchange={(e) => setView({ capo: Number(e.currentTarget.value) || undefined })} data-testid="stage-capo">
              {#each Array.from({ length: 10 }, (_, i) => i) as c (c)}<option value={c}>{c ? `Fret ${c}` : "No capo"}</option>{/each}
            </select>
          </label>
          <label class="f">
            Transpose
            <select value={view.transpose ?? 0} onchange={(e) => setView({ transpose: Number(e.currentTarget.value) || undefined })} data-testid="stage-transpose">
              {#each Array.from({ length: 13 }, (_, i) => i - 6) as t (t)}<option value={t}>{t ? `${t > 0 ? "+" : ""}${t} semitone${Math.abs(t) === 1 ? "" : "s"}` : "None"}</option>{/each}
            </select>
          </label>
          <label class="f">
            Sharps / flats
            <select value={view.accidentals ?? "auto"} onchange={(e) => setView({ accidentals: e.currentTarget.value === "auto" ? undefined : (e.currentTarget.value as Accidentals) })} data-testid="stage-accidentals">
              <option value="auto">By key</option>
              <option value="sharps">Sharps</option>
              <option value="flats">Flats</option>
            </select>
          </label>
          <label class="f">
            Chords as
            <select value={view.notation ?? "letters"} onchange={(e) => setView({ notation: e.currentTarget.value === "nashville" ? "nashville" : undefined })} data-testid="stage-notation">
              <option value="letters">Letters</option>
              <option value="nashville">Numbers</option>
            </select>
          </label>
        </div>
        <p class="hint">{chordViewText(view)}{hasChordLinks ? "" : ". This theme has no chord chart: start one from the Musician (Chords) template."}</p>
      </div>
    </div>
  {:else}
    <p class="hint">This theme is gone.</p>
  {/if}
  {#snippet footer()}
    <Button onclick={onclose}>Done</Button>
  {/snippet}
</Dialog>

<style>
  .body {
    display: flex;
    flex-wrap: wrap;
    gap: 20px;
    max-height: min(70vh, 640px);
    overflow-y: auto;
  }
  .left {
    flex: 1 1 340px;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .right {
    flex: 1 1 280px;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .name {
    font-size: var(--fs-title);
    font-weight: 600;
    padding: 4px 6px;
  }
  .frame {
    position: relative;
    background: #000;
    border-radius: var(--r);
    box-shadow: 0 0 0 1px var(--line);
    overflow: hidden;
  }
  .frame img {
    width: 100%;
    height: 100%;
    object-fit: contain;
    display: block;
  }
  .acts {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .confirm {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    padding: 8px 10px;
    border-radius: var(--r);
    border: 1px solid var(--danger, var(--line-strong));
    font-size: var(--fs-sm);
  }
  .confirm span {
    flex: 1 1 200px;
  }
  .hint {
    margin: 0;
    color: var(--text-meta);
    font-size: var(--fs-sm);
  }
  .erow {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 6px 10px;
    border-radius: var(--r);
    border: 1px solid var(--line);
    background: var(--surface-raised);
  }
  .erow input {
    width: 16px;
    height: 16px;
  }
  .ename {
    flex: 1;
  }
  .ehint {
    color: var(--text-meta);
    font-size: var(--fs-xs);
  }
  .f {
    display: flex;
    flex-direction: column;
    gap: 4px;
    color: var(--text-label);
    font-size: var(--fs-xs);
  }
  .f select {
    width: 100%;
  }
  .chordview {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 6px 8px;
  }
  .link {
    align-self: flex-start;
    padding: 0;
    border: 0;
    background: none;
    color: var(--accent-link);
    font-size: var(--fs-sm);
  }
  .link:hover {
    color: var(--accent-link-hover);
    text-decoration: underline;
  }
</style>
