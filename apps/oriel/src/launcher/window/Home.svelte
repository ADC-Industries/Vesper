<script lang="ts">
  // Home: every app as a tile with one button (Install, Open, Running), what is wrong or waits
  // for someone (`Alerts`), the one line about updates, Vesper Camera, and the programs in the background.
  import AppIcon from "../AppIcon.svelte";
  import { home, INSTALL_ASK, updateLine, type HomeItem } from "../home";
  import type { LauncherState } from "../state.svelte";
  import Alerts from "./Alerts.svelte";
  import CameraCard from "./CameraCard.svelte";

  let { st }: { st: LauncherState } = $props();
  let ov = $derived(st.ov!);
  let h = $derived(home(ov, st.machine, { inTray: st.inTray, openApps: st.openApps, busy: st.cardUi }));
  let upd = $derived(updateLine(ov));
  let askNow = $derived([...h.apps, ...h.background].find((i) => i.act === "installNow" && st.cardUi[i.product]?.asking));
  let asking = $state(false);
  let undone = $derived(ov.status.products.filter((p) => p.lastUpdate && p.lastUpdate.result !== "installed" && !st.cardUi[p.product]?.dismissed));

  function act(i: HomeItem) {
    if (i.act === "open") st.openApp(i.product);
    else if (i.act === "start") void st.act(() => st.startStop(i.product, "start"));
    else if (i.act === "installNow") void st.act(() => st.installNow(i.product));
    else if (i.act === "install") void st.act(() => st.installHere(i.key));
  }
</script>

{#snippet button(i: HomeItem)}
  <button type="button" class="go {i.look}" data-act="home" data-key={i.key} disabled={!i.act && i.look === "plain"} aria-disabled={!i.act} title={i.look === "running" && i.act ? `Bring ${i.name} to the front` : undefined} onclick={() => act(i)}>
    {#if i.percent !== null}<span class="fill" style="width:{i.percent}%"></span>{/if}
    {#if i.look === "running"}<span class="dot ok" aria-hidden="true"></span>{/if}<span class="w">{i.button}</span><span class="sr">{" "}{i.name}</span>
  </button>
{/snippet}

<Alerts {st} />

{#if h.apps.length}
  <div class="tiles" data-testid="home-apps">
    {#each h.apps as i (i.key)}
      <section class="app" class:no={!i.installed && i.look !== "work"} aria-label={i.name}>
        <AppIcon product={i.product} />
        <strong>{i.name}</strong>
        <span class="what" class:bad={!!i.problem} title={i.later || i.problem || undefined}>{i.problem || i.what}</span>
        {@render button(i)}
      </section>
    {/each}
  </div>
{/if}

{#if askNow}
  <div class="upd" role="group" aria-label="Install {askNow.name} now?" data-testid="home-install-ask">
    <span class="grow">Install {askNow.name} now? {INSTALL_ASK}</span>
    <button type="button" class="btn sm" data-act="install-now-no" onclick={() => (st.cardUi[askNow.product] = {})}>Not now</button>
    <button type="button" class="btn pri sm" data-act="install-now-yes" onclick={() => void st.act(() => st.installNow(askNow.product, true))}>Install now</button>
  </div>
{/if}
{#if upd}
  <div class="upd" data-testid="home-updates">
    <span class="grow">{asking ? upd.ask : upd.text}{upd.local ? "" : ". An admin starts it in Vesper Site Manager."}</span>
    {#if asking}
      <button type="button" class="btn sm" onclick={() => (asking = false)}>Not now</button>
      <button type="button" class="btn pri sm" data-act="update-all" onclick={() => ((asking = false), void st.act(() => st.updateAll()))}>Update now</button>
    {:else if upd.local}
      <button type="button" class="btn pri sm" data-act="home-update" onclick={() => (asking = true)}>Update</button>
    {/if}
  </div>
{/if}
{#each undone as p (p.product)}
  <div class="upd warn" role="alert">
    <span class="grow">{p.name}'s update didn't work, so nothing changed.</span>
    <button type="button" class="btn sm" onclick={() => void st.act(() => st.openTab("products"))}>Details</button>
    <button type="button" class="btn sm" onclick={() => (st.cardUi[p.product] = { ...st.cardUi[p.product], dismissed: true })}>OK</button>
  </div>
{/each}

<!-- (Nobody makes video calls on a box behind a TV.) -->
{#if st.machine?.role && st.machine.role !== "display"}<CameraCard {st} />{/if}

{#if h.background.length}
  <h2 class="bg">Runs in the background</h2>
  {#each h.background as i (i.key)}
    <section class="row-item" class:crashed={i.problem && i.installed} aria-label={i.name}>
      <AppIcon product={i.product} size={34} />
      <span class="txt"><strong>{i.name}</strong><span class="what" class:bad={!!i.problem && i.installed}>{i.problem || i.what}</span></span>
      {@render button(i)}
    </section>
  {/each}
{/if}

<style>
  .tiles {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(160px, 1fr));
    gap: 14px;
  }
  .app {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 3px;
    min-height: 226px;
    padding: 20px 14px 14px;
    border-radius: 14px;
    background: var(--panel);
    border: 1px solid var(--line);
    text-align: center;
  }
  .app strong {
    margin-top: 11px;
    font-size: 15px;
  }
  .what {
    color: var(--label);
    font-size: 12.5px;
    line-height: 1.35;
    display: -webkit-box;
    line-clamp: 2;
    -webkit-line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }
  .what.bad {
    color: var(--bad-text);
  }
  .no :global(.app-icon) {
    filter: grayscale(1);
    opacity: 0.5;
  }
  .no strong {
    color: var(--text-2);
  }
  .go {
    position: relative;
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 7px;
    width: 100%;
    height: 34px;
    margin-top: auto;
    overflow: hidden;
    border-radius: 8px;
    border: 1px solid var(--line-2);
    background: var(--raised);
    font-weight: 600;
    cursor: pointer;
  }
  .go[aria-disabled="true"] {
    cursor: default;
  }
  .go.plain:not(:disabled):hover {
    background: var(--overlay);
  }
  .go.primary {
    background: var(--accent);
    border-color: var(--accent);
    color: #fff;
  }
  .go.primary:hover {
    background: var(--accent-hover);
  }
  .go.running {
    background: var(--ok-bg);
    border-color: var(--ok-line);
    color: var(--ok-text);
  }
  .go .fill {
    position: absolute;
    inset: 0 auto 0 0;
    background: var(--sel-2);
  }
  .go .w {
    position: relative;
  }
  .upd {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 9px 12px 9px 14px;
    border-radius: 10px;
    background: var(--sel);
    border: 1px solid var(--info-line);
  }
  .upd.warn {
    background: var(--warn-bg);
    border-color: var(--warn-line);
  }
  .bg {
    margin: 6px 0 -2px;
    font-size: 12.5px;
    font-weight: 600;
    color: var(--label);
  }
  .row-item {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 9px 12px;
    border-radius: 10px;
    background: var(--panel);
    border: 1px solid var(--line);
  }
  .row-item.crashed {
    background: var(--bad-bg);
    border-color: var(--bad-line);
  }
  .row-item .txt {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .row-item .go {
    flex: none;
    width: 112px;
    height: 30px;
    margin: 0;
  }
</style>
