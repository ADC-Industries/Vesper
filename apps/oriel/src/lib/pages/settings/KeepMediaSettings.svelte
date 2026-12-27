<script lang="ts">
  // Settings ▸ Media: which playlists' media this server keeps on its disk (`PUT /codex/keep`,
  // admins), on a server that shows another server's library. The server with the library has
  // every file: only a line about its other servers there.
  import type { CodexKeep } from "$protocol";
  import { Select } from "@vesper/ui";
  import { CodexClient } from "../../server/codex";
  import { bytesText } from "../../server/packages";
  import { session } from "../../state/session.svelte";
  import { sitePage, siteState } from "../../state/site.svelte";

  let codex = $derived(siteState.codex);
  let keep = $derived<"all" | "upcoming">(codex?.keep === "upcoming" ? "upcoming" : "all");
  let media = $derived(codex?.sync?.media);
  let busy = $state(false);

  async function set(v: CodexKeep) {
    const conn = session.conn;
    if (!conn || busy) return;
    busy = true;
    try {
      const st = await sitePage.admin("Changing what is kept on this server", () => new CodexClient(conn.rest).setKeep(v));
      if (st) siteState.codex = st;
    } finally {
      busy = false;
    }
  }
</script>

{#if codex && codex.role !== "host"}
  <section class="card" data-testid="keep-media">
    <h2>Media on this server</h2>
    <p class="meta">This server copies the media it shows from {codex.sync?.name ?? "the server with the library"} to its own disk.</p>
    <div class="grid">
      <span class="lab">Keep</span>
      <!-- (Drawn again after a change that wasn't saved, so it shows what is set.) -->
      {#key `${keep}${busy}`}
        <Select
          label="Media kept on this server"
          value={keep}
          disabled={busy}
          options={[
            { value: "all", label: "All playlists and bins" },
            { value: "upcoming", label: "Only marked, upcoming and recently used playlists, and bins" },
          ]}
          onchange={(v) => void set(v)}
        />
      {/key}
    </div>
    {#if keep === "upcoming"}
      <p class="meta">For a small disk. Upcoming: dated from yesterday to 14 days ahead, by this server's clock. Recently used: shown live from this server, or open on the Show page for a minute, in the last 14 days. Everything else is copied when it is used, so its first showing can be late. Copies no longer needed go when the space runs out.</p>
    {/if}
    {#if media}<span class="meta">{media.cached} files here, {bytesText(media.bytes)} of at most {bytesText(media.capBytes)}{media.copying ? `, ${media.copying} still to copy` : ""}</span>{/if}
  </section>
{:else if codex?.boxes?.length}
  <section class="card"><span class="meta">This server holds the library, so all its media are here. To choose what another server keeps, connect Oriel to that server.</span></section>
{/if}

<style>
  .card {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 12px 14px;
    border-radius: var(--r-card);
    background: var(--surface-panel);
    border: 1px solid var(--line);
  }
  h2 {
    margin: 0;
    font-size: var(--fs);
  }
  .grid {
    display: grid;
    grid-template-columns: 140px minmax(0, 460px);
    gap: 8px 14px;
    align-items: center;
  }
  .lab {
    color: var(--text-label);
  }
  .meta {
    color: var(--text-meta);
  }
  p.meta {
    margin: 0;
    line-height: 1.45;
  }
</style>
