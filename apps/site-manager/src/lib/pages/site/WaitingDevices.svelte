<script lang="ts">
  // Devices, on top while there are any: who is waiting to be let in, computers with the role to
  // give (`WaitingPcs`) and equipment asking by itself (`JoinRequests`).
  import type { PairingRequest, PcRole } from "$protocol";
  import { useSite } from "../../site/host";
  import { defaultApproveRole } from "./access";
  import JoinRequests from "./JoinRequests.svelte";
  import WaitingPcs from "./WaitingPcs.svelte";

  const { page: site } = useSite();
  const approve = (p: PairingRequest, role: PcRole) => site.approvePairing(p, role);
  const deny = (p: PairingRequest, reason: string) =>
    site.act(`Refusing ${p.client}`, (s) => s.denyPairing(p.id, reason ? { reason } : {}), () => Promise.all([site.loadJoin(), site.loadEvents()]));
</script>

{#if site.problems.pairings}<p class="st-problem">Couldn't read who is waiting: {site.problems.pairings}</p>{/if}
{#if site.problems.joinRequests}<p class="st-problem">Couldn't read who is waiting: {site.problems.joinRequests}</p>{/if}
{#if site.pairings.length || site.joinRequests.length}
  <section aria-labelledby="waiting-h" data-testid="devices-waiting">
    <h2 class="st-section" id="waiting-h">Waiting to be let in</h2>
    {#if site.pairings.length}<WaitingPcs pairings={site.pairings} defaultRole={defaultApproveRole(site.status?.setup)} onapprove={approve} ondeny={deny} />{/if}
    <JoinRequests />
  </section>
{/if}

<style>
  section {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
</style>
