<script lang="ts">
  // Config ▸ Captions: where captions go (closed captions in the stream and the recordings, a
  // band in the picture, both, or off), where the lines come from (Vesper's live captions, or
  // typed only), the roll-up lines in the picture and the quiet seconds before they clear
  // (`PUT /api/v1/transept/captions`, admins; operators read it). Kept in a draft until Save;
  // the server's field errors land on their field.
  import Lock from "lucide-svelte/icons/lock";
  import RotateCcw from "lucide-svelte/icons/rotate-ccw";
  import Info from "lucide-svelte/icons/info";
  import Button from "@vesper/ui/Button.svelte";
  import Field from "@vesper/ui/Field.svelte";
  import Segmented from "@vesper/ui/Segmented.svelte";
  import Select from "@vesper/ui/Select.svelte";
  import { ApiRequestError, errorText } from "@vesper/client";
  import type { TranseptCaptions, TranseptCaptionsMode, TranseptCaptionsSource } from "$protocol";
  import { session } from "./session.svelte";
  import { CAPTION_CLEAR_MAX_S, CAPTION_LINES_MAX, DEFAULT_CAPTIONS, MODES, SOURCES, clearText, isClosed, isPicture, setupChanged, setupErrors } from "./captions";
  import * as cap from "./captionsActions";
  import { unsaved } from "./unsaved.svelte";

  let c = $derived(session.transept?.captions);
  let kept = $derived(c?.settings ?? DEFAULT_CAPTIONS);
  let canEdit = $derived(session.role === "admin");
  /** The admin's changes before Save; null: as kept. */
  let draft = $state.raw<TranseptCaptions | null>(null);
  let shown = $derived(draft ?? kept);
  let errors = $state<Partial<Record<"lines" | "clearAfterS", string>>>({});
  let general = $state<string | null>(null);
  let busy = $state(false);
  let changed = $derived(setupChanged(shown, kept));

  function edit(patch: Partial<TranseptCaptions>) {
    draft = { ...shown, ...patch };
    for (const k of Object.keys(patch)) delete errors[k as keyof typeof errors];
  }

  /** Saves; true when the server took the setup. */
  async function save(): Promise<boolean> {
    if (!changed || busy) return !changed;
    general = null;
    errors = setupErrors(shown);
    if (Object.keys(errors).length) return false;
    busy = true;
    try {
      if (await cap.saveSetup(shown)) {
        draft = null;
        return true;
      }
      return false;
    } catch (err) {
      const f = err instanceof ApiRequestError ? err.field : null;
      if (f === "lines" || f === "clearAfterS") errors = { [f]: errorText(err) };
      else general = errorText(err);
      return false;
    } finally {
      busy = false;
    }
  }

  function revert() {
    draft = null;
    errors = {};
    general = null;
  }

  // Another section or page with changes: asked first.
  $effect(() => unsaved.register({ what: () => "the captions setup", dirty: () => canEdit && changed, save, discard: revert }));

  const lineOptions = Array.from({ length: CAPTION_LINES_MAX }, (_, i) => ({ value: String(i + 1), label: i === 0 ? "1 line" : `${i + 1} lines` }));
  const clearOptions = [0, 3, 4, 6, 8, 10, 15, 20, 30, 45, CAPTION_CLEAR_MAX_S].map((s) => ({ value: String(s), label: s === 0 ? "Never" : `${s} s` }));
</script>

