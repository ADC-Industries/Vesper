<script lang="ts">
  // The Channels tab of the Screens page (Vesper Mosaic): the site's named feeds the display
  // boxes' screens and the video walls follow. Create one, rename it, give it another source
  // (every screen on it changes at once), delete it while nothing follows it. Nothing here waits
  // for Apply. A problem of this server's IDN Node (the channels' routers are on it) shows here.
  import { Button, Select } from "@vesper/ui";
  import { mosaicPage } from "../../state/mosaic.svelte";
  import { sitePage } from "../../state/site.svelte";
  import { displaySources, idnNodeProblem } from "./mosaic";

  let st = $derived(mosaicPage.state);
  let channels = $derived(st?.channels ?? []);
  let sources = $derived(displaySources(mosaicPage.sources));
  let nodeProblem = $derived(idnNodeProblem(sitePage.status?.idnNode));

  let newName = $state("");
  let newSource = $state("");
  let renaming = $state<string | null>(null);
  let renameTo = $state("");

  async function create() {
    if (!newName.trim()) return;
    const c = await mosaicPage.createChannel(newName.trim(), newSource);
    if (c) {
      newName = "";
      newSource = "";
    }
  }
  function rename(id: string) {
    void mosaicPage.renameChannel(id, renameTo);
    renaming = null;
  }
  const sourceChoices = $derived([{ value: "", label: "No source" }, ...sources.map((s) => ({ value: s, label: s }))]);
  function sourceChoicesFor(current: string) {
    return current && !sources.includes(current) ? [...sourceChoices, { value: current, label: current }] : sourceChoices;
  }
</script>

<div class="channels st-page">
  <div class="st-head">
    <h1>Channels</h1>
    <span class="sub">{channels.length} channel{channels.length === 1 ? "" : "s"}</span>
  </div>
  {#if mosaicPage.problem}<p class="st-problem">Couldn't read the channels: {mosaicPage.problem}</p>{/if}
  {#if st && !st.managed}
    <p class="st-note" data-testid="channels-elsewhere">The site's channels are run by the site's server. Connect Oriel to that server to change them.</p>
  {:else if st}
    <p class="st-note">A channel is a named feed for the whole site ("Main", "Lobby"). Displays and video walls follow it: give it another source and every one of them changes at once.</p>
    {#if nodeProblem}<p class="st-problem" data-testid="mosaic-idn-node">{nodeProblem}</p>{/if}
    {#if st.routingProblem}<p class="st-problem" data-testid="mosaic-routing-problem">{st.routingProblem}</p>{/if}
    <div class="st-table-wrap">
      <table class="st" data-testid="mosaic-channels">
        <thead><tr><th>Channel</th><th>Source</th><th>Screens</th><th aria-label="Actions"></th></tr></thead>
        <tbody>
          {#each channels as c (c.id)}
            <tr>
              <td>
                {#if renaming === c.id}
                  <input type="text" bind:value={renameTo} aria-label="New name" onkeydown={(e) => e.key === "Enter" && rename(c.id)} />
                {:else}
                  <span class="st-strong">{c.name}</span>
                {/if}
              </td>
              <td>
                <span class="st-two">
                  <Select label={`${c.name}'s source`} options={sourceChoicesFor(c.source)} value={c.source} onchange={(v) => mosaicPage.setChannelSource(c.id, v)} />
                  <span class="st-meta" data-testid="mosaic-channel-router">{c.router ? `Router ${c.router}` : "Set on each screen"}</span>
                </span>
              </td>
              <td class="num">{c.screens}</td>
              <td class="actions">
                {#if renaming === c.id}
                  <Button size="sm" variant="primary" onclick={() => rename(c.id)}>Save</Button>
                  <Button size="sm" onclick={() => (renaming = null)}>Cancel</Button>
                {:else}
                  <Button size="sm" onclick={() => ((renaming = c.id), (renameTo = c.name))}>Rename</Button>
                  <span title={c.screens ? "Screens follow it: give them another feed first" : undefined}>
                    <Button size="sm" onclick={() => mosaicPage.deleteChannel(c.id)} disabled={c.screens > 0}>Delete</Button>
                  </span>
                {/if}
              </td>
            </tr>
          {/each}
          <tr class="new">
            <td><input type="text" placeholder="New channel name" bind:value={newName} aria-label="New channel name" onkeydown={(e) => e.key === "Enter" && create()} /></td>
            <td><Select label="New channel's source" options={sourceChoices} bind:value={newSource} /></td>
            <td></td>
            <td class="actions"><Button size="sm" variant="primary" onclick={create} disabled={!newName.trim()}>Create channel</Button></td>
          </tr>
        </tbody>
      </table>
    </div>
  {/if}
</div>

<style>
  .channels {
    flex: 1;
    min-width: 0;
    overflow-y: auto;
    padding: 16px 20px 28px;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .channels > :global(*) {
    flex-shrink: 0;
    max-width: 1100px;
  }
  td.num {
    font-variant-numeric: tabular-nums;
  }
</style>
