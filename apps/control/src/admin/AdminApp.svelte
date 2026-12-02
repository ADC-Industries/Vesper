<script lang="ts">
  // The web admin panel: connects to the server it was loaded from, pairs when this browser
  // isn't the server machine, then the admin shell. The Site tabs read their state from the
  // context, as on Oriel's Site page.
  import { onMount } from "svelte";
  import { provideSite } from "../lib/site/host";
  import UnlockDialog from "../lib/pages/site/UnlockDialog.svelte";
  import { AdminState } from "./admin.svelte";
  import { pageFromPath } from "./nav";
  import AdminConnect from "./AdminConnect.svelte";
  import AdminShell from "./AdminShell.svelte";
  import AdminPrompt from "./AdminPrompt.svelte";
  import AdminNotices from "./AdminNotices.svelte";

  const admin = new AdminState(location.origin);
  provideSite({ page: admin.site, updates: admin.updates });

  onMount(() => {
    void admin.boot(location.pathname);
    const pop = () => {
      const p = pageFromPath(location.pathname);
      if (p && p !== admin.page) admin.go(p, true);
    };
    addEventListener("popstate", pop);
    return () => {
      removeEventListener("popstate", pop);
      admin.stop();
    };
  });
</script>

{#if admin.phase === "ready"}
  <AdminShell {admin} />
{:else}
  <AdminConnect {admin} />
{/if}
<AdminNotices {admin} />
{#if admin.prompt}{#key admin.prompt}<AdminPrompt {admin} />{/key}{/if}
{#if admin.site.ask}<UnlockDialog ask={admin.site.ask} onreply={(v) => admin.site.reply(v)} />{/if}
