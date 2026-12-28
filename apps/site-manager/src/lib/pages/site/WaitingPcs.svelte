<script lang="ts">
  // PCs waiting for a site admin's approval (an app paired without a code, a relayed pairing, a
  // Vesper Launcher): who asked, where, the check code to compare, and the role the PC gets
  // (asked before Approve). Reusable: it gets the list and says what was answered.
  import type { PairingRequest, PcRole } from "$protocol";
  import { Button } from "@vesper/ui";
  import { PC_ROLE_NAME } from "./access";
  import { ago, spacedCode } from "./logic";

  let {
    pairings,
    defaultRole,
    onapprove,
    ondeny,
  }: {
    pairings: PairingRequest[];
    /** The role offered first (Admin while the site isn't set up, else Operator). */
    defaultRole: PcRole;
    onapprove: (p: PairingRequest, role: PcRole) => void;
    ondeny: (p: PairingRequest, reason: string) => void;
  } = $props();

  let roles = $state<Record<string, PcRole>>({});
  let denying = $state<string | null>(null);
  let reason = $state("");
  function deny(p: PairingRequest) {
    const r = reason.trim();
    denying = null;
    reason = "";
    ondeny(p, r);
  }
  function what(p: PairingRequest): string {
    if (p.askingToJoin) return "Asking to join from off site";
    if (!p.launcher) return "A Vesper app";
    return p.appKeys ? "Vesper Launcher, with this PC's app keys (Oriel, Site Manager, Transept, Cantor | Live)" : "Vesper Launcher (a display PC: no apps)";
  }
</script>

{#each pairings as p (p.id)}
  <div class="request" data-testid="pairing-request">
    <div class="who st-two">
      <span class="st-strong">{p.client}</span>
      <span class="st-meta">{what(p)} · asked at {p.via}{p.relayed ? " (relayed)" : ""}{p.address && !p.offSiteJoin ? ` · ${p.address}` : ""} · {ago(p.askedAt)}</span>
      {#if p.askingToJoin}
        <span class="st-meta offsite" data-testid="pairing-offsite">With off-site join token “{p.offSiteJoin}”. It is not on the site at all until you approve it; a PC with Vesper Launcher is then paired with the role below. Approve only if you expect this machine.</span>
      {:else if p.offSiteJoin}
        <span class="st-meta offsite" data-testid="pairing-offsite">Joined off site with token “{p.offSiteJoin}”: it is on the site's link only. Approve only if you expect this PC.</span>
      {/if}
      {#if p.replacesPc}
        <span class="st-meta offsite" data-testid="pairing-replaces">Gives the machine ID of PC “{p.replacesPc}”. Approving it replaces that PC: its keys stop working. Approve only if this is that PC pairing again.</span>
      {/if}
    </div>
    {#if p.checkCode}
      <div class="code">
        <span class="lbl">CHECK CODE</span>
        <span class="digits" aria-label={`Check code ${p.checkCode.split("").join(" ")}`}>{spacedCode(p.checkCode)}</span>
        <span class="st-meta">Approve only if that PC shows the same code</span>
      </div>
    {/if}
    {#if denying === p.id}
      <label class="field">Reason<input type="text" bind:value={reason} placeholder={p.askingToJoin ? "For the audit (the machine is only told no)" : "Told to that PC (optional)"} onkeydown={(e) => e.key === "Enter" && deny(p)} /></label>
      <Button size="sm" onclick={() => (denying = null)}>Cancel</Button>
      <Button size="sm" variant="danger" onclick={() => deny(p)}>Deny</Button>
    {:else}
      <label class="field"
        >Role
        <select aria-label={`Role for ${p.client}`} value={roles[p.id] ?? defaultRole} onchange={(e) => (roles = { ...roles, [p.id]: e.currentTarget.value as PcRole })}>
          <option value="operator">{PC_ROLE_NAME.operator}</option>
          <option value="admin">{PC_ROLE_NAME.admin}</option>
        </select>
      </label>
      <Button size="sm" onclick={() => ((denying = p.id), (reason = ""))}>Deny…</Button>
      <Button size="sm" variant="primary" onclick={() => onapprove(p, roles[p.id] ?? defaultRole)}>Approve</Button>
    {/if}
  </div>
{:else}
  <p class="st-empty">No PCs are waiting for approval.</p>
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
  .offsite {
    color: var(--warn);
  }
  .code {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 2px;
    padding: 6px 14px;
    border-radius: var(--r-card);
    background: var(--surface-app);
    border: 1px solid var(--line);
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
  .field {
    display: flex;
    align-items: center;
    gap: 6px;
    color: var(--text-label);
    font-size: var(--fs-sm);
  }
  .field input {
    width: 200px;
  }
</style>
