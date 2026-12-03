<script lang="ts">
  // The admin panel's shell: who this browser is at the top (the server machine itself, or a
  // paired PC with what this window acts as), the left nav in two groups (Site administration,
  // Maintenance & status) and the page. The Site pages are Oriel's own tabs.
  import Logo from "../lib/components/Logo.svelte";
  import TriangleAlert from "lucide-svelte/icons/triangle-alert";
  import { ICON_SIZE, ICON_STROKE } from "../lib/ui/types";
  import { roleText } from "../lib/connection/siteSession";
  import { apiWarning, damagedWarning } from "../lib/pages/site/logic";
  import { detailsLines } from "../lib/shell/details";
  import { setupView } from "../lib/site/setup.svelte";
  import SecurityTab from "../lib/pages/site/SecurityTab.svelte";
  import PcsTab from "../lib/pages/site/PcsTab.svelte";
  import CodesTab from "../lib/pages/site/CodesTab.svelte";
  import UsersCard from "../lib/pages/site/UsersCard.svelte";
  import CodexTab from "../lib/pages/site/CodexTab.svelte";
  import BackupsTab from "../lib/pages/site/BackupsTab.svelte";
  import UpdatesTab from "../lib/pages/site/UpdatesTab.svelte";
  import DevicesTab from "../lib/pages/site/DevicesTab.svelte";
  import SetupWizard from "../lib/pages/site/SetupWizard.svelte";
  import "../lib/pages/site/site.css";
  import type { AdminState } from "./admin.svelte";
  import { visibleNav, type AdminPageId } from "./nav";
  import ServerMachinePage from "./pages/ServerMachinePage.svelte";
  import StatusPage from "./pages/StatusPage.svelte";
  import OutputsPage from "./pages/OutputsPage.svelte";
  import LogsPage from "./pages/LogsPage.svelte";

  let { admin }: { admin: AdminState } = $props();
  let site = $derived(admin.site);
  let you = $derived(site.status?.you ?? null);
  let setup = $derived(setupView(site.status?.setup));
  let nav = $derived(visibleNav(setup, (c) => admin.has(c)));
  let who = $derived(
    admin.local
      ? "This browser is on the server machine: it is the site's admin."
      : you?.pc
        ? `${you.pc.name}${you.signedIn && you.user ? ` · signed in as ${you.user}` : ""} · this window acts as ${roleText(you.role)}`
        : "",
  );
  let apiWarn = $derived(apiWarning(site.status));
  let damagedWarn = $derived(damagedWarning(site.status));
  let badge = (id: AdminPageId): number => (id === "pcs" ? site.pairings.length : id === "setup" && setup !== "none" ? 1 : 0);
  const IMPORT_NOTE = "Import from ProPresenter in Vesper Oriel on the PC that has the ProPresenter library.";
</script>

<div class="admin">
  <header class="top">
    <Logo size={26} />
    <span class="brand">Vesper admin</span>
    <span class="site" data-testid="admin-site">{site.status?.name || admin.server?.name || ""}</span>
    <span class="grow"></span>
    <span class="who" data-testid="admin-who">{who}</span>
    {#if !admin.local}
      <button type="button" class="link" onclick={() => admin.forget()} title="Forget this browser's key: it pairs again">Forget this browser</button>
    {/if}
  </header>
  <div class="body">
    <nav aria-label="Admin pages">
      {#each nav as g (g.name)}
        <span class="group">{g.name}</span>
        {#each g.items as i (i.id)}
          {@const n = badge(i.id)}
          <button type="button" class:cur={admin.page === i.id} aria-current={admin.page === i.id ? "page" : undefined} onclick={() => admin.go(i.id)} data-testid="admin-nav-{i.id}">
            <span class="name">{i.name}</span>
            {#if n > 0}<span class="badge">{i.id === "setup" ? "!" : n}</span>{/if}
          </button>
        {/each}
      {/each}
    </nav>
    <main class="site-page">
      {#if apiWarn}
        <div class="warn" role="status"><TriangleAlert size={ICON_SIZE} strokeWidth={ICON_STROKE} aria-hidden="true" /><span>{apiWarn}</span></div>
      {/if}
      {#if damagedWarn}
        <div class="warn" role="status"><TriangleAlert size={ICON_SIZE} strokeWidth={ICON_STROKE} aria-hidden="true" /><span>{damagedWarn}</span></div>
      {/if}
      {#if admin.page === "setup"}
        <div class="st-head"><h1>Setup</h1></div>
        {#if site.status && setup !== "none"}
          <SetupWizard
            setup={site.status.setup}
            {you}
            users={site.users}
            adminPasswordSet={site.settings ? site.settings.adminPasswordSet : null}
            siteName={site.status.nameSet ? site.status.name : (admin.server?.name ?? "")}
            collectionName={admin.codexStatus?.collectionName ?? ""}
            actions={site.setupActions()}
            importNote={IMPORT_NOTE}
            ontakeover={() => void site.takeOverSetup()}
            onlater={() => admin.go("security")}
            ondone={() => admin.go("security")}
          />
        {:else}
          <p class="st-note" data-testid="admin-set-up">This site is set up. Its access and admin password are in Security.</p>
        {/if}
      {:else if admin.page === "security"}
        <SecurityTab />
      {:else if admin.page === "pcs"}
        <PcsTab />
      {:else if admin.page === "codes"}
        <CodesTab />
      {:else if admin.page === "users"}
        <div class="st-head"><h1>Users</h1><span class="sub">People who sign in with their own name and password at the Full users setup.</span></div>
        <UsersCard />
      {:else if admin.page === "codex"}
        <CodexTab />
        <BackupsTab />
      {:else if admin.page === "updates"}
        <UpdatesTab />
      {:else if admin.page === "machine"}
        <ServerMachinePage {admin} />
      {:else if admin.page === "outputs"}
        <OutputsPage {admin} />
      {:else if admin.page === "status"}
        <StatusPage {admin} />
      {:else if admin.page === "machines"}
        <DevicesTab here={admin.details ? detailsLines(admin.details) : null} />
      {:else if admin.page === "logs"}
        <LogsPage {admin} />
      {/if}
    </main>
  </div>
</div>

<style>
  .admin {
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
    color: var(--text-label);
    font-size: var(--fs-sm);
  }
  .link {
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
  }
</style>
