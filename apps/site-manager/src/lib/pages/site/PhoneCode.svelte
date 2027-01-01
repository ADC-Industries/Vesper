<script lang="ts">
  // A phone's or browser's pairing code, shown once where it was made (Add a device, its
  // Details ▸ New code): the QR code to scan and the code to type, until it has paired.
  import type { PhonePairing } from "$protocol";
  import { Button, StatusDot } from "@vesper/ui";
  import { useSite } from "../../site/host";
  import { pageOf, pairedNow } from "./phones";

  let {
    pairing,
    onclose,
  }: {
    pairing: PhonePairing;
    /** Done with it (the code can't be shown again). */
    onclose: () => void;
  } = $props();
  const { page: site } = useSite();
  let browser = $derived(pairing.phone.kind === "browser");
  let until = $derived(new Date(pairing.expiresMs).toLocaleString([], { dateStyle: "medium", timeStyle: "short" }));
  let paired = $derived(pairedNow(site.phones, pairing.phone.id));
</script>

<div class="box" data-testid="phone-code">
  {#if paired}
    <StatusDot status="ok" label={`${paired.name} is paired.`} />
    <span class="st-meta">{browser ? "The in-ear packs it may set" : "Its in-ear mixes"} are given in Cantor | Live ▸ Phones.</span>
  {:else}
    <!-- (Drawn by the server: an SVG of squares.) -->
    <div class="qr" role="img" aria-label="Pairing QR code">{@html pairing.qrSvg}</div>
    <div class="words">
      <span class="st-strong">Code for {pairing.phone.name}</span>
      <span class="code" aria-label={`Pairing code ${pairing.code.split("").join(" ")}`}>{pairing.code}</span>
      {#if browser}
        <span class="st-meta">Scan the picture with the tablet's camera, or open <span class="at">{pageOf(pairing.link)}</span> in its browser and type the code.</span>
      {:else}
        <span class="st-meta">On the phone, scan the picture in the Vesper app or type the code.</span>
      {/if}
      <span class="st-meta">It works once, until {until}, and is shown only now.</span>
    </div>
  {/if}
  <span class="st-grow"></span>
  <Button size="sm" onclick={onclose}>Done</Button>
</div>

<style>
  .box {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 16px;
    padding: 12px;
    border-radius: var(--r-card);
    border: 1px solid var(--accent);
    background: var(--surface-app);
  }
  .qr {
    flex: none;
    width: 168px;
    height: 168px;
    border-radius: 6px;
    overflow: hidden;
  }
  .qr :global(svg) {
    display: block;
    width: 100%;
    height: 100%;
  }
  .words {
    flex: 1 1 260px;
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
  }
  .at {
    font-family: var(--mono);
    color: var(--text);
    user-select: all;
  }
  .code {
    font-family: var(--mono);
    font-size: 28px;
    font-weight: 700;
    line-height: 1.1;
    letter-spacing: 0.08em;
  }
</style>
