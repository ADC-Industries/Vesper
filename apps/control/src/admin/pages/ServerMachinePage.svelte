<script lang="ts">
  // Maintenance ▸ Server machine: the site server's own machine as its Vesper Launcher reports
  // it (`GET /server-machine`): each product and service with its state and version, and
  // Restart / Update / Uninstall, then what can be installed (admins; each confirmed).
  // Uninstalling the Vesper server itself is only possible in a browser on that machine.
  import { Button, StatusDot } from "../../lib/ui";
  import { healthLine, platformLabel, productName, stateLabel, stateTone, outcomeText } from "../../lib/pages/site/updates";
  import type { AdminState } from "../admin.svelte";

  let { admin }: { admin: AdminState } = $props();
  let m = $derived(admin.machine);
  let st = $derived(m.status);
  let l = $derived(st?.launcher);
  let acts = $derived(m.actions());
  const actionsOf = (product: string) => acts.products.find((p) => p.product === product)?.actions ?? [];
</script>

<div class="st-head">
  <h1>Server machine</h1>
  {#if l}<span class="sub">{l.machineName} · {platformLabel(l.platform)} · Launcher {l.launcherVersion}</span>{/if}
</div>

{#if m.problem}
  <p class="st-problem">{m.problem}</p>
{:else if st && !st.reachable}
  <div class="st-card" data-testid="machine-unreachable">
    <span class="st-strong">The server machine's Vesper Launcher doesn't answer.</span>
    <span class="st-meta">{st.problem ?? "Is the Vesper Launcher running there?"} The server asks it over this machine's own network (127.0.0.1).</span>
  </div>
{:else if !st}
  <p class="st-empty">Reading…</p>
{/if}

{#if l}
  <span class="st-meta" data-testid="machine-health">{healthLine(l.health)}</span>
  <div class="st-table-wrap">
    <table class="st" data-testid="machine-products">
      <thead><tr><th>Product</th><th>State</th><th>Version</th><th aria-label="Actions"></th></tr></thead>
      <tbody>
        {#each l.products as p (p.product)}
          <tr data-testid="machine-product">
            <td>
              <span class="st-two">
                <span class="st-strong">{p.name || productName(p.product)}</span>
                <span class="st-meta st-mono">{p.product}{p.restarts ? ` · restarted ${p.restarts}×` : ""}</span>
              </span>
            </td>
            <td><StatusDot status={stateTone(p.state)} label={stateLabel(p.state)} /></td>
            <td>
              <span class="st-two">
                <span>{p.version ?? "–"}</span>
                {#if p.lastUpdate}<span class="st-meta">{outcomeText(p.lastUpdate)}</span>{/if}
              </span>
            </td>
            <td class="actions">
              {#each actionsOf(p.product) as a (a.action.type)}
                <Button
                  size="sm"
                  variant={a.danger ? "danger" : a.action.type === "update" ? "primary" : "secondary"}
                  disabled={!!a.disabled || m.busy === `${a.action.type}:${p.product}`}
                  title={a.disabled ?? undefined}
                  onclick={() => void m.run(a)}
                  data-testid="machine-{a.action.type}-{p.product}">{a.label}</Button
                >
              {/each}
              {#each actionsOf(p.product).filter((a) => a.disabled && a.action.type === "uninstall" && p.product === "vesper") as a (a.label)}
                <div class="st-meta why" data-testid="machine-uninstall-why">{a.disabled}</div>
              {/each}
            </td>
          </tr>
        {:else}
          <tr><td colspan="4" class="st-empty">Its Launcher manages no products yet.</td></tr>
        {/each}
      </tbody>
    </table>
  </div>

  {#if acts.installs.length}
    <h2 class="st-section">Can be installed</h2>
    <div class="st-card">
      {#each acts.installs as a (a.action.product)}
        <div class="st-row">
          <span class="st-grow">{a.label.replace(/^Install /, "")}</span>
          <Button size="sm" disabled={!!a.disabled} title={a.disabled ?? undefined} onclick={() => void m.run(a)}>Install</Button>
        </div>
      {/each}
    </div>
  {/if}
  <p class="st-note">Actions go to the Launcher on the server machine; installs and updates take a few minutes, and this list shows how they went. Other machines' updates are on the Updates page.</p>
{/if}

<style>
  .why {
    margin-top: 4px;
    max-width: 320px;
    margin-left: auto;
    white-space: normal;
    text-align: right;
  }
</style>
