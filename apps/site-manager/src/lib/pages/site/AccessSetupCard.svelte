<script lang="ts">
  // Who may do the site's admin actions: the three access setups (Open, Operator PCs + admin
  // password, Full users) with plain explanations, what is missing before one can be chosen,
  // and after damaged site settings "Keep" the setup it started with. Reusable: it gets the
  // site's state and says what was chosen. The setup wizard uses it too (`value`, `withPassword`).
  import type { AccessSetup, SiteSession, SiteUser } from "$protocol";
  import { Button } from "@vesper/ui";
  import { ACCESS_SETUPS, accessName, setupSwitchProblem } from "./access";

  let {
    you,
    adminPasswordSet,
    users,
    damaged = false,
    value,
    withPassword = false,
    onchoose,
    onkeep = () => {},
  }: {
    you: SiteSession | null;
    /** The admin password is set (null: not known to this window). */
    adminPasswordSet: boolean | null;
    users: SiteUser[];
    /** The server started from damaged site settings. */
    damaged?: boolean;
    /** The setup chosen (absent: the site's own, `you.access`): the setup wizard's choice. */
    value?: AccessSetup;
    /** The admin password is set along with the choice (the setup wizard): Operator PCs isn't
     *  waiting for it. */
    withPassword?: boolean;
    onchoose: (a: AccessSetup) => void;
    onkeep?: () => void;
  } = $props();

  let canAdmin = $derived(you?.role === "admin");
  let chosen = $derived(value ?? you?.access);
  function missing(a: AccessSetup): string | null {
    if (a === chosen || adminPasswordSet === null) return null;
    return setupSwitchProblem(a, { adminPasswordSet: adminPasswordSet || withPassword, users });
  }
</script>

<section class="st-card" aria-labelledby="access-h" data-testid="site-access">
  <h2 id="access-h">Who can do admin actions</h2>
  <span class="st-meta">Approving and removing PCs and devices, pairing codes, restores, exports and these settings. Running the show never needs the admin password or a sign-in.</span>
  <div role="radiogroup" aria-labelledby="access-h" class="modes">
    {#each ACCESS_SETUPS as a (a.value)}
      {@const why = missing(a.value)}
      <label class="mode" class:off={!!why}>
        <input type="radio" name="site-access" value={a.value} checked={chosen === a.value} onchange={() => onchoose(a.value)} disabled={!you || !canAdmin || !!why} />
        <span class="st-two">
          <span class="st-strong">{a.name}</span>
          <span class="st-meta">{a.desc}</span>
          {#if why}<span class="why">{why}</span>{/if}
        </span>
      </label>
    {/each}
  </div>
  {#if you && !canAdmin}<span class="st-meta">Only an admin can change this.</span>{/if}
  {#if damaged && you}
    <div class="st-row" data-testid="site-keep-access">
      <span class="st-meta">The site settings were damaged, so the access was set to {accessName(you.access)} and paired PCs can only view. Choose a setup, or keep this one.</span>
      <Button size="sm" variant={canAdmin ? "primary" : undefined} onclick={onkeep}>Keep {accessName(you.access)}</Button>
    </div>
  {/if}
</section>

<style>
  .modes {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .mode {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    cursor: pointer;
  }
  .mode.off {
    cursor: default;
  }
  .mode input {
    margin-top: 3px;
    accent-color: var(--accent);
  }
  .st-two {
    max-width: 760px;
  }
  .why {
    color: var(--live);
    font-size: var(--fs-sm);
  }
</style>
