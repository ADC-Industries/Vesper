<script lang="ts">
  // The connect screen every Vesper desktop app starts on: this PC's server, the servers linked
  // with this computer and the ones on the network, an address to type, and pairing (a code, or
  // a site admin's approval). The app hands over its link (`ServerLink`, `@vesper/client`), its
  // store of remembered servers and keys, its name and its mark.
  import Button from "./Button.svelte";
  import Segmented from "./Segmented.svelte";
  import { onMount, tick, untrack, type Snippet } from "svelte";
  import Server from "lucide-svelte/icons/server";
  import Monitor from "lucide-svelte/icons/monitor";
  import RefreshCw from "lucide-svelte/icons/refresh-cw";
  import KeyRound from "lucide-svelte/icons/key-round";
  import Loader from "lucide-svelte/icons/loader-circle";
  import {
    COMPUTER_NAME_MAX,
    DEFAULT_PORT,
    LOCAL_ADDRESS,
    REVOKED_TEXT,
    RestClient,
    SERVER_NAME,
    discoverServers,
    groupServers,
    isTauri,
    normaliseBaseUrl,
    type Credentials,
    type ListedServer,
    type ServerGroups,
    type ServerLink,
  } from "@vesper/client";

  let {
    booted,
    link,
    creds,
    appName,
    adminApp = appName,
    logo,
  }: {
    /** False while the app is still looking for its server at start. */
    booted: boolean;
    link: ServerLink;
    creds: Credentials;
    /** The app's full name (the heading), e.g. "Vesper Oriel". */
    appName: string;
    /** The app where an admin approves computers and the server machine shows its code. */
    adminApp?: string;
    /** The app's mark (40 px). */
    logo: Snippet;
  } = $props();

  // (The link is the app's one for its lifetime: read once.)
  let address = $state(untrack(() => link.defaultAddress()));
  let code = $state("");
  let password = $state("");
  let passwordField = $state<HTMLInputElement>();
  /** How to connect to a server this computer isn't paired with (where the app offers both). */
  let way = $state<"password" | "pair">("password");
  let byPassword = $derived(link.canSignIn && !link.revoked && way === "password");
  let computer = $state(untrack(() => link.computerName()));
  let groups = $state.raw<ServerGroups>({ local: null, linked: [], unlinked: [] });
  let scanning = $state(false);
  const canDiscover = isTauri();

  /** The server at `address` (`GET /server`, no key), or null when nothing answers. */
  async function probe(address: string): Promise<ListedServer | null> {
    try {
      const baseUrl = normaliseBaseUrl(address, DEFAULT_PORT);
      const info = await new RestClient({ baseUrl, token: () => null, timeoutMs: 1500 }).serverInfo();
      return { id: info.id, name: info.name, baseUrl, version: info.version, siteId: info.siteId ?? null };
    } catch {
      return null;
    }
  }

  /** This PC's server, the servers on the network (with their site, to know the linked ones by
   *  a site key) and the last server used, grouped (`connectList`). */
  async function scan() {
    if (!canDiscover) return;
    scanning = true;
    try {
      const [local, found] = await Promise.all([probe(LOCAL_ADDRESS), discoverServers().catch(() => [])]);
      const listed = await Promise.all(
        found.map(async (s): Promise<ListedServer> => {
          const siteId = s.baseUrl && !creds.token(s.id) ? ((await probe(s.baseUrl))?.siteId ?? null) : null;
          return { id: s.id, name: s.name, baseUrl: s.baseUrl, version: s.version, site: s.site ?? null, siteId };
        }),
      );
      groups = groupServers(local, listed, creds.lastServer(), creds, link.launcherSite);
    } finally {
      scanning = false;
    }
  }

  /** The line under a server's name. */
  function meta(s: ListedServer): string {
    const parts = [s.baseUrl?.replace(/^https?:\/\//, "") ?? "no address"];
    if (s.site) parts.push(s.site);
    if (s.version) parts.push(`v${s.version}`);
    if (s.remembered) parts.push("last used");
    if (s.fromLauncher) parts.push("linked by this PC's Launcher");
    return parts.join(" · ");
  }

  onMount(() => void scan());
  // The PC's Launcher handed Oriel the key for its site (at start): list that site as Linked.
  let launcherSite = $derived(link.launcherSite);
  let listedLauncher: unknown = null;
  $effect(() => {
    if (launcherSite && launcherSite !== listedLauncher) {
      listedLauncher = launcherSite;
      void scan();
    }
  });

  function submitAddress(e: SubmitEvent) {
    e.preventDefault();
    void link.connect(address);
  }

  function submitCode(e: SubmitEvent) {
    e.preventDefault();
    if (code.replace(/\D/g, "").length === 6) void link.pair(code.replace(/\D/g, ""));
  }

  async function submitPassword(e: SubmitEvent) {
    e.preventDefault();
    const typed = password;
    password = "";
    await link.signIn(typed);
    // (Wrong: typed again at once.)
    await tick();
    passwordField?.focus();
  }

  function onCodeInput(e: Event) {
    const v = (e.currentTarget as HTMLInputElement).value.replace(/\D/g, "").slice(0, 6);
    code = v;
    if (v.length === 6) void link.pair(v);
  }
</script>

{#snippet row(s: ListedServer, local = false)}
  <button class="server" disabled={!s.baseUrl || link.connecting} onclick={() => s.baseUrl && link.connect(s.baseUrl)}>
    {#if local}<Monitor size={18} />{:else}<Server size={18} />{/if}
    <span class="name">{s.name}</span>
    <span class="meta">{local ? `On this PC · v${s.version}` : meta(s)}</span>
  </button>
{/snippet}

{#snippet ways()}
  <Segmented
    label="How to connect"
    options={[
      { value: "password", label: "Admin password" },
      { value: "pair", label: "Pairing code" },
    ]}
    value={way}
    onchange={(v) => {
      way = v;
      link.connectError = null;
    }}
  />
{/snippet}

<main class="connect">
  <div class="card" aria-busy={link.connecting || !booted}>
    <header>
      {@render logo()}
      <div>
        <h1>{appName}</h1>
        <p class="sub">Connect to a {SERVER_NAME} server</p>
      </div>
    </header>

    {#if !booted}
      <p class="status"><Loader size={16} class="spin" /> Looking for the server…</p>
    {:else if link.linkWait}
      <div class="waiting" role="status" data-testid="link-wait">
        <h2><Server size={18} /> {link.linkWait.site}</h2>
        {#if link.linkWait.pairAgain}
          <p class="removed" role="alert">{link.linkWait.text}</p>
        {:else}
          <p class="status"><Loader size={16} class="spin" /> {link.linkWait.text}</p>
          <p class="hint">
            {appName} reaches the site's server through this PC's Vesper Launcher. It connects by itself as soon as the
            Launcher's connection is up.{link.linkWait.error ? ` (${link.linkWait.error})` : ""}
          </p>
        {/if}
        <div class="row">
          <Button type="button" onclick={() => link.cancelLinkWait()}>Back</Button>
        </div>
      </div>
    {:else if link.pairing?.waiting}
      <div class="waiting" role="status">
        <h2><KeyRound size={18} /> Pair with “{link.pairing.server.name}”</h2>
        {#if link.pairing.codeWrong}
          <p class="error" role="alert">
            That code is not right, or it has expired. Check the code shown on the server and enter it again.
          </p>
        {/if}
        <p class="status"><Loader size={16} class="spin" /> Waiting for approval…</p>
        <p class="hint">
          A site administrator approves this computer in {adminApp}, under Devices. This page goes on by itself
          once they do.
        </p>
        <div class="row">
          <Button type="button" onclick={() => link.cancelPairing()}>Back</Button>
          {#if link.pairing.codeWrong}
            <Button type="button" variant="primary" onclick={() => link.retryCode()}>Enter the code again</Button>
          {/if}
        </div>
      </div>
    {:else if link.pairing && byPassword}
      <form onsubmit={submitPassword} data-testid="admin-login">
        <h2><KeyRound size={18} /> {link.pairing.signIn ? "Sign in to" : "Connect to"} “{link.pairing.server.name}”</h2>
        {@render ways()}
        <p class="hint">
          Signs in as the site's admin from this computer. It isn't added to the site, and the password isn't saved: you
          type it again after closing {appName}, or after 30 minutes without a change.
        </p>
        <label class="name-field">
          <span>The site's admin password</span>
          <!-- svelte-ignore a11y_autofocus -->
          <input type="password" autocomplete="off" autofocus bind:this={passwordField} bind:value={password} disabled={link.connecting} data-testid="admin-login-password" />
        </label>
        {#if link.connectError}<p class="error" role="alert">{link.connectError}</p>{/if}
        <div class="row">
          <Button type="button" onclick={() => link.cancelPairing()}>Back</Button>
          <Button type="submit" variant="primary" disabled={!password || link.connecting}>
            {#if link.connecting}<Loader size={14} class="spin" />{/if} Sign in
          </Button>
        </div>
      </form>
    {:else if link.pairing}
      <form onsubmit={submitCode}>
        <h2><KeyRound size={18} /> Pair with “{link.pairing.server.name}”</h2>
        {#if link.canSignIn && !link.revoked}{@render ways()}{/if}
        {#if link.revoked}
          <p class="removed" role="alert">{REVOKED_TEXT}</p>
          <p class="hint">
            An administrator removed this computer's key. Enter the 6-digit code shown on the server (in its log, or in
            the {adminApp} app on the server machine), or ask for approval below.
          </p>
        {:else}
          <p class="hint">
            This computer isn't paired yet. Enter the 6-digit code shown on the server (in its log, or in the
            {adminApp} app on the server machine).
          </p>
        {/if}
        {#if link.pairing.returnTo}
          <p class="hint" data-testid="pair-return">
            This gives this computer the site's key for uploads, collections, backups and exports. {appName} then
            goes back to {link.pairing.returnTo.replace(/^https?:\/\//, "")}.
          </p>
        {/if}
        <label class="name-field">
          <span>This computer's name</span>
          <input
            type="text"
            value={computer}
            maxlength={COMPUTER_NAME_MAX}
            spellcheck="false"
            title="The administrator sees this name when approving, and in the site's list of keys"
            oninput={(e) => (computer = e.currentTarget.value)}
            onchange={() => {
              link.setComputerName(computer);
              computer = link.computerName();
            }}
            disabled={link.connecting}
          />
        </label>
        <label class="sr-only" for="pair-code">Pairing code</label>
        <input
          id="pair-code"
          class="code"
          inputmode="numeric"
          autocomplete="one-time-code"
          placeholder="000000"
          maxlength="6"
          value={code}
          oninput={onCodeInput}
          disabled={link.connecting}
        />
        {#if link.connectError}<p class="error" role="alert">{link.connectError}</p>{/if}
        <button type="button" class="link" onclick={() => void link.pair(null)} disabled={link.connecting}>
          No code? Ask a site administrator to approve this computer
        </button>
        <div class="row">
          <Button type="button" onclick={() => link.cancelPairing()}>Back</Button>
          <Button type="submit" variant="primary" disabled={code.length !== 6 || link.connecting}>
            {#if link.connecting}<Loader size={14} class="spin" />{/if} Pair
          </Button>
        </div>
      </form>
    {:else}
      {#if canDiscover}
        {#if groups.local}
          <section aria-label="The server on this PC" data-testid="connect-local">
            <div class="list-head"><span class="section-title">This PC</span></div>
            <ul class="servers">
              <li>{@render row(groups.local, true)}</li>
            </ul>
          </section>
        {/if}
        {#if groups.linked.length}
          <section aria-label="Linked servers" data-testid="connect-linked">
            <div class="list-head"><span class="section-title">Linked with this computer</span></div>
            <ul class="servers">
              {#each groups.linked as s (s.id)}
                <li>{@render row(s)}</li>
              {/each}
            </ul>
          </section>
        {/if}
        <section aria-label="Servers on this network" data-testid="connect-unlinked">
          <div class="list-head">
            <span class="section-title">On this network</span>
            <button class="icon" onclick={scan} aria-label="Search again" disabled={scanning}>
              <RefreshCw size={14} class={scanning ? "spin" : ""} />
            </button>
          </div>
          {#if groups.unlinked.length}
            <ul class="servers">
              {#each groups.unlinked as s (s.id)}
                <li>{@render row(s)}</li>
              {/each}
            </ul>
            <p class="hint list-hint">Not linked with this computer yet: connecting pairs it with the server.</p>
          {:else}
            <p class="hint">
              {scanning
                ? "Searching…"
                : groups.local || groups.linked.length
                  ? "No other servers found."
                  : "No servers found. Type an address below."}
            </p>
          {/if}
        </section>
      {/if}

      <form onsubmit={submitAddress}>
        <label for="addr" class="section-title">Server address</label>
        <div class="row">
          <input id="addr" type="text" bind:value={address} placeholder={`booth.local:${DEFAULT_PORT}`} spellcheck="false" />
          <Button type="submit" variant="primary" disabled={link.connecting}>
            {#if link.connecting}<Loader size={14} class="spin" />{/if} Connect
          </Button>
        </div>
        {#if link.connectError}
          <p class="error" role="alert">{link.connectError}</p>
        {/if}
        <p class="hint">A host name or IP address. The port defaults to {DEFAULT_PORT}.</p>
      </form>
    {/if}
  </div>
</main>

<style>
  .removed {
    margin: 0 0 8px;
    padding: 8px 10px;
    border: 1px solid var(--danger);
    border-radius: var(--r);
    background: var(--danger-soft);
    color: var(--text);
    font-weight: 600;
  }
  .connect {
    height: 100%;
    display: grid;
    place-items: center;
    background: radial-gradient(1200px 600px at 50% -10%, var(--surface-panel) 0%, var(--bg-0) 60%);
  }
  .card {
    width: min(480px, calc(100vw - 32px));
    background: var(--bg-1);
    border: 1px solid var(--line);
    border-radius: 12px;
    padding: 28px;
    box-shadow: var(--shadow-dialog);
    display: flex;
    flex-direction: column;
    gap: 20px;
  }
  header {
    display: flex;
    align-items: center;
    gap: 14px;
  }
  h1 {
    margin: 0;
    font-size: 22px;
  }
  h2 {
    margin: 0 0 6px;
    font-size: 15px;
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .sub {
    margin: 2px 0 0;
    color: var(--text-dim);
  }
  form {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .row {
    display: flex;
    gap: 8px;
  }
  .row input {
    flex: 1;
  }
  input {
    min-height: 36px !important;
    font-size: 14px;
  }
  .name-field {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 12px;
    color: var(--text-dim);
  }
  .code {
    font-family: var(--mono);
    font-size: 28px !important;
    letter-spacing: 0.4em;
    text-align: center;
    padding: 10px !important;
  }
  form .row:last-child {
    justify-content: flex-end;
  }
  .hint {
    margin: 0;
    color: var(--text-dim);
    font-size: 12px;
  }
  .link {
    align-self: flex-start;
    padding: 0;
    border: 0;
    background: none;
    color: var(--accent-ring);
    font-size: 12px;
    text-decoration: underline;
    cursor: pointer;
  }
  .link:disabled {
    opacity: 0.55;
    cursor: default;
  }
  .waiting {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .waiting .row {
    justify-content: flex-end;
  }
  .status {
    display: flex;
    align-items: center;
    gap: 8px;
    color: var(--text-dim);
  }
  .error {
    margin: 0;
    color: var(--danger-text);
    background: rgba(229, 72, 77, 0.12);
    border: 1px solid rgba(229, 72, 77, 0.4);
    padding: 8px 10px;
    border-radius: var(--radius);
  }
  .list-head {
    display: flex;
    justify-content: space-between;
    align-items: center;
    margin-bottom: 6px;
  }
  .list-hint {
    margin-top: 6px;
  }
  .icon {
    background: none;
    border: 0;
    color: var(--text-dim);
    padding: 4px;
    border-radius: 4px;
  }
  .servers {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .server {
    width: 100%;
    display: grid;
    grid-template-columns: auto 1fr;
    grid-template-rows: auto auto;
    column-gap: 10px;
    text-align: left;
    align-items: center;
    padding: 10px 12px;
    border-radius: var(--radius);
    border: 1px solid var(--line);
    background: var(--bg-2);
  }
  .server:hover:not(:disabled) {
    border-color: var(--accent);
  }
  .server :global(svg) {
    grid-row: span 2;
  }
  .name {
    font-weight: 600;
  }
  .meta {
    color: var(--text-dim);
    font-size: 12px;
  }
  :global(.spin) {
    animation: spin 1s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>
