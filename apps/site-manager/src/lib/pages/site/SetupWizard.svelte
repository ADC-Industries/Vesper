<script lang="ts">
  // The setup wizard (site/setup.svelte.ts), shown on the Setup page. Two
  // steps: Library (its name; "Skip for now") and Access setup + admin
  // password (`POST /site/setup`). "Finish later" leaves it. A window that doesn't hold the
  // setup sees who does, and an admin may take it over. Reusable: everything comes as props.
  import type { SiteSession, SiteSetupState, SiteUser } from "$protocol";
  import { untrack } from "svelte";
  import { Button } from "@vesper/ui";
  import AccessSetupCard from "./AccessSetupCard.svelte";
  import { ADMIN_PASSWORD_MIN, setupView } from "@vesper/client/site";
  import { SetupWizard, canTakeOver, heldText, type SetupActions } from "../../site/setup.svelte";
  import "@vesper/ui/cards.css";

  let {
    setup,
    you,
    users = [],
    adminPasswordSet,
    siteName = "",
    collectionName = "",
    actions,
    ontakeover,
    onlater,
    ondone,
  }: {
    setup: SiteSetupState;
    you: SiteSession | null;
    users?: SiteUser[];
    /** The admin password is set already (null: unknown). */
    adminPasswordSet: boolean | null;
    siteName?: string;
    /** The library this server shows now (step 1's name to start from). */
    collectionName?: string;
    actions: SetupActions;
    ontakeover: () => void;
    /** "Finish later" (absent: not offered). */
    onlater?: () => void;
    ondone?: () => void;
  } = $props();

  const wiz = new SetupWizard(
    untrack(() => actions),
    untrack(() => collectionName),
  );
  let view = $derived(setupView(setup));
  let pwSet = $derived(!!adminPasswordSet);
  let problem = $derived(wiz.problem(pwSet));
  let needPassword = $derived(wiz.access === "operatorPcs" && !pwSet);

  async function finish() {
    if (await wiz.finish(pwSet)) ondone?.();
  }
</script>

{#if view === "held"}
  <section class="st-page st-card held" data-testid="setup-held" aria-labelledby="setup-held-h">
    <h2 id="setup-held-h">Setup</h2>
    <span>{heldText(setup)}</span>
    <span class="st-meta">Until it is finished, a PC that pairs with the server's rolling code becomes an Admin PC. If that PC went away, an admin can take the setup over here.</span>
    {#if canTakeOver(you?.role)}
      <div class="st-row"><Button size="sm" variant="primary" onclick={ontakeover}>Take over the setup</Button></div>
    {/if}
  </section>
{:else if view === "wizard" || wiz.done}
  <div class="st-page wizard" data-testid="setup-wizard">
    <header>
      <h1>Set up {siteName || "this site"}</h1>
      <ol class="steps" aria-label="Steps">
        <li class:cur={wiz.step === "library"} aria-current={wiz.step === "library" ? "step" : undefined}><span class="n">1</span> Library</li>
        <li class:cur={wiz.step === "access"} aria-current={wiz.step === "access" ? "step" : undefined}><span class="n">2</span> Who can do admin actions</li>
      </ol>
    </header>

    {#if wiz.done}
      <p class="ok" role="status" data-testid="setup-done">The site is set up. Everything here can be changed later in Security.</p>
    {:else if wiz.step === "library"}
      <section class="st-card" data-testid="setup-library" aria-labelledby="lib-h">
        <h2 id="lib-h">Your library</h2>
        <span class="st-meta">The songs, presentations, playlists and media every PC in the site shares.</span>
        <label class="name">Library name<input type="text" maxlength={60} bind:value={wiz.collectionName} aria-label="Library name" /></label>
        <span class="st-meta">Give it a name, for example the church's. It starts empty: fill it from Vesper Oriel.</span>
        <span class="st-meta" data-testid="setup-import-elsewhere">Coming from ProPresenter? Import its library in Vesper Oriel (File ▸ Import), on the PC that has it, once the setup is finished.</span>
      </section>
    {:else}
      <AccessSetupCard you={you} adminPasswordSet={adminPasswordSet} {users} value={wiz.access} withPassword onchoose={(a) => (wiz.access = a)} />
      <section class="st-card" data-testid="setup-password" aria-labelledby="setup-pw-h">
        <h2 id="setup-pw-h">Admin password</h2>
        <span class="st-meta">
          {#if needPassword}Operator PCs unlock admin with it, one window at a time: choose one now.{:else if pwSet}One is set already; type a new one only to change it.{:else}Optional with this setup: Operator PCs + admin password needs it later.{/if}
          At least {ADMIN_PASSWORD_MIN} characters. A forgotten one is reset in Vesper Site Manager on the server's own PC, or with <code>vesper-launcher admin-password reset</code> on a server without a desktop.
        </span>
        <div class="pw">
          <label>Password<input type="password" autocomplete="new-password" bind:value={wiz.password} aria-label="Admin password" /></label>
          <label>Again<input type="password" autocomplete="new-password" bind:value={wiz.again} aria-label="Admin password again" /></label>
        </div>
        {#if (wiz.password || wiz.again) && problem}<span class="st-meta">{problem}</span>{/if}
      </section>
    {/if}

    {#if wiz.error}<p class="st-problem" role="alert">{wiz.error}</p>{/if}

    <footer>
      {#if wiz.done}
        <span class="st-grow"></span>
        <Button variant="primary" onclick={() => ondone?.()}>Done</Button>
      {:else}
        {#if onlater}<Button onclick={onlater}>Finish later</Button>{/if}
        <span class="st-grow"></span>
        {#if wiz.step === "library"}
          <Button onclick={() => wiz.skipLibrary()} data-testid="setup-skip">Skip for now</Button>
          <Button variant="primary" disabled={wiz.busy || !wiz.collectionName.trim()} onclick={() => void wiz.continueLibrary()}>Continue</Button>
        {:else}
          <Button onclick={() => wiz.back()}>Back</Button>
          <Button variant="primary" disabled={wiz.busy || !!problem} onclick={finish}>{wiz.busy ? "Setting up…" : "Finish setup"}</Button>
        {/if}
      {/if}
    </footer>
  </div>
{/if}

<style>
  .wizard {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  header {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px 20px;
  }
  h1 {
    margin: 0;
    font-size: 18px;
  }
  .steps {
    display: flex;
    gap: 16px;
    margin: 0;
    padding: 0;
    list-style: none;
    color: var(--text-meta);
  }
  .steps li {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .steps li.cur {
    color: var(--text-strong);
    font-weight: 600;
  }
  .n {
    display: inline-grid;
    place-items: center;
    width: 20px;
    height: 20px;
    border-radius: 50%;
    background: var(--surface-raised);
    font-size: var(--fs-xs);
  }
  .cur .n {
    background: var(--accent);
    color: var(--text-strong);
  }
  .name,
  .pw label {
    display: grid;
    grid-template-columns: 120px minmax(0, 320px);
    align-items: center;
    gap: 8px;
    color: var(--text-label);
  }
  .name {
    margin-left: 24px;
  }
  .pw {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  footer {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .ok {
    margin: 0;
    color: var(--ok-text);
  }
  .held {
    max-width: 760px;
  }
  code {
    font-family: var(--mono);
  }
</style>
