<script lang="ts">
  // In a browser, before the app opens: connecting to the server the page came from; pairing when
  // this browser isn't the server machine (the server's code, or waiting for an admin's
  // approval under Devices); or why it can't be reached.
  import { untrack } from "svelte";
  import KeyRound from "lucide-svelte/icons/key-round";
  import Loader from "lucide-svelte/icons/loader-circle";
  import { APP_FULL_NAME } from "../lib/config";
  import Mark from "../lib/Mark.svelte";
  import { Button } from "@vesper/ui";
  import { COMPUTER_NAME_MAX } from "@vesper/client";
  import { spacedCode } from "../lib/pages/site/logic";
  import type { AppState } from "./app.svelte";

  let { app }: { app: AppState } = $props();
  let link = $derived(app.link);
  let code = $state("");
  let name = $state(untrack(() => app.link.computerName()));
  let waiting = $derived(!!link.pairing?.waiting);

  function pairWithCode(e: SubmitEvent) {
    e.preventDefault();
    link.setComputerName(name);
    void app.pair(code.replace(/\s+/g, ""));
  }
  function askApproval() {
    link.setComputerName(name);
    void app.pair(null);
  }
</script>

<main class="connect">
  <div class="card" data-testid="connect">
    <header>
      <Mark size={30} />
      <span class="st-two">
        <span class="title">{APP_FULL_NAME}</span>
        <span class="meta">{link.pairing?.server.name ?? app.server?.name ?? location.host}</span>
      </span>
    </header>

    {#if app.phase === "connecting"}
      <p class="row"><Loader size={16} class="spin" aria-hidden="true" /> Connecting to the server…</p>
    {:else if app.phase === "pair" && waiting}
      <div data-testid="waiting">
        <p class="row"><Loader size={16} class="spin" aria-hidden="true" /> Waiting for a site admin to approve <b>{name}</b>.</p>
        <p class="meta">An admin approves it in {APP_FULL_NAME}, under Devices. It is asked for 10 minutes.</p>
        {#if link.pairing?.codeWrong}<p class="warn">That code wasn't right here, so this browser waits for approval instead. You can type the code again.</p>{/if}
        <div class="actions">
          <Button onclick={() => link.retryCode()}>Type a code instead</Button>
        </div>
      </div>
    {:else if app.phase === "pair"}
      <form onsubmit={pairWithCode} data-testid="pair">
        <p>This browser isn't paired with the site yet. Type the pairing code the server shows (in its Vesper Launcher, or under Devices here on a computer that is already in), or ask a site admin to approve it.</p>
        <label>This computer's name<input type="text" maxlength={COMPUTER_NAME_MAX} bind:value={name} aria-label="This computer's name" /></label>
        <label>Pairing code<input type="text" inputmode="numeric" autocomplete="one-time-code" placeholder="000 000" bind:value={code} aria-label="Pairing code" /></label>
        {#if code.replace(/\s+/g, "").length === 6}<span class="meta">{spacedCode(code.replace(/\s+/g, ""))}</span>{/if}
        <div class="actions">
          <Button onclick={askApproval}>Ask an admin to approve</Button>
          <span class="grow"></span>
          <Button variant="primary" type="submit" icon={KeyRound} disabled={code.replace(/\s+/g, "").length < 6}>Pair</Button>
        </div>
      </form>
    {:else}
      <p class="warn" data-testid="unreachable">{link.connectError ?? "The server didn't answer."}</p>
      <div class="actions"><Button variant="primary" onclick={() => void app.boot(location.hash)}>Try again</Button></div>
    {/if}
    {#if link.connectError && app.phase === "pair"}<p class="warn" role="alert">{link.connectError}</p>{/if}
  </div>
</main>

<style>
  .connect {
    min-height: 100vh;
    display: grid;
    place-items: center;
    padding: 24px;
    background: var(--surface-app);
  }
  .card {
    width: min(520px, 100%);
    display: flex;
    flex-direction: column;
    gap: 14px;
    padding: 22px 24px;
    border-radius: var(--r-card);
    border: 1px solid var(--line);
    background: var(--surface-panel);
  }
  header {
    display: flex;
    align-items: center;
    gap: 12px;
  }
  .st-two {
    display: flex;
    flex-direction: column;
  }
  .title {
    font-size: 17px;
    font-weight: 700;
    color: var(--text-strong);
  }
  .meta {
    color: var(--text-meta);
    font-size: var(--fs-sm);
  }
  p {
    margin: 0;
    color: var(--text-2);
    line-height: 1.5;
  }
  form,
  [data-testid="waiting"] {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  label {
    display: grid;
    grid-template-columns: 150px 1fr;
    align-items: center;
    gap: 8px;
    color: var(--text-label);
  }
  .row {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .actions {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .grow {
    flex: 1;
  }
  .warn {
    color: var(--live);
  }
  :global(.spin) {
    animation: spin 1.2s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>
