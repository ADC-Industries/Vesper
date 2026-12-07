<script lang="ts">
  // Settings ▸ General ▸ This server: whether the connected server runs the startup macros
  // (those set to run when the server starts). Macros are the site's, on every server of it;
  // this switch is the server's own and off by default. Changing it takes an admin.
  import type { StartupMacros } from "$protocol";
  import { Switch } from "@vesper/ui";
  import { session } from "../../state/session.svelte";

  let setting = $state.raw<StartupMacros | null>(null);
  let busy = $state(false);
  let error = $state<string | null>(null);

  async function load() {
    const conn = session.conn;
    if (!conn) return;
    try {
      setting = await conn.rest.startupMacros();
      error = null;
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    }
  }
  void load();

  async function save(runHere: boolean) {
    const conn = session.conn;
    if (!conn) return;
    busy = true;
    error = null;
    try {
      setting = await conn.rest.saveStartupMacros({ runHere });
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    } finally {
      busy = false;
    }
  }
</script>

<div class="row">
  <span>Run startup macros on this server</span>
  <Switch
    label="Run startup macros on this server"
    checked={setting?.runHere ?? false}
    disabled={!setting || busy}
    onchange={(on) => save(on)}
    data-testid="startup-macros-switch"
  />
</div>
{#if error}<span class="err" role="alert">{error}</span>{/if}
<span class="meta">
  Macros set to run when the server starts are shared by every server of the site; only the servers this is switched on for run them. It applies at the
  server's next start.
</span>

<style>
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 12px;
  }
  .row > span:first-child {
    min-width: 164px;
    color: var(--text-label);
  }
  .meta {
    color: var(--text-meta);
    line-height: 1.45;
  }
  .err {
    color: var(--danger-text);
  }
</style>
