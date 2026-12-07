<script lang="ts">
  // Settings ▸ Bible: this computer's Bible defaults (Oriel preferences, also in the preferences
  // backup): the default translation, verse numbers on generated slides and the slide split.
  // Online Bibles: YouVersion Platform's status on the server (which key, the key's Bibles, the
  // last error) and the church's own app key, write-only (sent to the server, never shown again).
  import { onMount } from "svelte";
  import { Button, Segmented, Select, Switch } from "@vesper/ui";
  import { bible } from "./bibleState.svelte";
  import { SPLITS, translationLabel, youVersionLine, type Split } from "./bible";

  let keyText = $state("");
  let yv = $derived(bible.youversion);

  onMount(() => {
    if (!bible.ready) void bible.load();
    void bible.loadYouVersion();
  });

  async function saveKey() {
    if (await bible.saveYouVersionKey(keyText)) keyText = "";
  }
  function when(at: string | undefined): string {
    if (!at) return "";
    const d = new Date(at);
    return Number.isNaN(d.getTime()) ? at : d.toLocaleString();
  }
</script>

<section class="card" data-testid="bible-settings">
  <h2>Generated slides</h2>
  <label class="row">
    <span>Default translation</span>
    <Select
      options={bible.translations.length ? bible.translations.map((t) => ({ value: t.id, label: translationLabel(t) })) : [{ value: "", label: "No translations" }]}
      value={bible.translation}
      onchange={(v) => bible.setDefaultTranslation(v)}
      disabled={!bible.translations.length}
    />
  </label>
  <div class="row"><span>Verse numbers</span><Switch label="Verse numbers" checked={bible.verseNumbers} onchange={(c) => bible.setVerseNumbers(c)} /></div>
  <div class="row"><span>Verses per slide</span><Segmented label="Verses per slide" size="sm" options={SPLITS} value={bible.split} onchange={(v: Split) => bible.setSplit(v)} /></div>
  <span class="meta">Auto fits as many verses as the theme’s text box holds (a number is the most per slide); a verse too long for one slide continues on the next.</span>
</section>
<section class="card">
  <h2>Translations on this server</h2>
  {#if !bible.translations.length}
    <span class="meta">{bible.problem ?? "None installed."}</span>
  {:else}
    <dl>
      {#each bible.translations as t (t.id)}
        <dt>{t.abbreviation}</dt>
        <dd>{t.name} <span class="meta">· {t.license}{t.origin === "local" ? " · from the data folder" : ""}</span></dd>
      {/each}
    </dl>
  {/if}
</section>
<section class="card" data-testid="bible-youversion">
  <h2>Online Bibles · YouVersion</h2>
  <p class="status" data-testid="youversion-status">{youVersionLine(yv)}</p>
  {#if yv?.lastError}
    <p class="err" role="alert">{yv.lastError}{yv.lastErrorAt ? ` (${when(yv.lastErrorAt)})` : ""}</p>
  {/if}
  {#if bible.youversionProblem}<p class="err" role="alert">{bible.youversionProblem}</p>{/if}
  {#if yv?.bibles.length}
    <ul class="bibles">
      {#each yv.bibles as b (b.id)}
        <li>{b.abbreviation} <span class="meta">— {b.name} · {b.language}</span></li>
      {/each}
    </ul>
  {/if}
  <div class="row">
    <label class="lbl" for="yv-key">Use our own key</label>
    <input
      id="yv-key"
      type="password"
      autocomplete="off"
      spellcheck="false"
      placeholder={yv?.key === "church" ? "Key saved (type to replace)" : "Paste the church's YouVersion app key"}
      bind:value={keyText}
      data-testid="youversion-key"
    />
    <Button size="sm" variant="primary" disabled={!keyText.trim() || bible.youversionBusy} onclick={saveKey}>Save</Button>
    {#if yv?.key === "church"}
      <Button size="sm" disabled={bible.youversionBusy} onclick={() => void bible.saveYouVersionKey(null)}>Clear</Button>
    {/if}
    <Button size="sm" variant="ghost" disabled={bible.youversionBusy} onclick={() => void bible.loadYouVersion(true)}>Check again</Button>
  </div>
  <span class="meta">
    {yv?.builtIn ? "This build has Vesper's own key; a church key replaces it on this server." : "Get a key at platform.youversion.com."}
    The key is kept on the server and never shown again (admins only). Passages are fetched when used and kept in memory while
    the server runs{yv?.persistentCache ? " and on disk" : ", not on disk"}; the Bible's copyright line goes on the last slide. Without
    internet, the built-in translations keep working.
  </span>
</section>

<style>
  .card {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 12px 14px;
    border-radius: var(--r-card);
    background: var(--surface-panel);
    border: 1px solid var(--line);
  }
  h2 {
    margin: 0;
    font-size: var(--fs);
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 12px;
  }
  .row > span:first-child {
    min-width: 140px;
    color: var(--text-label);
  }
  .meta {
    color: var(--text-meta);
  }
  .status,
  .err {
    margin: 0;
  }
  .err {
    color: var(--danger-text);
  }
  .lbl {
    min-width: 140px;
    color: var(--text-label);
  }
  input[type="password"] {
    flex: 1 1 220px;
    max-width: 360px;
  }
  .bibles {
    margin: 0;
    padding-left: 18px;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  dl {
    display: grid;
    grid-template-columns: 80px 1fr;
    gap: 6px 16px;
    margin: 0;
  }
  dt {
    color: var(--text-label);
  }
  dd {
    margin: 0;
  }
</style>
