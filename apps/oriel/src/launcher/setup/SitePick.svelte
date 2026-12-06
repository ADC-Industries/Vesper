<script lang="ts">
  // The sites found on the network to pick from (`list`), and "My site isn't listed" with the
  // field for a server's name or address (`toggle`).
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
      >Server's name or address<input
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
      /><span class="hint">Whoever set up the server can find this in its Launcher under This PC.</span></label
    >
  {/if}
{/if}
