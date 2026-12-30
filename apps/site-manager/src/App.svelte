<script lang="ts">
  // Vesper Site Manager. The desktop app starts on the family's connect screen; the same app in
  // a browser (`http://<server>:5555/admin/`) connects to the server it was loaded from and
  // pairs there. Connected, both show the shell; the pages read their state from the context.
  import { onMount } from "svelte";
  import { ConnectScreen, UnlockDialog } from "@vesper/ui";
  import { isTauri } from "@vesper/client";
  import { APP_FULL_NAME } from "./lib/config";
  import { creds } from "./lib/creds";
  import { launchLink, onLink } from "./lib/link";
  import Mark from "./lib/Mark.svelte";
  import ResetPassword from "./lib/pages/site/ResetPassword.svelte";
  import { provideSite } from "./lib/site/host";
  import { AppState } from "./shell/app.svelte";
  import { pageFromHash } from "./shell/nav";
  import BrowserConnect from "./shell/BrowserConnect.svelte";
  import Notices from "./shell/Notices.svelte";
  import Prompt from "./shell/Prompt.svelte";
  import Shell from "./shell/Shell.svelte";

  const app = new AppState(isTauri() ? null : location.origin);
  provideSite({ page: app.site, updates: app.updates, displays: app.displays, collections: app.collections, reset: app.reset, go: (p) => app.go(p) });
  let booted = $state(false);

  // The unlock question offers the reset on the server's own PC.
  $effect(() => {
    if (app.site.ask) void app.reset.look();
  });
  function forgot() {
    app.site.reply(null);
    app.reset.open = true;
  }

  onMount(() => {
    let unlisten: (() => void) | null = null;
    let gone = false;
    void (async () => {
      await app.boot(location.hash);
      booted = true;
      const link = await launchLink();
      if (link) await app.followLink(link);
      const off = await onLink((url) => void app.followLink(url));
      if (gone) off();
      else unlisten = off;
    })();
    const moved = () => {
      const p = pageFromHash(location.hash);
      if (p && p !== app.page && app.phase === "ready") app.go(p, true);
    };
    addEventListener("popstate", moved);
    return () => {
      gone = true;
      unlisten?.();
      removeEventListener("popstate", moved);
      app.stop();
    };
  });
</script>

{#if app.phase === "ready"}
  <Shell {app} />
{:else if app.phase === "connect"}
  <ConnectScreen {booted} link={app.link} {creds} appName={APP_FULL_NAME}>
    {#snippet logo()}<Mark size={40} />{/snippet}
  </ConnectScreen>
{:else}
  <BrowserConnect {app} />
{/if}
<Notices {app} />
{#if app.prompt}{#key app.prompt}<Prompt {app} />{/key}{/if}
{#if app.site.ask}<UnlockDialog ask={app.site.ask} onreply={(v) => app.site.reply(v)} onforgot={app.reset.here ? forgot : undefined} />{/if}
{#if app.reset.open}<ResetPassword reset={app.reset} />{/if}
