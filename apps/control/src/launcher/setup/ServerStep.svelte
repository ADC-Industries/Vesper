<script lang="ts">
  // A server's site (start a new one, with its name, or join one found or typed, with an
  // optional pairing code) and its library.
  import type { LauncherState } from "../state.svelte";
  import PcNameField from "./PcNameField.svelte";
  import SitePick from "./SitePick.svelte";

  let { st }: { st: LauncherState } = $props();
  let wz = $derived(st.wz!);
  let mode = $derived(st.siteMode());
  let found = $derived(st.foundSites);
  let modes = $derived<[string, string, string, boolean][]>([
    ["new", "Start a new site", found.length ? "For a separate site. Most churches only need one." : "This is the first Vesper PC here, so it starts the site. Others join it later.", !found.length],
    [
      "join",
      found.length === 1 ? "Join " + found[0]!.name : "Join an existing site",
      found.length ? "We found it on this network. This PC becomes another server in it." : "None found on this network yet. You can type its server's name.",
      found.length > 0,
    ],
  ]);
</script>

<div class="col" style="gap:3px">
  <h1 class="h">Set up the site and its library</h1>
  <p class="p">This PC will run the server, so two more questions.</p>
</div>
<span class="cap" id="site-l">The site</span>
<div role="radiogroup" aria-labelledby="site-l" class="grid2">
  {#each modes as [id, n, d, rec] (id)}
    <button type="button" role="radio" class="choice" aria-checked={mode === id} data-act="sitemode" data-v={id} onclick={() => st.pickSiteMode(id)}
      ><span class="n">{n}{#if rec}<span class="tag rec">Recommended</span>{/if}</span><span class="d">{d}</span></button
    >
  {/each}
</div>
{#if mode === "new"}
  <div class="grid2" style="align-items:start">
    <label class="lab"
      >Site name<input
        class="field"
        id="siteName"
        type="text"
        value={wz.siteName}
        placeholder="Your church's name"
        autocomplete="off"
        oninput={(e) => (wz.siteName = e.currentTarget.value)}
      /></label
    >
    <PcNameField {st} placeholder="Booth Server" />
  </div>
{:else}
  <SitePick {st} list={found.length > 1 && !wz.typeOpen} />
  <PcNameField {st} placeholder="Booth Server" />
  <label class="lab"
    >Pairing code from Oriel › Site <span class="hint">Optional. Without one, someone approves this server in Oriel.</span><input
      class="field code"
      id="siteCode"
      type="text"
      inputmode="numeric"
      value={wz.siteCode}
      placeholder="000 000"
      autocomplete="off"
      oninput={(e) => (wz.siteCode = e.currentTarget.value)}
    /></label
  >
{/if}
<span class="cap" style="margin-top:4px">The library (Codex)</span>
<div class="card col" style="padding:10px 12px;gap:3px">
  <span style="font-weight:700">{mode === "new" ? "Kept on this PC" : "Uses the site's library"}</span>
  <span class="hint" style="line-height:1.45"
    >{mode === "new"
      ? "The library holds your songs, media, themes and settings. A new site keeps it on its first server: this one."
      : "The library holds your songs, media, themes and settings. Nothing is stored on this PC: it reads the library from the server that already has it."}</span
  >
</div>
