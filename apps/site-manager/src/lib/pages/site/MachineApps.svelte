<script lang="ts">
  // One machine's programs under Devices, by its Vesper Launcher's last report: each with its
  // state, version, what its last update did, Update and Roll back; on a Vesper server's own line
  // Services, which opens the switches of its parts under it; the machine's numbers; and
  // "Add app…", which queues an install of a program it can run. The Launcher picks a queued
  // action up with its next report (within 30 s), checks the package's signature itself and
  // rolls back by itself if the new version doesn't come up healthy. Failed updates and installs are
  // under the machine's Problems (`MachineProblems`), not here too.
  import type { LauncherEntry, LauncherProduct } from "$protocol";
  import { Button, StatusDot } from "@vesper/ui";
  import { useSite } from "../../site/host";
  import { formatWhen } from "./logic";
  import ServicesPanel from "./ServicesPanel.svelte";
  import { SERVER_PRODUCT } from "./machines";
  import { addVersion, canAct, healthLine, outcomeText, pendingFor, platformLabel, queuedAdds, roleLabel, sourcesText, stateLabel, stateTone, updateFor, waitingText } from "@vesper/client/site";

  let {
    entry: e,
    canAdmin,
    services = null,
    servicesOpen = $bindable(false),
  }: {
    entry: LauncherEntry;
    canAdmin: boolean;
    /** The Vesper server this machine is in the site (`ServicesPanel`'s); null: none. */
    services?: { fingerprint: string | null; name: string } | null;
    servicesOpen?: boolean;
  } = $props();
  const { updates: updatesPage } = useSite();
  /** The Launcher is one of the programs listed: its version is there. */
  let listsLauncher = $derived(e.report.products.some((p) => p.product === "vesper-launcher"));

  function update(e: LauncherEntry, p: LauncherProduct, version: string) {
    void updatesPage.queue(e.report.machineId, { type: "update", product: p.product, version });
  }
  function rollback(e: LauncherEntry, p: LauncherProduct) {
    void updatesPage.queue(e.report.machineId, { type: "rollback", product: p.product });
  }
</script>

<div class="part" data-testid="machine-apps">
  <div class="line">
    <span class="st-meta">{#if !listsLauncher}Launcher {e.report.launcherVersion}{" · "}{/if}<span data-testid="updates-health">{healthLine(e.report.health)}</span></span>
    <span class="st-grow"></span>
    {#if canAdmin}<Button size="sm" onclick={() => void updatesPage.openAdd(e.report.machineId)} disabled={!e.online} data-testid="updates-add-app">{updatesPage.addFor === e.report.machineId ? "Close" : "Add app…"}</Button>{/if}
  </div>
  {#each queuedAdds(e) as q (q)}<span class="st-meta avail">{q}</span>{/each}
  {#if updatesPage.addFor === e.report.machineId}
    <div class="add" data-testid="updates-catalogue">
      {#if updatesPage.catalogueProblem}
        <span class="st-meta bad">Couldn't read what can be added: {updatesPage.catalogueProblem}</span>
      {:else if updatesPage.catalogue === null}
        <span class="st-meta">Looking for apps…</span>
      {:else if updatesPage.catalogue.length === 0}
        <span class="st-meta">Nothing to add: {e.report.machineName} has every app it can run ({platformLabel(e.report.platform)}{e.report.roles.length ? `, ${e.report.roles.map(roleLabel).join(", ")}` : ""}).</span>
      {:else}
        <span class="st-meta">Apps {e.report.machineName} can run. Its Launcher installs the one you pick with its next report and checks its signature first.</span>
        <span class="cat">
          {#each updatesPage.catalogue as c (c.product)}
            {@const v = addVersion(c)}
            <span class="catrow">
              <span class="st-two">
                <span class="pname">{c.name}</span>
                <span class="st-meta">{v}{c.stable && c.beta ? ` · beta ${c.beta}` : !c.stable ? " (beta)" : ""} · from {sourcesText(c)}</span>
              </span>
              {#if v}<Button size="sm" variant="primary" onclick={() => void updatesPage.add(e.report.machineId, c.product, v)}>Add {c.name}</Button>{/if}
            </span>
          {/each}
        </span>
      {/if}
    </div>
  {/if}
  <table class="st">
    <tbody>
      {#each e.report.products as p (p.product)}
        {@const next = updateFor(e, p.product)}
        {@const queued = pendingFor(e, p.product)}
        {@const server = p.product === SERVER_PRODUCT ? services : null}
        <tr class="product" data-testid="updates-product">
          <td>
            <span class="st-two">
              <span class="pname">{p.name}</span>
              {#if p.lastUpdate && p.lastUpdate.result !== "failed"}
                <span class="st-meta" class:bad={p.lastUpdate.result !== "installed"} title={p.lastUpdate.message}>{outcomeText(p.lastUpdate)} · {formatWhen(p.lastUpdate.at)}</span>
              {/if}
              {#if waitingText(e, p)}<span class="st-meta" data-testid="updates-waiting">{waitingText(e, p)}</span>{/if}
              {#if p.restarts > 0}<span class="st-meta">Restarted {p.restarts}× after a crash</span>{/if}
            </span>
          </td>
          <td>
            {#if e.online}
              <StatusDot status={stateTone(p.state)} label={stateLabel(p.state)} pulse={p.state === "updating" || p.state === "rollingBack"} />
            {:else}
              <StatusDot status="off" label={`${stateLabel(p.state)} at the last report`} />
            {/if}
          </td>
          <td class="ver">
            <span class="st-two">
              <span>{p.version ?? "Not installed"}</span>
              {#if next}<span class="avail">Update available: {next}</span>{/if}
              {#if queued}<span class="st-meta">{queued}</span>{/if}
            </span>
          </td>
          <td class="actions">
            {#if next}
              <Button size="sm" variant="primary" onclick={() => update(e, p, next)} disabled={!canAct(e, p)}>Update to {next}</Button>
            {/if}
            {#if p.previous}
              <Button size="sm" onclick={() => rollback(e, p)} disabled={!canAct(e, p)}>Roll back to {p.previous}</Button>
            {/if}
            {#if server}<Button size="sm" onclick={() => (servicesOpen = !servicesOpen)} aria-expanded={servicesOpen}>Services</Button>{/if}
          </td>
        </tr>
        {#if server && servicesOpen}
          <tr><td colspan="4" class="services">{#key server.fingerprint}<ServicesPanel fingerprint={server.fingerprint} name={server.name} {canAdmin} />{/key}</td></tr>
        {/if}
      {/each}
    </tbody>
  </table>
</div>

<style>
  .part {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .line,
  .catrow {
    display: flex;
    align-items: center;
    gap: 12px;
  }
  .catrow {
    justify-content: space-between;
  }
  .cat {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin-top: 8px;
    max-width: 640px;
  }
  .add {
    padding: 10px 12px;
    border-radius: var(--r-card);
    border: 1px solid var(--line);
    background: var(--surface-app);
  }
  /* The server's services, set in under its line. */
  .part .services {
    padding: 4px 12px 12px 28px;
    background: var(--surface-app);
  }
  .pname {
    color: var(--text);
  }
  .ver {
    font-variant-numeric: tabular-nums;
  }
  .avail {
    color: var(--accent-link);
    font-size: var(--fs-sm);
  }
  .bad,
  /* (over the page's `.st-meta` colour) */
  span.st-meta.bad {
    color: var(--warn);
  }
</style>
