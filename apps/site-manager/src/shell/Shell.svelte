<script lang="ts">
  // The app's shell once connected: at the top the site, the server and what this window acts
  // as; on the left the pages in three groups (nav.ts) with what waits on each; then the page.
  import TriangleAlert from "lucide-svelte/icons/triangle-alert";
  import { Button, ICON_SIZE, ICON_STROKE } from "@vesper/ui";
  import { roleText } from "@vesper/client";
  import { attentionCount, detailsLines, setupView } from "@vesper/client/site";
  import { APP_FULL_NAME } from "../lib/config";
  import Mark from "../lib/Mark.svelte";
  import { apiWarning, damagedWarning } from "../lib/pages/site/logic";
  import { tabDot } from "../lib/pages/site/cloudBackup";
  import CollectionsPage from "../lib/pages/collections/CollectionsPage.svelte";
  import OverviewPage from "../lib/pages/overview/OverviewPage.svelte";
  import BackupsTab from "../lib/pages/site/BackupsTab.svelte";
  import CloudBackupTab from "../lib/pages/site/CloudBackupTab.svelte";
  import CodesTab from "../lib/pages/site/CodesTab.svelte";
  import CodexTab from "../lib/pages/site/CodexTab.svelte";
  import DevicesTab from "../lib/pages/site/DevicesTab.svelte";
  import JoinTab from "../lib/pages/site/JoinTab.svelte";
  import PcsTab from "../lib/pages/site/PcsTab.svelte";
  import RemoteAccessTab from "../lib/pages/site/RemoteAccessTab.svelte";
  import SecurityTab from "../lib/pages/site/SecurityTab.svelte";
  import SetupWizard from "../lib/pages/site/SetupWizard.svelte";
  import UpdatesTab from "../lib/pages/site/UpdatesTab.svelte";
  import UsersCard from "../lib/pages/site/UsersCard.svelte";
  import "@vesper/ui/cards.css";
  import type { AppState } from "./app.svelte";
  import { visibleNav, type PageId } from "./nav";
  import LogsPage from "./pages/LogsPage.svelte";
  import OutputsPage from "./pages/OutputsPage.svelte";
  import ServerMachinePage from "./pages/ServerMachinePage.svelte";
  import StatusPage from "./pages/StatusPage.svelte";

  let { app }: { app: AppState } = $props();
  let site = $derived(app.site);
  let you = $derived(site.status?.you ?? null);
  let setup = $derived(setupView(site.status?.setup));
  let nav = $derived(visibleNav(app.facts()));
  let desktop = $derived(app.origin === null);
  let server = $derived(app.server?.name ?? "");
  let siteName = $derived(site.status?.name || server);
  let who = $derived(
    app.local
      ? "On the server machine: always the site's admin"
      : you?.pc
        ? `${you.pc.name}${you.signedIn && you.user ? ` · signed in as ${you.user}` : ""} · acts as ${roleText(you.role)}`
        : "",
  );
  let here = $derived(app.details ? detailsLines(app.details) : null);
  let apiWarn = $derived(apiWarning(site.status));
  let damagedWarn = $derived(damagedWarning(site.status));
  // In another server's site: its devices, joins and codes are looked after at that server.
  let siteServer = $derived(site.status && !site.status.running && site.membership?.state === "enrolled" ? (site.membership.server ?? "the site's server") : null);

  function badge(id: PageId): number {
    switch (id) {
      case "pcs":
        return site.pairings.length;
      case "join":
        return site.joinRequests.length;
      case "devices":
        return site.devices.filter((d) => d.health === "needsAttention").length;
      case "updates":
        return attentionCount(app.updates.launchers);
      case "backups":
        return site.restores.filter((r) => r.state === "queued" || r.state === "applying" || r.state === "failed").length;
      default:
        return 0;
    }
  }
  let cloudDot = $derived(tabDot(site.cloudBackup));
</script>

