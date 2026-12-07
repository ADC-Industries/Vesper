<script lang="ts">
  // What this window acts as on the site, and its session: Unlock admin / Lock (Operator PCs
  // + admin password), Sign in / Sign out (Full users). A session is one window: other windows
  // and PCs aren't unlocked or signed in with it. Reusable: it gets who this window is and says
  // what was asked.
  import type { SiteSession } from "$protocol";
  import LockOpen from "lucide-svelte/icons/lock-open";
  import Lock from "lucide-svelte/icons/lock";
  import { Button } from "@vesper/ui";
  import { windowLine } from "./access";

  let {
    you,
    onunlock,
    onlock,
  }: {
    you: SiteSession | null;
    onunlock: () => void;
    onlock: () => void;
  } = $props();

  let elevated = $derived(!!you && (you.unlocked || you.signedIn));
</script>

<section class="st-card" aria-labelledby="window-h" data-testid="site-window">
  <h2 id="window-h">This window</h2>
  {#if you}
    <div class="st-row">
      <span class:ok={elevated || you.role === "admin"}>{windowLine(you)}</span>
      <span class="st-grow"></span>
      {#if you.pc && you.access === "operatorPcs"}
        {#if you.unlocked}
          <Button size="sm" icon={Lock} onclick={onlock}>Lock</Button>
        {:else}
          <Button size="sm" variant="primary" icon={LockOpen} onclick={onunlock}>Unlock admin…</Button>
        {/if}
      {:else if you.pc && you.access === "users"}
        {#if you.signedIn}
          <Button size="sm" onclick={onlock}>Sign out</Button>
        {:else}
          <Button size="sm" variant="primary" onclick={onunlock}>Sign in…</Button>
        {/if}
      {/if}
    </div>
  {:else}
    <span class="st-empty">Reading…</span>
  {/if}
</section>

<style>
  .ok {
    color: var(--ok-text);
  }
</style>
