<script lang="ts">
  // Unlock admin (access `operatorPcs`: the site's admin password) or sign in (access `users`),
  // for this window only: asked when an admin action was refused with 403 (it runs again once
  // it worked), or from Vesper Site Manager's Security page. It only gets the question and answers it.
  import Button from "./Button.svelte";
  import Dialog from "./Dialog.svelte";
  import { ADMIN_PASSWORD_MIN, type SiteAnswer, type SiteAsk } from "@vesper/client/site";

  let { ask, onreply, onforgot }: { ask: SiteAsk; onreply: (v: SiteAnswer | null) => void; /** Opens the reset (Vesper Site Manager on the server's own PC). */ onforgot?: () => void } = $props();

  let user = $state("");
  let password = $state("");

  function submit(e: SubmitEvent) {
    e.preventDefault();
    if (ask.kind === "unlock") onreply({ password });
    else onreply({ user, password });
    password = "";
  }
  function focus(node: HTMLInputElement) {
    queueMicrotask(() => node.focus());
  }
</script>

<Dialog title={ask.kind === "unlock" ? "Unlock admin" : "Sign in to the site"} onclose={() => onreply(null)} width={400} escape>
  <form id="site-unlock" class="form" onsubmit={submit}>
    {#if ask.kind === "unlock"}
      <p>Type the site's admin password to unlock admin actions in this window. Other windows and PCs stay locked; this one locks again on Lock, or 30 minutes after its last admin action.</p>
      <label>Password<input use:focus type="password" autocomplete="off" bind:value={password} /></label>
      {#if onforgot}<p class="note">Forgot it? This PC runs the site's server: <button type="button" class="link" onclick={onforgot}>reset it here</button>.</p>
      {:else}<p class="note">Forgot it? Reset it in Vesper Site Manager on the server's own PC, or with <code>vesper-launcher admin-password reset</code> on a server without a desktop.</p>{/if}
    {:else}
      <p>Sign in as a site user, in this window only. What you may do follows your user's role.</p>
      <label>User<input use:focus type="text" autocomplete="username" bind:value={user} /></label>
      <label>Password<input type="password" autocomplete="current-password" bind:value={password} /></label>
    {/if}
    {#if ask.error}<span class="err" role="alert">{ask.error}</span>{/if}
  </form>
  {#snippet footer()}
    <Button onclick={() => onreply(null)}>Cancel</Button>
    <Button variant="primary" type="submit" form="site-unlock" disabled={ask.kind === "unlock" ? [...password].length < ADMIN_PASSWORD_MIN : !user || !password}>{ask.kind === "unlock" ? "Unlock" : "Sign in"}</Button>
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
  .note {
    color: var(--text-meta);
    font-size: var(--fs-sm);
  }
  label {
    display: grid;
    grid-template-columns: 80px 1fr;
    align-items: center;
    gap: 8px;
    color: var(--text-label);
  }
  .err {
    color: var(--danger-text);
  }
  .link {
    padding: 0;
    border: 0;
    background: none;
    color: var(--accent-text, var(--text));
    font: inherit;
    text-decoration: underline;
    cursor: pointer;
  }
  code {
    font-family: var(--mono);
  }
</style>
