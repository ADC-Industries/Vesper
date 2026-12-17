<script lang="ts">
  // Site ▸ Pairing codes: the server's rolling code (live) and one-time codes made with a role.
  import { useSite } from "../../site/host";
  import PairingCodes from "./PairingCodes.svelte";
  import OffSiteJoins from "./OffSiteJoins.svelte";

  const { page: sitePage } = useSite();

  let canAdmin = $derived(sitePage.status?.you.role === "admin");
  let problem = $derived(
    sitePage.problems.codes ? (canAdmin ? sitePage.problems.codes : "Only a site admin sees the pairing codes. Unlock admin or sign in as an admin in Security.") : null,
  );
</script>

<div class="st-head"><h1>Pairing codes</h1><span class="sub">A new PC pairs with a code, or waits for an admin's approval on the PCs tab.</span></div>
<PairingCodes
  code={sitePage.pairingCode}
  minted={sitePage.mintedCodes}
  readAt={sitePage.codesAt}
  newCodeId={sitePage.newCodeId}
  {problem}
  {canAdmin}
  onmint={(role) => void sitePage.mintCode(role)}
  oncancel={(c) => void sitePage.cancelCode(c)}
  onexpired={() => void sitePage.loadPairingCodes()}
/>
{#if canAdmin}<OffSiteJoins />{/if}
