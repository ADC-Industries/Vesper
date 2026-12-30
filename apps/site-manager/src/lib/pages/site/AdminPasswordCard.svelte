<script lang="ts">
  // The site's admin password (what Operator PCs unlock admin with): set it, or change it
  // (the current one is needed once one is set). A forgotten one is reset only on the server's
  // own PC (`onreset`). Reusable: `onsave` does the request and answers true, or what went wrong.
  import { Button } from "@vesper/ui";
  import { ADMIN_PASSWORD_MIN } from "@vesper/client/site";
  import { adminPasswordProblem } from "./access";

  let {
    isSet,
    canAdmin,
    onreset,
    onsave,
  }: {
    /** One is set (null: not known to this window). */
    isSet: boolean | null;
    canAdmin: boolean;
    /** Opens the reset (only on the server's own PC). */
    onreset?: () => void;
    onsave: (current: string | null, password: string) => Promise<true | string>;
  } = $props();

  let open = $state(false);
  let form = $state({ current: "", password: "", again: "" });
  let error = $state<string | null>(null);
  let saved = $state(false);
  let busy = $state(false);
  let problem = $derived(adminPasswordProblem(form, !!isSet));

  async function save(e: SubmitEvent) {
    e.preventDefault();
    if (problem || busy) return;
    busy = true;
    const r = await onsave(isSet ? form.current : null, form.password);
    busy = false;
    if (r === true) {
      open = false;
      saved = true;
      form = { current: "", password: "", again: "" };
      error = null;
    } else error = r;
  }
</script>

<section class="st-card" aria-labelledby="pw-h" data-testid="admin-password">
  <h2 id="pw-h">Admin password</h2>
  <span class="st-meta">
    {#if isSet === null}Only an admin can see whether it is set.{:else if isSet}Set. Operator PCs unlock admin with it, one window at a time.{:else}Not set yet. The Operator PCs setup needs it.{/if}
    It is stored only as a hash and never shown. {#if !onreset}A forgotten one is reset in Vesper Site Manager on the server's own PC, or with <code>vesper-launcher admin-password reset</code> on a server without a desktop.{/if}
  </span>
  {#if saved && !open}<span class="ok" role="status">The admin password was saved. Other PCs unlocked with the old one are locked again.</span>{/if}
  {#if open}
    <form class="pw" onsubmit={save}>
      {#if isSet}
        <label>Current<input type="password" autocomplete="current-password" bind:value={form.current} /></label>
      {/if}
      <label>New password<input type="password" autocomplete="new-password" placeholder={`${ADMIN_PASSWORD_MIN}+ characters`} bind:value={form.password} /></label>
      <label>Again<input type="password" autocomplete="new-password" bind:value={form.again} /></label>
      {#if error}<span class="err" role="alert">{error}</span>{:else if form.password && problem}<span class="st-meta">{problem}</span>{/if}
      <div class="st-row">
        <Button size="sm" onclick={() => ((open = false), (error = null))}>Cancel</Button>
        <Button size="sm" variant="primary" type="submit" disabled={!!problem || busy}>{isSet ? "Change password" : "Set password"}</Button>
      </div>
    </form>
  {:else if (canAdmin && isSet !== null) || onreset}
    <div class="st-row">
      {#if canAdmin && isSet !== null}<Button size="sm" onclick={() => ((open = true), (saved = false))}>{isSet ? "Change admin password…" : "Set admin password…"}</Button>{/if}
      {#if onreset && isSet !== false}<Button size="sm" onclick={onreset}>Forgot it? Reset…</Button>{/if}
    </div>
  {/if}
</section>

<style>
  .pw {
    display: flex;
    flex-direction: column;
    gap: 8px;
    max-width: 440px;
  }
  label {
    display: grid;
    grid-template-columns: 120px 1fr;
    align-items: center;
    gap: 8px;
    color: var(--text-label);
  }
  .ok {
    color: var(--ok-text);
  }
  code {
    font-family: var(--mono);
    font-size: 0.95em;
  }
  .err {
    color: var(--danger-text);
  }
</style>
