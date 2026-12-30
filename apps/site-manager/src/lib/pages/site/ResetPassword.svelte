<script lang="ts">
  // "Reset the admin password": a new one without the old, on the server's own PC only
  // (`PasswordReset`). Opened from Security and from the unlock question's "Forgot it?".
  import { Button, Dialog } from "@vesper/ui";
  import { ADMIN_PASSWORD_MIN } from "@vesper/client/site";
  import type { PasswordReset } from "../../site/passwordReset.svelte";
  import { adminPasswordProblem } from "./access";

  let { reset }: { reset: PasswordReset } = $props();
  let form = $state({ current: "", password: "", again: "" });
  let error = $state<string | null>(null);
  let busy = $state(false);
  let problem = $derived(adminPasswordProblem(form, false));

  async function save(e: SubmitEvent) {
    e.preventDefault();
    if (problem || busy) return;
    busy = true;
    const r = await reset.reset(form.password);
    busy = false;
    if (r !== true) error = r;
  }
  function focus(node: HTMLInputElement) {
    queueMicrotask(() => node.focus());
  }
</script>

<Dialog title="Reset the admin password" onclose={() => (reset.open = false)} width={420} escape>
  <form id="site-reset" class="form" onsubmit={save}>
    <p>This PC runs the site's server, so it can set a new password without the old one. Everyone who unlocked admin with the old one is locked again.</p>
    <label>New password<input use:focus type="password" autocomplete="new-password" placeholder={`${ADMIN_PASSWORD_MIN}+ characters`} bind:value={form.password} /></label>
    <label>Again<input type="password" autocomplete="new-password" bind:value={form.again} /></label>
    {#if error}<span class="err" role="alert">{error}</span>{:else if form.password && form.again && problem}<span class="note">{problem}</span>{/if}
  </form>
  {#snippet footer()}
    <Button onclick={() => (reset.open = false)}>Cancel</Button>
    <Button variant="primary" type="submit" form="site-reset" disabled={!!problem || busy}>{busy ? "Resetting…" : "Reset password"}</Button>
  {/snippet}
</Dialog>

<style>
  .form {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  p {
    margin: 0;
    color: var(--text-2);
    line-height: 1.5;
  }
  label {
    display: grid;
    grid-template-columns: 110px 1fr;
    align-items: center;
    gap: 8px;
    color: var(--text-label);
  }
  .note {
    color: var(--text-meta);
    font-size: var(--fs-sm);
  }
  .err {
    color: var(--danger-text);
  }
</style>
