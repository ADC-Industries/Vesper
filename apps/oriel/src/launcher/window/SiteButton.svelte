<script lang="ts">
  // "Site settings": the site's settings in Oriel (installed here) or the server's web control,
  // at this PC's server or the site's; nothing without a site. In the tray app's window the
  // link goes through the tray app, which opens it on the desktop.
  import * as L from "../logic";
  import type { LauncherState } from "../state.svelte";

  let { st, where }: { st: LauncherState; where: "head" | "card" } = $props();
  let s = $derived(L.siteSettings(st.ov, st.inTray));
</script>

{#if s}
  <a
    class="btn sm"
    href={s.open}
    target={!st.inTray && !s.oriel ? "_blank" : undefined}
    rel={!st.inTray && !s.oriel ? "noopener" : undefined}
    data-act="site-settings"
    data-v={where}
    title="{s.where}: {s.server}"
    >Site settings<svg width="11" height="11" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
      ><path d="M5 2H2v8h8V7M7 1.5h3.5V5M10.5 1.5 5.5 6.5" /></svg
    ></a
  >
{/if}
