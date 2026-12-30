<script lang="ts">
  // Machines asking to join by themselves (their IDN Node, without a Vesper Launcher's pairing):
  // the code both screens show, a name, Approve / Deny.
  import type { JoinRequestInfo } from "$protocol";
  import { Button } from "@vesper/ui";
  import { useSite } from "../../site/host";
  import { ago, spacedCode } from "./logic";

  const { page: sitePage } = useSite();
  let names = $state<Record<number, string>>({});
  const refresh = () => Promise.all([sitePage.loadJoin(), sitePage.loadDevices(), sitePage.loadEvents(), sitePage.loadSecurity()]);
  async function approve(r: JoinRequestInfo) {
    const name = (names[r.id] ?? r.name).trim();
    await sitePage.act(`Approving ${r.name}`, (s) => s.approveJoin(r.id, name ? { name } : {}), refresh);
  }
  async function deny(r: JoinRequestInfo) {
    await sitePage.act(`Refusing ${r.name}`, (s) => s.denyJoin(r.id), refresh);
  }
</script>

{#each sitePage.joinRequests as r (r.id)}
  <div class="request" data-testid="join-request">
    <div class="who st-two">
      <span class="st-strong">{r.name}</span>
      <span class="st-meta">{r.kind === "output" ? "Output machine" : r.kind === "input" ? "Input machine" : "App"}{r.address ? ` · ${r.address}` : ""} · asked {ago(r.askedAt)}{r.byCode ? " · typed the site code" : ""}</span>
    </div>
    {#if r.code}
      <div class="code">
        <span class="lbl">JOIN CODE</span>
        <span class="digits" aria-label={`Join code ${r.code.split("").join(" ")}`}>{spacedCode(r.code)}</span>
        <span class="st-meta">Approve only if that device shows the same code</span>
      </div>
    {/if}
    <label class="name">Name<input type="text" value={names[r.id] ?? r.name} oninput={(e) => (names = { ...names, [r.id]: e.currentTarget.value })} /></label>
    <Button size="sm" onclick={() => deny(r)}>Deny</Button>
    <Button size="sm" variant="primary" onclick={() => approve(r)}>Approve</Button>
  </div>
{/each}

<style>
  .request {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 12px;
    padding: 12px;
    border-radius: var(--r-card);
    background: var(--surface-panel);
    border: 1px solid var(--line);
  }
  .who {
    flex: 1 1 240px;
  }
  .code {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 2px;
    padding: 6px 14px;
    border-radius: var(--r-card);
    background: var(--surface-app);
    border: 1px solid #3d3a66;
  }
  .lbl {
    font-size: 9.5px;
    font-weight: 700;
    letter-spacing: 0.1em;
    color: var(--text-label);
  }
  .digits {
    font-family: var(--mono);
    font-size: 22px;
    font-weight: 700;
    letter-spacing: 0.12em;
    line-height: 1.1;
    font-variant-numeric: tabular-nums;
  }
  .name {
    display: flex;
    align-items: center;
    gap: 6px;
    color: var(--text-label);
    font-size: var(--fs-sm);
  }
  .name input {
    width: 200px;
  }
</style>
