<script lang="ts">
  // Site ▸ Codex, on the site's server: whose media library the site offers over its link
  // ("The site's media library is on"), for machines that reach the site by the link alone.
  // Admin only (the server checks); a show box answers `409`: nothing shown.
  import { onMount } from "svelte";
  import { Select } from "@vesper/ui";
  import type { LinkLibrary } from "$protocol";
  import { useSite } from "../../site/host";
  import { CodexClient } from "../../server/codex";
  import { DEFAULT_CHOICE, linkLibraryOptions, linkLibraryText } from "../../site/linkLibrary";

  const { page: sitePage } = useSite();
  let l = $state.raw<LinkLibrary | null>(null);
  let busy = $state(false);

  onMount(() => {
    const rest = sitePage.host.rest();
    if (!rest) return;
    new CodexClient(rest)
      .linkLibrary()
      .then((r) => (l = r))
      .catch(() => (l = null));
  });

  async function set(v: string) {
    const rest = sitePage.host.rest();
    if (!rest || busy) return;
    busy = true;
    try {
      const r = await sitePage.admin("Changing the site's media library over the link", () =>
        new CodexClient(rest).setLinkLibrary(v === DEFAULT_CHOICE ? null : v),
      );
      if (r) l = r;
    } finally {
      busy = false;
    }
  }
</script>

{#if l}
  <h2 class="st-section">Media off site</h2>
  <div class="st-card" data-testid="link-library">
    <span class="row">
      <span class="lbl">The site's media library is on</span>
      <Select label="The site's media library is on" options={linkLibraryOptions(l)} value={l.serverId ?? DEFAULT_CHOICE} disabled={busy} onchange={(v) => void set(v)} />
    </span>
    <span class={l.problem ? "st-problem" : "st-meta"}>{linkLibraryText(l)}</span>
  </div>
{/if}

<style>
  .row {
    display: inline-flex;
    gap: 8px;
    align-items: center;
  }
  .lbl {
    font-size: 13px;
  }
  .row :global(.ui-select) {
    min-width: 200px;
  }
</style>
