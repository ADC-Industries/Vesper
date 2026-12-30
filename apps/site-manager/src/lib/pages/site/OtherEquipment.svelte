<script lang="ts">
  // Add a device ▸ Other ways: equipment without a Vesper Launcher (an IDN machine) joins with a
  // site code or by asking: the code, how the site lets such machines in, and the setup window.
  import type { JoinMode } from "$protocol";
  import { Button } from "@vesper/ui";
  import { useSite } from "../../site/host";
  import SiteCode from "./SiteCode.svelte";
  import { JOIN_MODES } from "./logic";

  const { page: sitePage } = useSite();
  let status = $derived(sitePage.status);

  async function setMode(m: JoinMode, input: HTMLInputElement) {
    if (!status || status.joinMode === m) return;
    await sitePage.act("Changing how devices join", (s) => s.saveSettings({ joinMode: m }, status.revision), sitePage.loadStatus);
    // The radios show the site's mode, also when the change failed or the unlock was cancelled
    // (the browser keeps the clicked one, and the same mode back doesn't redraw them).
    const now = sitePage.status?.joinMode;
    for (const r of input.form?.elements ?? document.getElementsByName(input.name)) if (r instanceof HTMLInputElement && r.name === input.name) r.checked = r.value === now;
  }
  async function window_(open: boolean) {
    await sitePage.act(open ? "Opening the setup window" : "Closing the setup window", (s) => (open ? s.openWindow(600) : s.closeWindow()), sitePage.loadStatus);
  }
</script>

<section class="st-card" aria-labelledby="join-modes-h" data-testid="other-equipment">
  <h2 id="join-modes-h">Equipment without Vesper Launcher</h2>
  <span class="st-meta">For other IDN equipment on your network. It joins with a site code, or asks and waits for you here.</span>
  <div role="radiogroup" aria-labelledby="join-modes-h" class="modes">
    {#each JOIN_MODES as m (m.value)}
      <label class="mode">
        <input type="radio" name="join-mode" value={m.value} checked={status?.joinMode === m.value} onchange={(e) => setMode(m.value, e.currentTarget)} disabled={!status} />
        <span class="st-two"><span class="st-strong">{m.name}</span><span class="st-meta">{m.desc}</span></span>
      </label>
    {/each}
  </div>
  <SiteCode />
  <span class="st-meta">A site code works once, expires after 10 minutes, and stops working after 5 wrong tries.</span>
  <div class="st-row">
    {#if status?.pairingOpen}
      <span class="open">The setup window is open: devices without a code may ask now.</span>
      <Button size="sm" onclick={() => window_(false)}>Close the setup window</Button>
    {:else}
      <span class="st-meta">Approval needs the setup window open.</span>
      <Button size="sm" onclick={() => window_(true)}>Open a 10-minute setup window</Button>
    {/if}
  </div>
</section>

<style>
  .modes {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .mode {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    cursor: pointer;
  }
  .mode input {
    margin-top: 3px;
    accent-color: var(--accent);
  }
  .open {
    color: var(--ok-text);
  }
</style>
