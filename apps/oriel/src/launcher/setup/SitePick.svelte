<script lang="ts">
  // The sites found on the network to pick from (`list`), and "My site isn't listed" with the
  // field for a server's name or address (`toggle`).
  import * as L from "../logic";
  import type { LauncherState } from "../state.svelte";

  let { st, list = true, toggle = true }: { st: LauncherState; list?: boolean; toggle?: boolean } = $props();
  let wz = $derived(st.wz!);
  let found = $derived(st.foundSites);
  let open = $derived(wz.typeOpen || !found.length);
</script>

{#if list}
  <div role="radiogroup" aria-label="Sites found" class="col">
    {#each found as s, i (s.url + i)}
      <button type="button" role="radio" class="choice site-btn" aria-checked={!wz.typeOpen && wz.pick === i} data-act="pick-site" data-i={i} onclick={() => st.pickSite(i)}
        ><span class="dot ok" aria-hidden="true"></span>
        <span class="col grow" style="gap:2px"
          ><span class="n">{s.name}</span><span class="d">Found on this network · {s.host}{s.version ? " · Vesper " + s.version : ""}</span></span
        ></button
      >
    {/each}
  </div>
{/if}
{#if toggle}
  {#if found.length}
    <button type="button" class="link" data-act="type" aria-expanded={wz.typeOpen} onclick={() => (wz.typeOpen = !wz.typeOpen)}
      >{wz.typeOpen ? "Choose a site found on this network" : "My site isn't listed. Type its name or address"}</button
    >
  {/if}
  {#if open}
    <label class="lab"
      >Server's name or address, or an off-site join token{#if L.isJoinToken(wz.typed)}<span class="offsite-tag" data-testid="offsite-pill">Off-site join</span>{/if}<input
        class="field"
        id="typed"
        type="text"
        value={wz.typed}
        placeholder="for example booth-server or 192.168.1.20"
        autocomplete="off"
        spellcheck="false"
        oninput={(e) => {
          wz.typed = e.currentTarget.value;
          wz.error = "";
        }}
      /><span class="hint"
        >{L.isJoinToken(wz.typed)
          ? "This PC joins the site's link over the internet with this token, then asks to join: it is not on the site until someone there approves it in Vesper Site Manager. The token works once."
          : "Whoever set up the server can find this in its Launcher under This PC. Away from the site's network? Paste the off-site join token an admin made in Vesper Site Manager."}</span
      ></label
    >
  {/if}
{/if}

<style>
  .offsite-tag {
    align-self: flex-start;
    margin: 2px 0;
    padding: 1px 8px;
    border-radius: 10px;
    background: var(--info-bg);
    border: 1px solid var(--info-line);
    color: var(--text);
    font-size: 11px;
    font-weight: 700;
  }
</style>