<div class="app">
  <header class="top">
    <Mark size={26} />
    <span class="brand">{APP_FULL_NAME}</span>
    <span class="site" data-testid="site">{siteName}{server && server !== siteName ? ` · ${server}` : ""}</span>
    <span class="grow"></span>
    <span class="who" data-testid="who" title={who}>{who}</span>
    {#if desktop}
      <button type="button" class="link" onclick={() => app.disconnect()}>Change server</button>
    {:else if !app.local}
      <button type="button" class="link" onclick={() => app.forget()} title="Forget this browser's key: it pairs again">Forget this browser</button>
    {/if}
  </header>
  <div class="body">
    <nav aria-label="Pages">
      {#each nav as g (g.name)}
        <span class="group">{g.name}</span>
        {#each g.items as i (i.id)}
          {@const n = badge(i.id)}
          <button type="button" class:cur={app.page === i.id} aria-current={app.page === i.id ? "page" : undefined} onclick={() => app.go(i.id)} data-testid="nav-{i.id}">
            <span class="name">{i.name}</span>
            {#if n > 0}<span class="badge">{n}</span>{/if}
            {#if i.id === "setup"}<span class="nav-dot" role="img" aria-label="Not finished"></span>{/if}
            {#if i.id === "cloud" && cloudDot}
              {@const label = cloudDot === "error" ? "A copy is failing" : "A copy is late"}
              <span class="nav-dot {cloudDot}" role="img" aria-label={label} title={label}></span>
            {/if}
          </button>
        {/each}
      {/each}
    </nav>
    <main class="st-page">
      {#if apiWarn}
        <div class="warn" role="status" data-testid="api-error"><TriangleAlert size={ICON_SIZE} strokeWidth={ICON_STROKE} aria-hidden="true" /><span>{apiWarn}</span></div>
      {/if}
      {#if damagedWarn}
        <div class="warn" role="status" data-testid="settings-damaged">
          <TriangleAlert size={ICON_SIZE} strokeWidth={ICON_STROKE} aria-hidden="true" />
          <span class="grow">{damagedWarn}</span>
          {#if app.page !== "security"}<Button size="sm" onclick={() => app.go("security")}>Open Security</Button>{/if}
        </div>
      {/if}
      {#if siteServer && (app.page === "devices" || app.page === "join")}
        <div class="st-head"><h1>{app.page === "devices" ? "Devices" : "Join requests"}</h1></div>
        <p class="st-note" data-testid="site-elsewhere">
          This server is part of the site at {siteServer}. The site's devices, join requests and site codes are looked after there: connect {APP_FULL_NAME} to that server.
        </p>
      {:else if app.page === "overview"}
        <OverviewPage {here} />
      {:else if app.page === "setup"}
        {#if site.status && setup !== "none"}
          <SetupWizard
            setup={site.status.setup}
            {you}
            users={site.users}
            adminPasswordSet={site.settings ? site.settings.adminPasswordSet : null}
            siteName={site.status.nameSet ? site.status.name : server}
            collectionName={app.codexStatus?.collectionName ?? ""}
            actions={site.setupActions()}
            ontakeover={() => void site.takeOverSetup()}
            onlater={() => app.go("overview")}
            ondone={() => app.go("overview")}
          />
        {:else}
          <div class="st-head"><h1>Setup</h1></div>
          <p class="st-note" data-testid="set-up">This site is set up. Its access and admin password are in Security.</p>
        {/if}
      {:else if app.page === "devices"}
        <DevicesTab {here} />
      {:else if app.page === "pcs"}
        <PcsTab />
      {:else if app.page === "codes"}
        <CodesTab />
      {:else if app.page === "join"}
        <JoinTab />
      {:else if app.page === "users"}
        <div class="st-head"><h1>Users</h1><span class="sub">People who sign in with their own name and password when the site's access is Full users.</span></div>
        <UsersCard />
      {:else if app.page === "security"}
        <SecurityTab />
      {:else if app.page === "codex"}
        <CodexTab />
      {:else if app.page === "collections"}
        <CollectionsPage />
      {:else if app.page === "backups"}
        <BackupsTab />
      {:else if app.page === "cloud"}
        <CloudBackupTab />
      {:else if app.page === "updates"}
        <UpdatesTab />
      {:else if app.page === "remote"}
        <RemoteAccessTab />
      {:else if app.page === "machine"}
        <ServerMachinePage {app} />
      {:else if app.page === "outputs"}
        <OutputsPage {app} />
      {:else if app.page === "hardware"}
        <StatusPage {app} />
      {:else if app.page === "logs"}
        <LogsPage {app} />
      {/if}
    </main>
  </div>
</div>

<style>
  .app {
    height: 100vh;
    display: flex;
    flex-direction: column;
    background: var(--surface-app);
  }
  .top {
    flex: none;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 16px;
    border-bottom: 1px solid var(--line);
    background: var(--surface-panel);
  }
  .brand {
    white-space: nowrap;
    font-weight: 700;
    color: var(--text-strong);
  }
  .site {
    color: var(--text-label);
  }
  .site:not(:empty)::before {
    content: "·";
    margin-right: 10px;
    color: var(--text-meta);
  }
  .grow {
    flex: 1;
  }
  .who {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-label);
    font-size: var(--fs-sm);
  }
  .link {
    white-space: nowrap;
    padding: 0;
    border: 0;
    background: none;
    font: inherit;
    font-size: var(--fs-sm);
    color: var(--accent-link);
    cursor: pointer;
  }
  .body {
    flex: 1;
    min-height: 0;
    display: flex;
  }
  nav {
    flex: 0 0 230px;
    padding: 10px;
    display: flex;
    flex-direction: column;
    gap: 2px;
    background: var(--surface-panel);
    border-right: 1px solid var(--line);
    overflow-y: auto;
  }
  .group {
    margin: 10px 10px 4px;
    font-size: var(--fs-xs);
    font-weight: 700;
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: var(--text-meta);
  }
  .group:first-child {
    margin-top: 2px;
  }
  nav button {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 10px;
    border: 0;
    border-radius: var(--r);
    background: transparent;
    color: var(--text-2);
    text-align: left;
    font-size: var(--fs);
    cursor: pointer;
  }
  nav button:hover {
    background: var(--surface-raised);
  }
  nav button.cur {
    background: var(--accent-sel);
    color: var(--text-strong);
  }
  .name {
    flex: 1;
  }
  .nav-dot {
    flex: none;
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--live);
  }
  .nav-dot.error {
    background: var(--danger);
  }
  .badge {
    min-width: 18px;
    padding: 1px 6px;
    border-radius: 9px;
    background: var(--accent);
    color: var(--text-strong);
    font-size: var(--fs-xs);
    font-weight: 700;
    text-align: center;
  }
  main {
    flex: 1;
    min-width: 0;
    overflow-y: auto;
    padding: 16px 20px 28px;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  main > :global(*) {
    flex-shrink: 0;
  }
  .warn {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    padding: 9px 12px;
    border: 1px solid var(--live);
    border-radius: var(--r-card);
    background: var(--live-soft);
    color: var(--text-strong);
    line-height: 1.4;
  }
  .warn :global(svg) {
    flex: none;
    margin-top: 1px;
    color: var(--live);
  }
</style>
