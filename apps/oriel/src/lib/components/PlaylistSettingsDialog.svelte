<script lang="ts">
  // A playlist's "Date and Downloads…" (its menu on the Show page and in the Audio tab): the day
  // it is used (an optional time), and the servers that keep its media on their disk. Its date
  // and mark decide what a server copies first (crates/vesper-codex/src/keep.rs).
  import { onMount } from "svelte";
  import type { SiteCodexes } from "$protocol";
  import { Button, Dialog, Field, Select } from "@vesper/ui";
  import { keepOf, serverRows } from "../playlistDates";
  import { CodexClient } from "../server/codex";
  import { session } from "../state/session.svelte";
  import { shell } from "../state/shell.svelte";

  const node = shell.playlistSettings!;
  const chosen = node.keep?.on === "servers" ? node.keep.servers : [];

  let date = $state(node.serviceDate?.date ?? "");
  let time = $state(node.serviceDate?.time ?? "");
  let on = $state<"off" | "everywhere" | "servers">(node.keep?.on === "everywhere" || node.keep?.on === "servers" ? node.keep.on : "off");
  let ids = $state.raw<ReadonlySet<string>>(new Set(chosen.map((s) => s.id)));
  let site = $state.raw<SiteCodexes | null>(null);
  let problem = $state<string | null>(null);
  let busy = $state(false);
  let dateInput = $state<HTMLInputElement | null>(null);

  let rows = $derived(serverRows(site?.servers ?? [], chosen, site?.shown ?? null, !!site && !site.problem));
  let dateBad = $state(false);

  onMount(() => {
    const conn = session.conn;
    if (!conn) return;
    void new CodexClient(conn.rest)
      .siteCodexes()
      .then((s) => {
        site = s;
        problem = s.problem ?? null;
      })
      .catch((e) => (problem = e instanceof Error ? e.message : String(e)));
  });

  function close() {
    shell.playlistSettings = null;
  }

  function choose(id: string, yes: boolean) {
    const next = new Set(ids);
    if (yes) next.add(id);
    else next.delete(id);
    ids = next;
  }

  function clearDate() {
    // (A half-typed date isn't in `date`.)
    if (dateInput) dateInput.value = "";
    date = time = "";
    dateBad = false;
  }

  async function save() {
    dateBad = !!dateInput?.validity.badInput || (!date && !!time);
    if (dateBad || busy) return;
    busy = true;
    const serviceDate = date ? { date, ...(time ? { time: time.slice(0, 5) } : {}) } : null;
    const ok = await session.setPlaylistSettings(node, { serviceDate, keep: keepOf(on, ids, rows) });
    busy = false;
    if (ok) close();
  }

  function onKey(e: KeyboardEvent) {
    if (e.key === "Enter" && !(e.target instanceof HTMLButtonElement)) {
      e.preventDefault();
      void save();
    }
  }
</script>

<Dialog title={`“${node.name}”: date and downloads`} onclose={close} width={480}>
  <div class="col" role="presentation" onkeydown={onKey} data-testid="playlist-settings">
    <div class="when">
      <Field label="Date" for="playlist-date">
        <input id="playlist-date" type="date" bind:value={date} bind:this={dateInput} oninput={() => (dateBad = false)} />
      </Field>
      <Field label="Time (optional)" for="playlist-time">
        <input id="playlist-time" type="time" bind:value={time} oninput={() => (dateBad = false)} />
      </Field>
      <Button onclick={clearDate} disabled={!date && !time && !dateBad}>Clear</Button>
    </div>
    {#if dateBad}<p class="err" role="alert">Enter a whole date, or press Clear.</p>{/if}
    <p class="note">Media of playlists dated from today to 14 days ahead are copied to the servers first, the soonest first. Each server goes by its own clock.</p>

    <Field label="Keep downloaded" for="playlist-keep">
      <Select
        id="playlist-keep"
        bind:value={on}
        options={[
          { value: "off", label: "Off" },
          { value: "everywhere", label: "On every server" },
          { value: "servers", label: "On chosen servers" },
        ]}
      />
    </Field>
    {#if on === "servers"}
      <ul class="servers" aria-label="Servers that keep it" data-testid="keep-servers">
        {#each rows as r (r.id)}
          <li class:gone={r.gone}>
            <label>
              <input type="checkbox" checked={r.holds || ids.has(r.id)} disabled={r.holds} onchange={(e) => choose(r.id, e.currentTarget.checked)} />
              <span class="name">{r.name}</span>
              {#if r.note}<span class="meta">{r.note}</span>{/if}
            </label>
          </li>
        {:else}
          <li class="meta">{problem ? "The site's servers can't be listed now" : "Looking for the site's servers…"}</li>
        {/each}
      </ul>
      {#if problem && rows.length}<p class="note">Some servers may be missing from this list: {problem}</p>{/if}
    {/if}
    <p class="note">The chosen servers copy its media and keep them on their disk.</p>
  </div>
  {#snippet footer()}
    <Button onclick={close}>Cancel</Button>
    <Button variant="primary" onclick={() => void save()} disabled={busy}>Save</Button>
  {/snippet}
</Dialog>

<style>
  .col {
    display: flex;
    flex-direction: column;
    gap: var(--sp-6);
  }
  .when {
    display: grid;
    grid-template-columns: 1fr 1fr auto;
    gap: var(--sp-4);
    align-items: end;
  }
  .when input {
    width: 100%;
    height: var(--control-h);
    padding: 5px 8px;
    background: var(--surface-raised);
    border: 1px solid var(--line);
    border-radius: var(--r);
    color-scheme: dark;
  }
  .note,
  .err {
    margin: 0;
    font-size: var(--fs-sm);
    line-height: 1.45;
    color: var(--text-meta);
  }
  .err {
    color: var(--danger-text);
  }
  .servers {
    list-style: none;
    margin: 0;
    padding: 4px;
    max-height: 220px;
    overflow-y: auto;
    border: 1px solid var(--line);
    border-radius: var(--r);
  }
  .servers li {
    padding: 5px 8px;
  }
  .servers label {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text);
  }
  .meta {
    color: var(--text-meta);
    font-size: var(--fs-sm);
  }
  .gone .meta {
    color: var(--warn);
  }
</style>
