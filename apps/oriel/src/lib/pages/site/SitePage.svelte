<script lang="ts">
  // The Site page (plan 4.9): the toolbar (the site, device counts, the site code and New code),
  // the tabs on the left (Devices, PCs, Pairing codes, Join requests, Displays, Codex, Backups,
  // Cloud backup and Remote access (the site's server only), Updates, Security, with badges) and
  // the current tab (the unlock prompt is in the main view, so the Library uses it too). Updates (G10) shows when the server has the update channel (`updates`); Signage with `signage`.
  import Monitor from "lucide-svelte/icons/monitor";
  import Laptop from "lucide-svelte/icons/laptop";
  import KeyRound from "lucide-svelte/icons/key-round";
  import LogIn from "lucide-svelte/icons/log-in";
  import BookOpen from "lucide-svelte/icons/book-open";
  import Download from "lucide-svelte/icons/download";
  import Shield from "lucide-svelte/icons/shield";
  import CircleArrowUp from "lucide-svelte/icons/circle-arrow-up";
  import MonitorPlay from "lucide-svelte/icons/monitor-play";
  import TriangleAlert from "lucide-svelte/icons/triangle-alert";
  import Tv from "lucide-svelte/icons/tv";
  import Globe from "lucide-svelte/icons/globe";
  import CloudUpload from "lucide-svelte/icons/cloud-upload";
  import { onDestroy, onMount } from "svelte";
  import PageFrame from "../PageFrame.svelte";
  import { Button, ICON_SIZE, ICON_STROKE } from "@vesper/ui";
  import { session } from "../../state/session.svelte";
  import { shell } from "../../state/shell.svelte";
  import { siteState, sitePage } from "../../state/site.svelte";
  import { updatesPage } from "../../state/updates.svelte";
  import { libraryPage } from "../../state/library.svelte";
  import { serverDetails } from "../../state/details.svelte";
  import { mosaicPage } from "../../state/mosaic.svelte";
  import { detailsLines } from "../../shell/details";
  import { provideSite } from "../../site/host";
  import CodexBoxes from "./CodexBoxes.svelte";
  import SetupWizard from "./SetupWizard.svelte";
  import { setupView } from "../../site/setup.svelte";
  import "./site.css";
  import { attentionCount } from "./updates";
  import { apiWarning, damagedWarning, deviceSummary, mmss, spacedCode, type SiteTab } from "./logic";
  import DevicesTab from "./DevicesTab.svelte";
  import JoinTab from "./JoinTab.svelte";
  import PcsTab from "./PcsTab.svelte";
  import CodesTab from "./CodesTab.svelte";
  import CodexTab from "./CodexTab.svelte";
  import BackupsTab from "./BackupsTab.svelte";
  import SecurityTab from "./SecurityTab.svelte";
  import UpdatesTab from "./UpdatesTab.svelte";
  import DisplaysTab from "./DisplaysTab.svelte";
  import SignageTab from "./SignageTab.svelte";
  import RemoteAccessTab from "./RemoteAccessTab.svelte";
  import CloudBackupTab from "./CloudBackupTab.svelte";
  import { tabDot } from "./cloudBackup";

  // The tabs read the Site state from the context (the web admin panel gives its own).
  provideSite({ page: sitePage, updates: updatesPage });

  onMount(() => sitePage.open());
  onDestroy(() => sitePage.close());

  let now = $state(Date.now());
  const tick = setInterval(() => (now = Date.now()), 1000);
  onDestroy(() => clearInterval(tick));

  // Devices: "This Vesper" (G9) and Mosaic's display boxes (read once as the tab opens).
  $effect(() => {
    if (sitePage.tab !== "devices") return;
    if (siteState.has("mosaic")) void mosaicPage.load();
    return serverDetails.use();
  });
  function manageCollections() {
    libraryPage.go({ kind: "collections" });
    shell.go("library");
  }

  let attention = $derived(sitePage.devices.filter((d) => d.health === "needsAttention").length);
  const ALL_TABS: { id: SiteTab; name: string; icon: typeof Monitor }[] = [
    { id: "devices", name: "Devices", icon: Monitor },
    { id: "pcs", name: "PCs", icon: Laptop },
    { id: "codes", name: "Pairing codes", icon: KeyRound },
    { id: "join", name: "Join requests", icon: LogIn },
    { id: "displays", name: "Displays", icon: MonitorPlay },
    { id: "signage", name: "Signage", icon: Tv },
    { id: "codex", name: "Codex", icon: BookOpen },
    { id: "backups", name: "Backups", icon: Download },
    { id: "cloud", name: "Cloud backup", icon: CloudUpload },
    { id: "updates", name: "Updates", icon: CircleArrowUp },
    { id: "remote", name: "Remote access", icon: Globe },
    { id: "security", name: "Security", icon: Shield },
  ];
  // Updates only on a server with the update channel; Displays with Mosaic (`mosaic`); Remote
  // access on the site's server only (its Site Manager runs here).
  let TABS = $derived(
    ALL_TABS.filter(
      (t) =>
        (t.id !== "updates" || siteState.has("updates")) &&
        (t.id !== "displays" || siteState.has("mosaic")) &&
        (t.id !== "signage" || siteState.has("signage")) &&
        (t.id !== "remote" || !!sitePage.status?.running) &&
        (t.id !== "cloud" || !!sitePage.status?.running),
    ),
  );
  function badge(id: SiteTab): number {
    if (id === "join") return sitePage.joinRequests.length;
    if (id === "pcs") return sitePage.pairings.length;
    if (id === "devices") return attention;
    if (id === "updates") return attentionCount(updatesPage.launchers);
    if (id === "backups") return sitePage.restores.filter((r) => r.state === "queued" || r.state === "applying" || r.state === "failed").length;
    return 0;
  }
  // A dot instead of a count: red while a cloud copy fails, amber while one is late.
  let cloudDot = $derived(tabDot(sitePage.cloudBackup));
  function dot(id: SiteTab): { status: "error" | "warn"; label: string } | null {
    if (id === "cloud" && cloudDot) return { status: cloudDot, label: cloudDot === "error" ? "A copy is failing" : "A copy is late" };
    return null;
  }

  let code = $derived(sitePage.joinCode);
  let left = $derived(code ? Math.max(0, code.expiresInSeconds - Math.floor((now - sitePage.joinCodeAt) / 1000)) : 0);
  let codesOff = $derived(sitePage.status?.joinMode === "approval");
  // In another server's site: its devices, joins and codes are managed at that site's server.
  let siteServer = $derived(
    sitePage.status && !sitePage.status.running && sitePage.membership?.state === "enrolled" ? (sitePage.membership.server ?? "the site's server") : null,
  );
  // The Site Manager runs, but without its admin panel (its port taken): on every tab.
  let apiWarn = $derived(apiWarning(sitePage.status));
  // Started from damaged site settings: locked down until the access is set again (Security).
  let damagedWarn = $derived(damagedWarning(sitePage.status));
