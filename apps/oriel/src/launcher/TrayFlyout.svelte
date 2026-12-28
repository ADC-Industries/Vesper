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
  import { followOpenApps } from "./openApps";
  import type { CheckView, Overview } from "./types";
  import Star from "./Star.svelte";

  const api = new LauncherApi();
  let ov = $state.raw<Overview | null>(null);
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
      ov = await api.call<Overview>("GET", "/overview");
    } catch {
      ov = null;
    }
  }

  let s = $derived(L.status(ov));
  let apps = $derived(ov ? ov.status.products.filter((p) => (L.isApp(ov, p.product) || L.installedOnly(ov, p.product)) && p.version) : []);
  let site = $derived(L.siteSettings(ov, true));
  let lastCheck = $derived(L.checkedAt(ov?.lastCheck?.at ?? ov?.channel?.lastReport ?? ov?.github?.status?.lastSuccess));
  let busy = $derived(s.level === "work");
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
      <span class="icon"><Star size={18} /><span class="d {s.level}"></span></span>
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
    {#if ov && apps.length}
      <!-- The apps the Launcher runs (Start), and those it only installs: an app with a window
           (Oriel, Transept, Cantor | Live) launches through the tray app (/tray/do/launch, as the
           window's Launch / Open), and one the tray app says is open reads "Open" and comes to
           the front; a package of programs opens the Launcher. -->
      <div class="sep" role="separator"></div>
      <span class="cap" aria-hidden="true">ON THIS PC</span>
      {#each apps as p (p.product)}
        {@const t = L.tile(p.product, p.name)}
        {@const open = L.isOpen(openApps, p.product)}
        {@const ps = L.appState(p, open)}
        {@const startable = L.isApp(ov, p.product) && p.state !== "running"}
        {@const o = L.openApp(ov, p, true, false, open)}
        {@const openable = o.show && !o.disabled}
        <button
          type="button"
          role="menuitem"
          class="item"
          data-do={startable ? "start:" + p.product : openable ? "launch:" + p.product : "open"}
          aria-label="{p.name}: {ps[0]}{startable ? '. Start it' : openable ? (o.label === 'Open' ? '. Bring it to the front' : '. Launch it') : ''}"
          title={o.problem || o.disabled || (openable ? (o.label === "Open" ? `Bring ${p.name}'s window to the front` : `Launch ${p.name}`) : undefined)}
          onclick={() => (startable ? void start(p.product) : openable ? tray("launch?p=" + encodeURIComponent(p.product)) : tray("open"))}
        >
          <span class="tile" style="background:{t[1]}" aria-hidden="true">{t[0]}</span><span>{p.name}</span>
          <span class="state t-{ps[1]}"><span class="d {ps[1]}" aria-hidden="true"></span>{ps[0]}</span>
        </button>
        {#if o.problem}<div class="note t-bad" role="alert">{o.problem}</div>{/if}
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
