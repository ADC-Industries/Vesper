<script lang="ts">
  // The tray icon's flyout (`/tray`; the tray app shows it in a small borderless window by the
  // icon): how this PC stands, an alert when something needs attention, the apps on this PC,
  // and Open / Site settings (in Site Manager or the browser) / Check for updates / Check this PC /
  // Quit. Its buttons navigate to /tray/do/<action>, which the tray app acts on (a browser just
  // stays on the page: the service answers 204).
  import { onMount, tick } from "svelte";
  import "./tray.css";
  import { LauncherApi } from "./api";
  import * as L from "./logic";
  import AppIcon from "./AppIcon.svelte";
  import { home, type HomeItem } from "./home";
  import { followOpenApps } from "./openApps";
  import type { CheckView, MachineView, Overview } from "./types";

  const api = new LauncherApi();
  let ov = $state.raw<Overview | null>(null);
  let machine = $state.raw<MachineView | null>(null);
  let checked = $state("");
  let checking = $state(false);
  // The apps open in this session (the tray app says, while the flyout shows).
  let openApps = $state.raw<string[] | null>(null);
  let fly = $state<HTMLDivElement | null>(null);
  let lastH = 0;
  // The tray app acts on these navigations (open the window, Check this PC, hide, quit, size).
  const tray = (action: string) => {
    location.href = "/tray/do/" + action;
  };

  async function refresh() {
    try {
      const [o, m] = await Promise.all([api.call<Overview>("GET", "/overview"), api.call<MachineView>("GET", "/machine")]);
      machine = m;
      ov = o;
    } catch {
      ov = null;
    }
  }

  let s = $derived(L.status(ov));
  // The programs on this PC, named and worded as on the window's home; one being installed too.
  let here = $derived(ov ? home(ov, machine, { inTray: true, openApps, busy: {} }) : null);
  let apps = $derived(here ? [...here.apps, ...here.background].filter((i) => i.installed || i.look === "work") : []);
  const TONE: Record<HomeItem["look"], string> = { running: "ok", work: "work", primary: "off", plain: "off" };
  let site = $derived(L.siteSettings(ov, true));
  let lastCheck = $derived(L.checkedAt(ov?.lastCheck?.at ?? ov?.channel?.lastReport ?? ov?.github?.status?.lastSuccess));
  // Something is being installed or updated: no check for updates meanwhile. (The yellow light
  // also stands for connecting and for waiting for an approval.)
  let busy = $derived(!!ov && (ov.run?.state === "applying" || ov.status.products.some((p) => p.state === "updating" || p.state === "rollingBack")));
  // Where updates come from, as the check item's tooltip.
  let source = $derived(ov ? (L.updateSource(ov)?.from ?? "") : "");

  // The window takes the flyout's height.
  $effect(() => {
    void [s, apps, site, checked, checking, lastCheck, openApps];
    void tick().then(() => {
      if (!fly) return;
      const h = Math.ceil(fly.getBoundingClientRect().height);
      if (h !== lastH) {
        lastH = h;
        tray("size?h=" + h);
      }
    });
  });

  async function start(product: string) {
    try {
      await api.call("POST", `/products/${encodeURIComponent(product)}/start`, {});
    } catch {
      /* shown by the next read */
    }
    await refresh();
  }

  async function check() {
    // The Launcher checks now (the site's server, or GitHub without one): at most once a
    // minute; sooner, it says when it may again.
    if (checking) return;
    checking = true;
    checked = "";
    try {
      const r = await api.raw("POST", "/check", {});
      const v = (r.data ?? {}) as CheckView & { error?: { message?: string }; last?: CheckView };
      const names = Object.fromEntries((ov?.status.products ?? []).map((p) => [p.product, p.name]));
      const managed = !L.localUpdates(ov);
      checked = r.ok ? L.checkWords(v, names, managed) : r.status === 429 ? `${v.error?.message ?? ""} ${L.checkWords(v.last, names, managed)}`.trim() : (v.error?.message ?? "Couldn't check.");
    } catch {
      checked = "The Launcher isn't answering.";
    }
    checking = false;
    await refresh();
  }

  function keydown(e: KeyboardEvent) {
    if (e.key === "Escape") tray("hide");
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      const items = [...document.querySelectorAll<HTMLElement>("[data-do]")];
      const i = items.indexOf(document.activeElement as HTMLElement);
      e.preventDefault();
      items[(i + (e.key === "ArrowDown" ? 1 : items.length - 1 + (i < 0 ? 1 : 0))) % items.length]?.focus();
    }
  }

  onMount(() => {
    void refresh();
    const timer = setInterval(() => void refresh(), 2000);
    // Shown again: from the top, with what is new.
    const focus = () => {
      checked = "";
      void refresh();
    };
    addEventListener("focus", focus);
    const unfollow = followOpenApps((a) => (openApps = a));
    return () => {
      clearInterval(timer);
      removeEventListener("focus", focus);
      unfollow();
    };
  });