</script>

<PageFrame page="site">
  {#snippet controls()}
    <span class="summary" data-testid="site-summary">
      {sitePage.status?.name || session.server?.name || "This site"}{sitePage.devices.length ? ` · ${deviceSummary(sitePage.devices)}` : ""}
    </span>
    <span class="grow"></span>
    {#if siteServer}
      <span class="meta">In the site at {siteServer}</span>
    {:else if codesOff}
      <span class="meta">Site codes are off · devices ask to join</span>
    {:else if code?.code && left > 0}
      <span class="meta">Site code</span>
      <span class="code" aria-label={`Site code ${code.code.split("").join(" ")}`}>{spacedCode(code.code)}</span>
      <span class="meta tab-nums">· single use · expires in {mmss(left)} ·</span>
      <Button size="sm" onclick={() => sitePage.newCode()}>New code</Button>
    {:else}
      <span class="meta">No site code</span>
      <Button size="sm" onclick={() => sitePage.newCode()}>New code</Button>
    {/if}
  {/snippet}

  <div class="site-page">
    <nav aria-label="Site sections">
      {#each TABS as t (t.id)}
        {@const n = badge(t.id)}
        {@const d = dot(t.id)}
        <button type="button" class:cur={sitePage.tab === t.id} aria-current={sitePage.tab === t.id ? "page" : undefined} onclick={() => (sitePage.tab = t.id)} data-testid="site-tab-{t.id}">
          <t.icon size={ICON_SIZE} strokeWidth={ICON_STROKE} aria-hidden="true" />
          <span class="name">{t.name}</span>
          {#if n > 0}<span class="badge">{n}</span>{/if}
          {#if d}<span class="tab-dot {d.status}" role="img" aria-label={d.label} title={d.label} data-testid="site-tab-{t.id}-dot"></span>{/if}
        </button>
      {/each}
    </nav>
    <main>
      {#if apiWarn}
        <div class="api-warn" role="status" data-testid="site-api-error">
          <TriangleAlert size={ICON_SIZE} strokeWidth={ICON_STROKE} aria-hidden="true" />
          <span>{apiWarn}</span>
        </div>
      {/if}
      {#if damagedWarn}
        <div class="api-warn" role="status" data-testid="site-settings-damaged">
          <TriangleAlert size={ICON_SIZE} strokeWidth={ICON_STROKE} aria-hidden="true" />
          <span class="grow">{damagedWarn}</span>
          {#if sitePage.tab !== "security"}
            <Button size="sm" onclick={() => (sitePage.tab = "security")}>Open Security</Button>
          {/if}
        </div>
      {/if}
      {#if setupView(sitePage.status?.setup) === "held" && sitePage.status}
        <SetupWizard
          setup={sitePage.status.setup}
          you={sitePage.status.you}
          adminPasswordSet={null}
          actions={sitePage.setupActions()}
          ontakeover={() => void sitePage.takeOverSetup()}
        />
      {:else if setupView(sitePage.status?.setup) === "wizard" && siteState.setupLater}
        <div class="api-warn setup" role="status" data-testid="site-setup-later">
          <TriangleAlert size={ICON_SIZE} strokeWidth={ICON_STROKE} aria-hidden="true" />
          <span class="grow">This site isn't set up yet: its library and who can do admin actions.</span>
          <Button size="sm" variant="primary" onclick={() => (siteState.setupLater = false)}>Set up now…</Button>
        </div>
      {/if}
      {#if siteServer && (sitePage.tab === "devices" || sitePage.tab === "join")}
        <div class="st-head"><h1>{sitePage.tab === "devices" ? "Devices" : "Join requests"}</h1></div>
        <p class="st-note" data-testid="site-elsewhere">
          This server is part of the site at {siteServer}. The site's devices, join requests and site codes are managed on that server's Site page.
        </p>
      {:else if sitePage.tab === "devices"}
        <DevicesTab here={serverDetails.details ? detailsLines(serverDetails.details) : null} mosaic={mosaicPage.state} />
      {:else if sitePage.tab === "join"}
        <JoinTab />
      {:else if sitePage.tab === "pcs"}
        <PcsTab />
      {:else if sitePage.tab === "codes"}
        <CodesTab />
      {:else if sitePage.tab === "codex"}
        <CodexTab onmanage={manageCollections}>
          {#snippet boxes()}<CodexBoxes />{/snippet}
        </CodexTab>
      {:else if sitePage.tab === "backups"}
        <BackupsTab />
      {:else if sitePage.tab === "displays" && siteState.has("mosaic")}
        <DisplaysTab />
      {:else if sitePage.tab === "signage" && siteState.has("signage")}
        <SignageTab />
      {:else if sitePage.tab === "updates" && siteState.has("updates")}
        <UpdatesTab />
      {:else if sitePage.tab === "remote" && sitePage.status?.running}
        <RemoteAccessTab />
      {:else if sitePage.tab === "cloud" && sitePage.status?.running}
        <CloudBackupTab />
      {:else}
        <SecurityTab />
      {/if}
    </main>
  </div>
</PageFrame>

<style>
  .summary {
    color: var(--text-label);
  }
  .grow {
    flex: 1;
  }
  .meta {
    color: var(--text-label);
    font-size: var(--fs-sm);
  }
  .tab-nums,
  .code {
    font-variant-numeric: tabular-nums;
  }
  .code {
    font-size: 16px;
    font-weight: 800;
    letter-spacing: 0.12em;
  }
  .site-page {
    flex: 1;
    min-width: 0;
    min-height: 0;
    display: flex;
  }
  nav {
    flex: 0 0 220px;
    padding: 10px;
    display: flex;
    flex-direction: column;
    gap: 2px;
    background: var(--surface-panel);
    border-right: 1px solid var(--line);
    overflow-y: auto;
  }
  nav button {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 9px 10px;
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
  .tab-dot {
    flex: none;
    width: 8px;
    height: 8px;
    border-radius: 50%;
  }
  .tab-dot.error {
    background: var(--danger);
  }
  .tab-dot.warn {
    background: var(--live);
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
  .api-warn {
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
  .api-warn :global(svg) {
    flex: none;
    margin-top: 1px;
    color: var(--live);
  }

</style>
