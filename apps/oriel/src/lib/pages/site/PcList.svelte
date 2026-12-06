<script lang="ts">
  // The site's PCs, one row each (README "Site access and pairing"): its name (Rename), its
  // apps' keys (Launcher, Oriel, "Oriel not installed yet"), its role (change), when it was
  // last seen, and Remove (the caller confirms: every key of it is revoked). A display-only PC
  // (no Oriel key) has no role to pick. Reusable: it gets
  // the rows and says what was asked; it reads no state of its own.
  import type { PcRole, SitePc } from "$protocol";
  import Check from "lucide-svelte/icons/check";
  import Clock from "lucide-svelte/icons/clock";
  import Minus from "lucide-svelte/icons/minus";
  import { Button } from "../../ui";
  import { ICON_STROKE } from "../../ui/types";
  import { PC_ROLE_NAME, displayOnly, lastSeenText, pcApps } from "./access";
  import { formatWhen } from "./logic";

  let {
    pcs,
    thisPc = null,
    canAdmin,
    now = Date.now(),
    onrename,
    onrole,
    onremove,
  }: {
    pcs: SitePc[];
    /** This PC's row id (`SiteSession.pc.id`). */
    thisPc?: string | null;
    /** This window may change PCs (its effective role is Admin). */
    canAdmin: boolean;
    now?: number;
    onrename: (pc: SitePc, name: string) => void;
    onrole: (pc: SitePc, role: PcRole) => void;
    onremove: (pc: SitePc) => void;
  } = $props();

  let renaming = $state<string | null>(null);
  let draft = $state("");
  function startRename(pc: SitePc) {
    renaming = pc.id;
    draft = pc.name;
  }
  function commit(pc: SitePc) {
    const n = draft.trim();
    renaming = null;
    if (n && n !== pc.name) onrename(pc, n);
  }
  function focus(node: HTMLInputElement) {
    queueMicrotask(() => node.select());
  }
</script>

<div class="st-table-wrap">
  <table class="st" data-testid="site-pcs">
    <thead><tr><th>PC</th><th>Apps</th><th>Role</th><th>Last seen</th><th aria-label="Actions"></th></tr></thead>
    <tbody>
      {#each pcs as pc (pc.id)}
        <tr data-testid="site-pc">
          <td>
            {#if renaming === pc.id}
              <input
                use:focus
                type="text"
                class="rename"
                maxlength={40}
                aria-label="PC name"
                bind:value={draft}
                onkeydown={(e) => {
                  if (e.key === "Enter") commit(pc);
                  if (e.key === "Escape") renaming = null;
                }}
                onblur={() => commit(pc)}
              />
            {:else}
              <span class="st-two">
                <span class="st-strong">{pc.name}{#if pc.id === thisPc}<span class="tag">This PC</span>{/if}{#if pc.setupHolder}<span class="tag setup">Sets up the site</span>{/if}</span>
                <span class="st-meta">Paired {formatWhen(pc.pairedAt, now)}{pc.via ? ` through ${pc.via}` : ""}</span>
              </span>
            {/if}
          </td>
          <td>
            <span class="apps">
              {#each pcApps(pc) as a (a.app)}
                <span class="app {a.state}">
                  {#if a.state === "ok"}<Check size={13} strokeWidth={ICON_STROKE} aria-hidden="true" />{:else if a.state === "waiting"}<Clock size={13} strokeWidth={ICON_STROKE} aria-hidden="true" />{:else}<Minus size={13} strokeWidth={ICON_STROKE} aria-hidden="true" />{/if}
                  {a.text}
                </span>
              {/each}
            </span>
          </td>
          <td>
            {#if displayOnly(pc)}
              <span class="st-meta" data-testid="pc-no-role">–</span>
            {:else}
              <select aria-label={`Role of ${pc.name}`} value={pc.role} disabled={!canAdmin} onchange={(e) => onrole(pc, e.currentTarget.value as PcRole)}>
                <option value="operator">{PC_ROLE_NAME.operator}</option>
                <option value="admin">{PC_ROLE_NAME.admin}</option>
              </select>
            {/if}
          </td>
          <td>{lastSeenText(pc, now)}</td>
          <td class="actions">
            {#if canAdmin}
              <Button size="sm" onclick={() => startRename(pc)}>Rename</Button>
              <Button size="sm" onclick={() => onremove(pc)}>Remove…</Button>
            {/if}
          </td>
        </tr>
      {:else}
        <tr><td colspan="5" class="st-empty">No PCs yet (or this server isn't the site's server: PCs are kept there).</td></tr>
      {/each}
    </tbody>
  </table>
</div>

<style>
  .tag {
    margin-left: 8px;
    padding: 1px 7px;
    border-radius: 9px;
    background: var(--accent-sel);
    color: var(--text-strong);
    font-size: var(--fs-xs);
    font-weight: 600;
  }
  .tag.setup {
    background: var(--surface-raised);
  }
  .apps {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 10px;
  }
  .app {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    white-space: nowrap;
  }
  .app.ok :global(svg) {
    color: var(--ok-text);
  }
  .app.waiting {
    color: var(--text-label);
  }
  .app.none {
    color: var(--text-meta);
  }
  .rename {
    width: 100%;
    max-width: 260px;
  }
</style>
