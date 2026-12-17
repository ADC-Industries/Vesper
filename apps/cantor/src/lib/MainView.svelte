<script lang="ts">
  // The main view once connected: the header over the page, or over what stands in its way
  // (Cantor off on this server, a role that can't mix, a server without it), with a banner while
  // the connection is being made again, and the status line at the bottom.
  import Power from "lucide-svelte/icons/power";
  import ShieldX from "lucide-svelte/icons/shield-x";
  import Loader from "lucide-svelte/icons/loader-circle";
  import WifiOff from "lucide-svelte/icons/wifi-off";
  import Button from "@vesper/ui/Button.svelte";
  import { session } from "./session.svelte";
  import { adminPage, mainState } from "./logic";
  import { ADMIN_APP } from "./config";
  import TopBar from "./TopBar.svelte";
  import ConsolePage from "./console/ConsolePage.svelte";
  import RoutingPage from "./routing/RoutingPage.svelte";
  import ConfigPage from "./config/ConfigPage.svelte";
  import DevicesPage from "./devices/DevicesPage.svelte";
  import RecordingsPage from "./recordings/RecordingsPage.svelte";
  import TracksPage from "./tracks/TracksPage.svelte";
  import SoundcheckBanner from "./recordings/SoundcheckBanner.svelte";
  import StatusLine from "./StatusLine.svelte";
  import Toasts from "./Toasts.svelte";

  let view = $derived(
    mainState({
      capabilities: session.server?.capabilities ?? [],
      status: session.cantor,
      role: session.role,
      access: session.you?.access ?? null,
    }),
  );
  // Through the Launcher's link while it is down: the app says it waits for that connection.
  let linkDown = $derived(session.link.linkDown);
  let reconnecting = $derived(session.phase === "reconnecting" || !!linkDown);
  let readOnly = $derived(session.role !== "admin" && adminPage(session.page));

  let user = $state("");
  let password = $state("");
  function submitSignIn(e: SubmitEvent) {
    e.preventDefault();
    void session.signIn({ user, password }).then(() => (password = ""));
  }
</script>

