<script lang="ts">
  // The Services tab's questions: before a service is turned off or restarted (who uses it, then
  // what stops; Cancel is the default), and the site's admin password.
  import type { ServicesState } from "../services.svelte";

  let { sv }: { sv: ServicesState } = $props();
  let password = $state("");
  const focus = (n: HTMLElement) => queueMicrotask(() => n.focus());

  function submit(e: SubmitEvent) {
    e.preventDefault();
    const p = password;
    password = "";
    if (p) sv.give(p);
  }
  function cancel() {
    password = "";
    if (sv.question) sv.reply(false);
    else sv.give(null);
  }
  function keydown(e: KeyboardEvent) {
    if (e.key === "Escape" && (sv.question || sv.asking)) cancel();
  }
</script>

<svelte:window onkeydown={keydown} />

{#if sv.question}
  {@const q = sv.question}
  {#key q}
    <div class="scrim">
      <div role="alertdialog" aria-modal="true" aria-labelledby="svc-t" aria-describedby="svc-w" class="dialog" class:calm={q.step === "free"} data-testid="service-question" data-step={q.step}>
        <h2 id="svc-t">{q.title}</h2>
        <p id="svc-w" class={q.step === "last" ? "warn" : "p"}>{q.text}</p>
        {#if q.uses.length}
          <ul>
            {#each q.uses as u, i (i)}<li>{u}</li>{/each}
          </ul>
        {/if}
        <div class="row" style="justify-content:flex-end">
          <button type="button" class="btn" data-act="service-cancel" {@attach focus} onclick={cancel}>Cancel</button>
          <button type="button" class="btn danger" data-act="service-yes" onclick={() => sv.reply(true)}>{q.confirm}</button>
        </div>
      </div>
    </div>
  {/key}
{:else if sv.asking}
  <div class="scrim">
    <div role="dialog" aria-modal="true" aria-labelledby="svc-pt" class="dialog calm" data-testid="service-password">
      <h2 id="svc-pt">The site's admin password</h2>
      <p class="p">Changing a service needs it. It isn't saved: this window forgets it when you leave this tab.</p>
      <form id="svc-form" onsubmit={submit}>
        <label class="lab">Admin password<input type="password" class="field" autocomplete="off" bind:value={password} {@attach focus} /></label>
      </form>
      {#if sv.asking.error}<p class="wrong" role="alert">{sv.asking.error}</p>{/if}
      <div class="row" style="justify-content:flex-end">
        <button type="button" class="btn" data-act="service-cancel" onclick={cancel}>Cancel</button>
        <button type="submit" form="svc-form" class="btn pri" data-act="service-password-ok" disabled={!password}>Continue</button>
      </div>
    </div>
  </div>
{/if}

<style>
  ul {
    margin: 0;
    padding: 9px 12px 9px 28px;
    border-radius: 8px;
    background: var(--warn-bg);
    border: 1px solid var(--warn-line);
    line-height: 1.6;
    overflow-wrap: anywhere;
  }
  .wrong {
    margin: 0;
    color: var(--bad-text);
  }
</style>
