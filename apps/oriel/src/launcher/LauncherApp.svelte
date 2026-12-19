<script lang="ts">
  // The Vesper Launcher's window (`launcher.html` at the Launcher's `GET /`; the tray app shows
  // it with `?in=tray`): the setup (what this PC is for, the site and its library, what to
  // install and from where, joining the site) and the main window (this PC, its products,
  // diagnostics, logs, changing what it does).
  import { onMount } from "svelte";
  import "./launcher.css";
  import { LauncherApi } from "./api";
  import { followOpenApps } from "./openApps";
  import { LauncherState } from "./state.svelte";
  import Setup from "./setup/Setup.svelte";
  import Window from "./window/Window.svelte";

  const st = new LauncherState(new LauncherApi(), new URLSearchParams(location.search).get("in") === "tray");
  if (location.hash === "#diagnostics") st.tab = "diag";
  let live = $state("");
  $effect(() => {
    if (st.toast) live = st.toast;
  });

  onMount(() => {
    // (Not while a list is open: reading again would close it.)
    st.start(() => document.activeElement?.tagName === "SELECT");
    // The tray's "Check this PC…" opens the window at #diagnostics.
    const hash = () => {
      if (location.hash === "#diagnostics") {
        st.view = "main";
        st.tab = "diag";
        st.diag.data = null;
      }
    };
    addEventListener("hashchange", hash);
    // The apps open in this session (the tray app says): "Open" on their cards.
    const unfollow = followOpenApps((apps) => (st.openApps = apps));
    return () => {
      removeEventListener("hashchange", hash);
      unfollow();
      st.stop();
    };
  });

  function keydown(e: KeyboardEvent) {
    const t = e.target as HTMLElement | null;
    // Arrow keys move within a group of choices and between tabs.
    const g = t?.closest?.('[role="radiogroup"], [role="tablist"]');
    if (g && ["ArrowRight", "ArrowDown", "ArrowLeft", "ArrowUp"].includes(e.key)) {
      const items = [...g.querySelectorAll<HTMLElement>('[role="radio"]:not(:disabled), [role="tab"]')];
      const i = items.indexOf(t as HTMLElement);
      if (i >= 0) {
        e.preventDefault();
        const n = items[(i + (e.key === "ArrowRight" || e.key === "ArrowDown" ? 1 : items.length - 1)) % items.length];
        n?.focus();
        n?.click();
      }
    }
    if (e.key === "Enter" && t && ["typed", "code", "siteName", "siteCode", "pcName"].includes(t.id)) document.querySelector<HTMLButtonElement>(".wz-foot .btn.pri:not(:disabled)")?.click();
    if (e.key === "Escape" && st.dialog) st.dialog = null;
  }
</script>

<svelte:window onkeydown={keydown} />

<div class="vl">
  {#if st.view === "setup" && st.wz}<Setup {st} />{:else}<Window {st} />{/if}
  {#if st.toast}<div class="toast" aria-hidden="true">{st.toast}</div>{/if}
  <div class="sr" role="status" aria-live="polite">{live}</div>
</div>
