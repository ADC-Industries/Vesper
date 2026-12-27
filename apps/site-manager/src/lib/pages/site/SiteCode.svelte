<script lang="ts">
  // The site code new devices type (single use, 10 minutes) with its countdown, and New code.
  // Off while the site takes devices by approval only.
  import { Button } from "@vesper/ui";
  import { useSite } from "../../site/host";
  import { mmss, spacedCode } from "./logic";

  const { page: site } = useSite();

  let now = $state(Date.now());
  $effect(() => {
    const t = setInterval(() => (now = Date.now()), 1000);
    return () => clearInterval(t);
  });
  let code = $derived(site.joinCode);
  let left = $derived(code ? Math.max(0, code.expiresInSeconds - Math.floor((now - site.joinCodeAt) / 1000)) : 0);
  let off = $derived(site.status?.joinMode === "approval");
</script>

<div class="st-row" data-testid="site-code">
  {#if off}
    <span class="st-meta">Site codes are off: devices ask to join.</span>
  {:else}
    <span class="st-strong">Site code</span>
    {#if code?.code && left > 0}
      <span class="code" aria-label={`Site code ${code.code.split("").join(" ")}`}>{spacedCode(code.code)}</span>
      <span class="st-meta tab-nums">single use · expires in {mmss(left)}</span>
    {:else}
      <span class="st-meta">None now</span>
    {/if}
    <Button size="sm" onclick={() => site.newCode()}>New code</Button>
  {/if}
</div>

<style>
  .tab-nums,
  .code {
    font-variant-numeric: tabular-nums;
  }
  .code {
    font-size: 18px;
    font-weight: 800;
    letter-spacing: 0.12em;
    color: var(--text-strong);
  }
</style>
