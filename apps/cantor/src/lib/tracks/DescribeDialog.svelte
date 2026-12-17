<script lang="ts">
  // Describing a track (the track store's `editing`): its name, tempo and time signature (for
  // bars, the count-in and jumps at the bar line), whose count-in plays (the track's own, or the
  // desk's click), what each WAV stem is (its role: where it plays, set on the Tracks page) and
  // its sections (a name and where it starts: in seconds, or from a bar number at the tempo).
  // Written as the track's `track.json` on the server.
  import Plus from "lucide-svelte/icons/plus";
  import Trash from "lucide-svelte/icons/trash-2";
  import Button from "@vesper/ui/Button.svelte";
  import Dialog from "@vesper/ui/Dialog.svelte";
  import { trackStore } from "./trackStore.svelte";
  import { ROLES, barToSeconds, isEarRole } from "./tracks";

  // The store's description, edited in place (a copy: Cancel leaves the track as it was).
  const start = trackStore.editing!;
  let d = $state(structuredClone($state.snapshot(start.description)));
  let tempoText = $state(d.tempoBpm ? String(d.tempoBpm) : "");
  let barText = $state<string[]>(d.sections.map(() => ""));

  let problem = $derived.by(() => {
    if (!d.name.trim()) return "The track needs a name.";
    if (tempoText.trim() && !(Number(tempoText) >= 20 && Number(tempoText) <= 400)) return "The tempo is 20 to 400 bpm.";
    if (!d.stems.some((s) => s.role.trim())) return "Say what at least one stem is.";
    const names = d.sections.map((s) => s.name.trim().toLowerCase());
    if (names.some((n) => !n)) return "Each section needs a name.";
    if (new Set(names).size !== names.length) return "Two sections have the same name.";
    return null;
  });

  function addSection() {
    const last = d.sections.at(-1)?.at ?? -8;
    d.sections.push({ name: `Section ${d.sections.length + 1}`, at: Math.round((last + 8) * 1000) / 1000 });
    barText.push("");
  }

  function fromBar(i: number) {
    const bar = Number(barText[i]);
    const tempo = Number(tempoText);
    const s = d.sections[i];
    if (s && bar >= 1 && tempo > 0) s.at = barToSeconds(bar, tempo, d.timeSignature);
  }

  async function save() {
    const t = tempoText.trim() ? Number(tempoText) : undefined;
    trackStore.editing = {
      ...start,
      description: {
        ...d,
        name: d.name.trim(),
        ...(t !== undefined ? { tempoBpm: t } : { tempoBpm: undefined }),
        stems: d.stems.filter((s) => s.role.trim()).map((s) => ({ ...s, role: s.role.trim().toLowerCase() })),
        sections: [...d.sections].map((s) => ({ ...s, name: s.name.trim() })).sort((a, b) => a.at - b.at),
      },
    };
    await trackStore.save();
  }
</script>

<Dialog title={start.isNew ? `Describe “${start.folder}”` : `“${d.name || start.folder}”`} onclose={() => (trackStore.editing = null)} width={640}>
  <div class="form" data-testid="describe-track">
    <div class="grid">
      <label>Name <input bind:value={d.name} maxlength="100" /></label>
      <label>Tempo (bpm) <input bind:value={tempoText} inputmode="decimal" placeholder="none" /></label>
      <label
        >Time signature
        <span class="ts">
          <select bind:value={d.timeSignature[0]} aria-label="Beats a bar">{#each Array.from({ length: 16 }, (_, i) => i + 1) as b (b)}<option value={b}>{b}</option>{/each}</select>
          /
          <select bind:value={d.timeSignature[1]} aria-label="The beat's note">{#each [1, 2, 4, 8, 16] as n (n)}<option value={n}>{n}</option>{/each}</select>
        </span>
      </label>
      <label
        >Count-in
        <select bind:value={d.countIn}>
          <option value="desk">The desk's click counts in</option>
          <option value="own">The track has its own count-in</option>
        </select>
      </label>
    </div>

    <h4>Stems</h4>
    <table>
      <thead><tr><th>File</th><th>What it is</th><th>Name</th></tr></thead>
      <tbody>
        {#each d.stems as s, i (s.file || i)}
          <tr>
            <td class="file">{s.file}</td>
            <td>
              <input list="track-roles" bind:value={s.role} placeholder="leave out" aria-label={`What ${s.file} is`} />
              {#if isEarRole(s.role)}<span class="ear" title="Plays on a channel for the ears only">in-ears</span>{/if}
            </td>
            <td><input bind:value={s.name} aria-label={`${s.file}'s name`} /></td>
          </tr>
        {/each}
      </tbody>
    </table>
    <datalist id="track-roles">{#each ROLES as r (r)}<option value={r}></option>{/each}</datalist>
    <p class="meta">A stem left empty isn't played. Stems with the same role play together on that role's channel.</p>

    <h4>Sections</h4>
    {#if d.sections.length === 0}
      <p class="meta">No sections: the player plays the track through, with no jumps or vamps.</p>
    {:else}
      <table>
        <thead><tr><th>Name</th><th>Starts (s)</th><th>or at bar</th><th></th></tr></thead>
        <tbody>
          {#each d.sections as s, i (i)}
            <tr>
              <td><input bind:value={s.name} maxlength="60" aria-label="Section name" /></td>
              <td><input type="number" min="0" step="0.001" bind:value={s.at} aria-label={`Where ${s.name} starts`} /></td>
              <td><input class="bar" inputmode="numeric" bind:value={barText[i]} onchange={() => fromBar(i)} disabled={!Number(tempoText)} placeholder="bar" aria-label={`The bar ${s.name} starts at`} /></td>
              <td><Button size="sm" variant="ghost" icon={Trash} iconOnly aria-label="Remove section" onclick={() => { d.sections.splice(i, 1); barText.splice(i, 1); }} /></td>
            </tr>
          {/each}
        </tbody>
      </table>
    {/if}
    <Button size="sm" icon={Plus} disabled={d.sections.length >= 64} onclick={addSection}>Add a section</Button>
    {#if problem}<p class="problem">{problem}</p>{/if}
  </div>
  {#snippet footer()}
    <Button onclick={() => (trackStore.editing = null)}>{start.isNew ? "Later" : "Cancel"}</Button>
    <Button variant="primary" disabled={!!problem || trackStore.busy} onclick={save}>Save</Button>
  {/snippet}
</Dialog>

<style>
  .form {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .grid {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 8px 12px;
  }
  label {
    display: flex;
    flex-direction: column;
    gap: 3px;
    font-size: var(--fs-sm);
    color: var(--text-label);
  }
  .ts {
    display: flex;
    align-items: center;
    gap: 4px;
  }
  h4 {
    margin: 8px 0 0;
    font-size: 12px;
    color: var(--text-label);
    text-transform: uppercase;
    letter-spacing: 0.04em;
  }
  table {
    width: 100%;
    border-collapse: collapse;
  }
  th {
    text-align: left;
    font-weight: 500;
    font-size: var(--fs-sm);
    color: var(--text-label);
    padding: 2px 4px;
  }
  td {
    padding: 2px 4px;
  }
  td input {
    width: 100%;
  }
  td .bar {
    width: 70px;
  }
  .file {
    font-family: var(--mono);
    font-size: var(--fs-sm);
    max-width: 200px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .ear {
    font-size: 11px;
    color: var(--accent-link);
  }
  .meta {
    margin: 0;
    color: var(--text-meta);
    font-size: var(--fs-sm);
  }
  .problem {
    margin: 0;
    color: var(--danger-text);
    font-size: var(--fs-sm);
  }
</style>