<div class="main">
  <TopBar showPages={view.kind === "on"} />
  {#if reconnecting}
    <div class="banner" role="status" data-testid="reconnecting">
      <WifiOff size={16} aria-hidden="true" />
      <span>{linkDown ?? `The connection to ${session.server?.name ?? "the server"} was lost. Reconnecting…`}</span>
      <span class="hint">The desk keeps mixing on the server; nothing here changes it until the connection is back.</span>
    </div>
  {/if}
  {#if view.kind === "on"}
    <SoundcheckBanner />
  {/if}
  <div class="body">
    {#if view.kind === "on"}
      {#if view.problem}
        <div class="problem" role="alert" data-testid="desk-problem">{view.problem}</div>
      {/if}
      {#if session.page === "console"}
        <ConsolePage />
      {:else if session.page === "routing"}
        <RoutingPage {readOnly} />
      {:else if session.page === "phones"}
        <DevicesPage />
      {:else if session.page === "recordings"}
        <RecordingsPage />
      {:else if session.page === "tracks"}
        <TracksPage />
      {:else}
        <ConfigPage {readOnly} />
      {/if}
    {:else}
      <div class="center">
        <div class="card" data-testid={`state-${view.kind}`}>
          {#if view.kind === "loading"}
            <p class="status"><Loader size={16} class="spin" /> Reading the desk…</p>
          {:else if view.kind === "unsupported"}
            <h1>This server has no sound desk</h1>
            <p>{session.server?.name} runs Vesper {session.server?.version}, which has no Cantor. Update the server, or connect to another one.</p>
            <div class="row"><Button onclick={() => session.disconnect()}>Choose another server</Button></div>
          {:else if view.kind === "off"}
            <h1><Power size={20} aria-hidden="true" /> Cantor is off on this server</h1>
            {#if view.canTurnOn}
              <p>Turning it on starts the sound desk in {session.server?.name}. The mix runs there, whichever computer controls it.</p>
              {#if session.actionError}<p class="error" role="alert">{session.actionError}</p>{/if}
              <div class="row">
                <Button onclick={() => session.disconnect()}>Choose another server</Button>
                <Button variant="primary" disabled={session.busy} onclick={() => void session.turnOn()}>
                  {#if session.busy}<Loader size={14} class="spin" />{/if} Turn on
                </Button>
              </div>
            {:else}
              <p>A site admin turns Cantor on for {session.server?.name}, here or in {ADMIN_APP}. This page goes on by itself once they do.</p>
              <div class="row"><Button onclick={() => session.disconnect()}>Choose another server</Button></div>
            {/if}
          {:else if view.kind === "notAllowed"}
            <h1><ShieldX size={20} aria-hidden="true" /> Cantor is for operators and admins</h1>
            {#if view.signIn}
              <p>
                {session.you?.signedIn ? `${session.you.user ?? "This user"} can only view.` : "Nobody is signed in on this window."} Sign in
                as a site user who is an operator or an admin.
              </p>
              <form onsubmit={submitSignIn}>
                <label><span>User name</span><input type="text" autocomplete="username" bind:value={user} disabled={session.busy} /></label>
                <label><span>Password</span><input type="password" autocomplete="current-password" bind:value={password} disabled={session.busy} /></label>
                {#if session.actionError}<p class="error" role="alert">{session.actionError}</p>{/if}
                <div class="row">
                  <Button onclick={() => session.disconnect()}>Choose another server</Button>
                  <Button type="submit" variant="primary" disabled={session.busy || !user || !password}>
                    {#if session.busy}<Loader size={14} class="spin" />{/if} Sign in
                  </Button>
                </div>
              </form>
            {:else}
              <p>This computer can only view the site. A site admin gives it the Operator or Admin role in {ADMIN_APP} (Site ▸ Pairings).</p>
              <div class="row"><Button onclick={() => session.disconnect()}>Choose another server</Button></div>
            {/if}
          {/if}
        </div>
      </div>
    {/if}
  </div>
  <StatusLine {view} />
  <Toasts />
</div>

<style>
  .main {
    height: 100%;
    display: flex;
    flex-direction: column;
    background: var(--surface-app);
  }
  .body {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
  .banner {
    flex: none;
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
    padding: 8px 12px;
    background: var(--live-soft);
    border-bottom: 1px solid var(--live);
    color: var(--text);
  }
  .problem {
    flex: none;
    padding: 8px 12px;
    background: rgba(229, 72, 77, 0.12);
    border-bottom: 1px solid rgba(229, 72, 77, 0.4);
    color: var(--danger-text);
  }
  .banner .hint {
    color: var(--text-2);
    font-size: var(--fs-sm);
  }
  .center {
    flex: 1;
    display: grid;
    place-items: center;
    padding: 16px;
    background: radial-gradient(1200px 600px at 50% -10%, var(--surface-panel) 0%, var(--bg-0) 60%);
  }
  .card {
    width: min(520px, calc(100vw - 32px));
    background: var(--bg-1);
    border: 1px solid var(--line);
    border-radius: 12px;
    padding: 28px;
    box-shadow: var(--shadow-dialog);
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  h1 {
    margin: 0;
    font-size: 18px;
    display: flex;
    align-items: center;
    gap: 10px;
  }
  p {
    margin: 0;
    color: var(--text-2);
  }
  .row {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
  form {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  label {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 12px;
    color: var(--text-dim);
  }
  input {
    min-height: 36px !important;
    font-size: 14px;
  }
  .status {
    display: flex;
    align-items: center;
    gap: 8px;
    color: var(--text-dim);
  }
  .error {
    color: var(--danger-text);
    background: rgba(229, 72, 77, 0.12);
    border: 1px solid rgba(229, 72, 77, 0.4);
    padding: 8px 10px;
    border-radius: var(--radius);
  }
</style>
