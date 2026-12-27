<script lang="ts">
  // PCs: the PCs waiting for approval (with the role to give), and the site's PCs, one
  // row each with its apps' keys, role, name and last seen (Remove revokes every key of it).
  import type { PairingRequest, PcRole, SitePc } from "$protocol";
  import { onDestroy } from "svelte";
  import { useSite } from "../../site/host";
  import { PC_ROLE_NAME, defaultApproveRole, removePcText } from "./access";
  import PcList from "./PcList.svelte";
  import WaitingPcs from "./WaitingPcs.svelte";

  const { page: sitePage } = useSite();

  let you = $derived(sitePage.status?.you);
  let canAdmin = $derived(you?.role === "admin");
  let now = $state(Date.now());
  const tick = setInterval(() => (now = Date.now()), 30_000);
  onDestroy(() => clearInterval(tick));

  async function remove(pc: SitePc) {
    const mine = pc.id === you?.pc?.id;
    if (!(await sitePage.confirm("Remove this PC?", removePcText(pc, mine), "Remove"))) return;
    await sitePage.removePc(pc);
  }
  const rename = (pc: SitePc, name: string) => sitePage.putPc(pc, { name }, `Renaming ${pc.name}`);
  const setRole = (pc: SitePc, role: PcRole) => sitePage.putPc(pc, { role }, `Making ${pc.name} an ${PC_ROLE_NAME[role]} PC`);
  const approve = (p: PairingRequest, role: PcRole) => sitePage.approvePairing(p, role);
  const deny = (p: PairingRequest, reason: string) =>
    sitePage.act(`Refusing ${p.client}`, (s) => s.denyPairing(p.id, reason ? { reason } : {}), () => Promise.all([sitePage.loadJoin(), sitePage.loadEvents()]));
</script>

<div class="st-head"><h1>PCs</h1><span class="sub">Every PC in the site, with the keys its apps hold and its role.</span></div>

{#if sitePage.pairings.length || sitePage.problems.pairings}
  <h2 class="st-section">Waiting for approval</h2>
  {#if sitePage.problems.pairings}<p class="st-problem">Couldn't read them: {sitePage.problems.pairings}</p>{/if}
  <WaitingPcs pairings={sitePage.pairings} defaultRole={defaultApproveRole(sitePage.status?.setup)} onapprove={approve} ondeny={deny} />
{/if}

<h2 class="st-section">In the site</h2>
{#if sitePage.problems.pcs}<p class="st-problem">{sitePage.problems.pcs}</p>{/if}
<PcList pcs={sitePage.pcs} thisPc={you?.pc?.id ?? null} {canAdmin} {now} onrename={rename} onrole={setRole} onremove={remove} />
<p class="st-note">
  An Operator PC runs the show; an Admin PC may also do the site's admin actions (how much that means depends on the access setup, in Security). A PC whose Vesper Launcher paired
  holds its app keys there (Oriel's, Site Manager's, Transept's, Cantor | Live's) until each app is installed.
</p>
