<script lang="ts">
  // Add a device ▸ Other ways ▸ Off-site join (admins): an IDN join token (`IDNJ1-…`) with which a
  // machine outside the site's network asks to join, over the site's link: it joins only once
  // someone approves it on this page. It needs remote access (a public address): without one the
  // card says so. A new token is shown once (copy, QR code, its end; one machine may ask with
  // it); the list never shows a token, only its state; an unused one can be taken back, and
  // taking back one a machine asks with refuses that machine.
  import { onDestroy } from "svelte";
  import { Button, Select, StatusDot } from "@vesper/ui";
  import { useSite } from "../../site/host";
  import { formatWhen } from "./logic";
  import { OFFSITE_HOURS, offSiteBlocked, offSiteLine } from "./offSite";

  const { page: sitePage } = useSite();

  let name = $state("");
  let hours = $state("24");
  let making = $state(false);
  let copied = $state(false);
  let blocked = $derived(offSiteBlocked(sitePage.remoteAccess));
  let made = $derived(sitePage.madeOffSite);
  let list = $derived(sitePage.offSiteJoins);
  // A new token is shown only while this card is: gone with it.
  onDestroy(() => (sitePage.madeOffSite = null));

  async function make() {
    making = true;
    copied = false;
    try {
      await sitePage.makeOffSiteJoin(name, Number(hours));
      name = "";
    } finally {
      making = false;
    }
  }
  async function copy() {
    if (!made) return;
    try {
      await navigator.clipboard.writeText(made.token);
      copied = true;
    } catch {
      copied = false;
    }
  }
</script>

<section class="st-card" aria-labelledby="offsite-h" data-testid="offsite-join">
  <h2 id="offsite-h">Off-site join</h2>
  <span class="st-meta">For a machine that can't come to the site's network first (another campus, a home office): with this token it asks to join over the internet and shows up under Waiting to be let in. It is not on the site at all until someone approves it; a PC with Vesper Launcher is then paired with the role chosen. One machine may ask with a token, until it ends.</span>
  {#if blocked}
    <p class="st-note" data-testid="offsite-blocked">{blocked}</p>
  {:else}
    <div class="make">
      <label for="offsite-name">Machine's name</label>
      <input id="offsite-name" type="text" maxlength="64" placeholder="Empty: its own" bind:value={name} />
      <Select label="Lasts" options={OFFSITE_HOURS} value={hours} onchange={(v) => (hours = v)} />
      <Button size="sm" variant="primary" onclick={make} disabled={making}>{making ? "Making…" : "Make off-site join token"}</Button>
    </div>
  {/if}

  {#if made}
    <div class="made" role="status" data-testid="offsite-made">
      <div class="qr" aria-label="The token as a QR code">{@html made.qrSvg}</div>
      <div class="st-two grow">
        <span class="st-strong">Shown only now: copy it or scan it before you close this.</span>
        <code class="token" data-testid="offsite-token">{made.token}</code>
        <span class="st-meta">One machine may ask with it{made.join.name ? `, as “${made.join.name}”` : ""}; ends {formatWhen(made.join.expiresAt)}. On the machine: Vesper Launcher's join step, or <span class="st-mono">idn-node join --token …</span> on an IDN machine; then approve it on this page. Anyone with the token can ask in one machine's name: send it privately.</span>
        <span class="st-row">
          <Button size="sm" onclick={copy}>{copied ? "Copied" : "Copy"}</Button>
          <Button size="sm" onclick={() => (sitePage.madeOffSite = null)}>Done</Button>
        </span>
      </div>
    </div>
  {/if}

  {#if sitePage.problems.offSiteJoins && !blocked}
    <p class="st-problem">{sitePage.problems.offSiteJoins}</p>
  {/if}
  {#if list.length}
    <ul class="list" data-testid="offsite-list">
      {#each list as j (j.id)}
        {@const l = offSiteLine(j)}
        <li>
          <StatusDot status={l.status} label={l.text} />
          {#if j.state === "waiting"}<Button size="sm" variant="ghost" onclick={() => sitePage.revokeOffSiteJoin(j)}>Take back</Button>{/if}
          {#if j.state === "asking"}<Button size="sm" variant="ghost" onclick={() => sitePage.revokeOffSiteJoin(j)}>Take back and refuse</Button>{/if}
        </li>
      {/each}
    </ul>
  {/if}
</section>

<style>
  .make {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }
  .make label {
    color: var(--text-label);
    font-size: var(--fs-sm);
  }
  .made {
    display: flex;
    gap: 16px;
    align-items: flex-start;
    padding: 12px;
    border: 1px solid var(--line-strong);
    border-radius: var(--r-card);
    background: var(--surface-raised);
  }
  .qr {
    flex: none;
    width: 168px;
    height: 168px;
  }
  .qr :global(svg) {
    width: 100%;
    height: 100%;
  }
  .grow {
    flex: 1;
    min-width: 0;
  }
  .token {
    font-family: var(--mono);
    font-size: var(--fs-sm);
    word-break: break-all;
    user-select: all;
    padding: 6px 8px;
    border-radius: var(--r-card);
    background: var(--surface-sunk);
    color: var(--text-strong);
  }
  .list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .list li {
    display: flex;
    align-items: center;
    gap: 12px;
  }
</style>
