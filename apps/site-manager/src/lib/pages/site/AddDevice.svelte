<script lang="ts">
  // Devices ▸ Add a device (opened by its button): the code for the next computer or display box,
  // a one-time code with a role, a phone or a tablet's browser (`AddPhone`), and, closed until
  // asked for, the other ways (off site, equipment without a Vesper Launcher).
  import { useSite } from "../../site/host";
  import AddPhone from "./AddPhone.svelte";
  import OffSiteJoins from "./OffSiteJoins.svelte";
  import OtherEquipment from "./OtherEquipment.svelte";
  import PairingCodes from "./PairingCodes.svelte";

  const { page: site } = useSite();

  let canAdmin = $derived(site.status?.you.role === "admin");
  let problem = $derived(
    site.problems.codes ? (canAdmin ? site.problems.codes : "Only a site admin sees the code. Unlock admin or sign in as an admin in Security.") : null,
  );
</script>

<div data-testid="add-device">
  <PairingCodes
    code={site.pairingCode}
    minted={site.mintedCodes}
    readAt={site.codesAt}
    newCodeId={site.newCodeId}
    {problem}
    {canAdmin}
    onmint={(role) => void site.mintCode(role)}
    oncancel={(c) => void site.cancelCode(c)}
    onexpired={() => void site.loadPairingCodes()}
  />
  {#if site.status && site.status.you.role !== "viewer"}<AddPhone kind="phone" /><AddPhone kind="browser" />{/if}
  <details data-testid="add-other">
    <summary>Other ways to add a device</summary>
    {#if canAdmin}<OffSiteJoins />{/if}
    <OtherEquipment />
  </details>
</div>

<style>
  [data-testid="add-device"] {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  summary {
    margin-top: 6px;
    cursor: pointer;
    font-weight: 700;
    color: var(--text-strong);
  }
  details > :global(section) {
    margin-top: 14px;
  }
</style>