</script>

<svelte:window onkeydown={keydown} />

<div class="vt">
  <div class="fly" id="fly" role="menu" aria-label="Vesper Launcher" bind:this={fly}>
    <div class="head">
      <span class="icon"><AppIcon product="vesper-launcher" size={34} /><span class="d {s.level}"></span></span>
      <span style="display:flex;flex-direction:column;gap:2px;min-width:0"><span class="nm">{ov?.status.machineName ?? "Vesper Launcher"}</span><span class="st t-{s.level}">{s.text}</span></span>
    </div>
    {#if s.level === "work" && s.pct != null}
      <div class="bar" role="progressbar" aria-label={s.text} aria-valuemin="0" aria-valuemax="100" aria-valuenow={s.pct}><div style="width:{s.pct}%"></div></div>
    {/if}
    {#if s.alert}
      <button type="button" role="menuitem" class="item alert {s.level}" data-do="open" onclick={() => tray("open")}
        ><span class="bang" aria-hidden="true">!</span><span style="display:flex;flex-direction:column;gap:2px"
          ><span style="font-weight:600">{s.alert.title}</span><span class="txt">{s.alert.text}</span></span
        ></button
      >
    {/if}
    {#if apps.length}
      <!-- A click does what home's button does: an app opens, or comes to the front, through the
           tray app (/tray/do/launch); a program in the background that stopped starts; anything
           else opens the window. -->
      <div class="sep" role="separator"></div>
      <span class="cap" aria-hidden="true">ON THIS PC</span>
      {#each apps as i (i.key)}
        {@const bad = i.act === "start" && !!i.problem}
        {@const does = i.act === "start" ? `Start ${i.name}` : i.act !== "open" ? "" : i.look === "running" ? `Bring ${i.name} to the front` : `Open ${i.name}`}
        <button
          type="button"
          role="menuitem"
          class="item"
          data-do={i.act === "start" ? "start:" + i.product : i.act === "open" ? "launch:" + i.product : "open"}
          aria-label="{i.name}: {bad ? i.problem : i.button}{does ? `. ${does}` : ''}"
          title={does || undefined}
          onclick={() => (i.act === "start" ? void start(i.product) : i.act === "open" ? tray("launch?p=" + encodeURIComponent(i.product)) : tray("open"))}
        >
          <AppIcon product={i.product} size={24} /><span>{i.name}</span>
          <span class="state t-{bad ? 'bad' : TONE[i.look]}"
            >{#if bad || i.look === "running" || i.look === "work"}<span class="d {bad ? 'bad' : TONE[i.look]}" aria-hidden="true"></span>{/if}{i.button}</span
          >
        </button>
        {#if i.problem && !bad}<div class="note t-bad" role="alert">{i.problem}</div>{/if}
      {/each}
    {/if}
    <div class="sep" role="separator"></div>
    <button type="button" role="menuitem" class="item" data-do="open" onclick={() => tray("open")}>Open Vesper Launcher</button>
    {#if site}
      <!-- The site's settings, in Site Manager or the browser (none without a site): the tray app opens it. -->
      <button type="button" role="menuitem" class="item" data-do="site" title={site.server} onclick={() => (location.href = site.open)}
        >Site settings…<span class="hint">{site.app ? "in Site Manager" : "in the browser"}</span></button
      >
    {/if}
    {#if ov}
      <button type="button" role="menuitem" class="item" data-do="check" title={source || undefined} aria-disabled={busy || checking ? "true" : undefined} onclick={() => void check()}
        >{checking ? "Checking…" : busy ? "Updating…" : "Check for updates"}<span class="hint">{lastCheck}</span></button
      >
      {#if checked}<div class="note" role="status">{checked}</div>{/if}
      <button type="button" role="menuitem" class="item" data-do="diagnostics" onclick={() => tray("diagnostics")}>Check this PC…</button>
    {/if}
    <button type="button" role="menuitem" class="item" data-do="quit" onclick={() => tray("quit")}>Quit the tray icon<span class="hint">Vesper keeps running</span></button>
  </div>
</div>