<div class="captions-setup" data-testid="config-captions">
  {#if !c}
    <p class="note" role="status"><Info size={14} aria-hidden="true" /> This server has no captions for Transept: update it.</p>
  {:else}
    {#if !canEdit}
      <span class="readonly" data-testid="captions-readonly"><Lock size={14} aria-hidden="true" /> Only a site admin sets captions up. Operators turn them on and type lines on the Switcher page.</span>
    {/if}
    <section class="card" aria-label="Where captions go">
      <h2 class="label">Where captions go</h2>
      {#if canEdit}
        <Segmented label="Where captions go" options={MODES.map((m) => ({ value: m.value, label: m.label }))} value={shown.mode} onchange={(v: TranseptCaptionsMode) => edit({ mode: v })} />
      {:else}
        <p class="value">{MODES.find((m) => m.value === shown.mode)?.label}</p>
      {/if}
      <p class="hint">{MODES.find((m) => m.value === shown.mode)?.hint}</p>
      {#if isClosed(shown.mode)}
        <p class="hint">Closed captions are two rolling rows, sent at about 15 characters a second (what line 21 carries).</p>
      {/if}
    </section>

    <section class="card" aria-label="Where the lines come from" class:dim={shown.mode === "off"}>
      <h2 class="label">Where the lines come from</h2>
      <div class="sources" role="radiogroup" aria-label="Where the lines come from">
        {#each SOURCES as s (s.value)}
          <label class="source" class:on={shown.source === s.value}>
            <input type="radio" name="captions-source" value={s.value} checked={shown.source === s.value} disabled={!canEdit} onchange={() => edit({ source: s.value as TranseptCaptionsSource })} />
            <span class="txt"><span class="nm">{s.label}</span><span class="hint">{s.hint}</span></span>
          </label>
        {/each}
      </div>
      {#if shown.source === "vesper"}
        <p class="hint">Vesper's live captions run on this server and are set up in Oriel (Captions). Only their final lines go out: closed captions can't take a word back.</p>
      {/if}
    </section>

    <section class="card" aria-label="Timing and lines" class:dim={shown.mode === "off"}>
      <h2 class="label">Lines and clearing</h2>
      <div class="row">
        <Field label="Lines in the picture" for="captions-lines" error={errors.lines} hint={isPicture(shown.mode) ? "Rolling up: the newest at the bottom." : "Used when captions are shown in the picture."}>
          <Select id="captions-lines" options={lineOptions} value={String(shown.lines)} disabled={!canEdit} onchange={(v) => edit({ lines: Number(v) })} data-testid="captions-lines" />
        </Field>
        <Field label="Clear after quiet" for="captions-clear" error={errors.clearAfterS} hint={clearText(shown.clearAfterS)}>
          <Select
            id="captions-clear"
            options={clearOptions.some((o) => o.value === String(shown.clearAfterS)) ? clearOptions : [...clearOptions, { value: String(shown.clearAfterS), label: `${shown.clearAfterS} s` }]}
            value={String(shown.clearAfterS)}
            disabled={!canEdit}
            onchange={(v) => edit({ clearAfterS: Number(v) })}
            data-testid="captions-clear"
          />
        </Field>
      </div>
    </section>

    {#if c.problem}
      <p class="problem" role="alert">{c.problem}</p>
    {/if}
    {#if general}
      <p class="problem" role="alert">{general}</p>
    {/if}
    {#if canEdit}
      <div class="bar">
        <span class="quiet">{c.on ? "Captions are on now: a change applies at once." : "Operators turn captions on from the Switcher page."}</span>
        <div class="spacer"></div>
        <Button icon={RotateCcw} disabled={!draft || busy} onclick={revert}>Revert</Button>
        <Button variant="primary" disabled={!changed || busy} onclick={() => void save()} data-testid="captions-save">Save</Button>
      </div>
    {/if}
  {/if}
</div>

<style>
  .captions-setup {
    display: flex;
    flex-direction: column;
    gap: 14px;
    max-width: 1000px;
  }
  .readonly,
  .note {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 0;
    color: var(--text-meta);
    font-size: var(--fs-sm);
  }
  .card {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 14px 16px;
    border-radius: var(--r-card);
    background: var(--surface-panel);
    border: 1px solid var(--line);
  }
  .card.dim {
    opacity: 0.6;
  }
  .label {
    margin: 0;
    font-size: var(--fs-xs);
    font-weight: 800;
    letter-spacing: var(--label-tracking);
    text-transform: uppercase;
    color: var(--text-label);
  }
  .value {
    margin: 0;
    font-weight: 700;
  }
  .hint {
    margin: 0;
    font-size: var(--fs-sm);
    color: var(--text-meta);
    line-height: 1.45;
  }
  .sources {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(280px, 1fr));
    gap: 8px;
  }
  .source {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    padding: 10px 12px;
    border-radius: var(--r);
    border: 1px solid var(--line);
    background: var(--surface-sunk);
    cursor: pointer;
  }
  .source.on {
    border-color: var(--accent-ring);
    background: var(--accent-sel);
  }
  .source input {
    margin-top: 3px;
  }
  .txt {
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .nm {
    font-weight: 700;
  }
  .row {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(220px, 280px));
    gap: 16px;
  }
  .problem {
    margin: 0;
    padding: 10px 12px;
    border-radius: var(--r-card);
    background: var(--danger-bg);
    color: var(--danger-text);
    font-size: var(--fs-sm);
  }
  .bar {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .spacer {
    flex: 1;
  }
  .quiet {
    color: var(--text-meta);
    font-size: var(--fs-sm);
  }
</style>
