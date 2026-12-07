<script lang="ts">
  // The right column's Stage tab: switch the theme a stage screen shows (click one; until the
  // next look change, the look sets it again), and the message to the performers (Show, Hide,
  // Flash, presets remembered in this browser). Stage themes are set per look and made and
  // edited on the Screens & Looks page (Looks, Theme row).
  import Monitor from "lucide-svelte/icons/monitor";
  import Plus from "lucide-svelte/icons/plus";
  import X from "lucide-svelte/icons/x";
  import { stageState } from "../../state/stage.svelte";
  import { shell } from "../../state/shell.svelte";
  import { useLive } from "../../live";
  import Button from "@vesper/ui/Button.svelte";
  import { BUILT_IN_LAYOUT, MAX_MESSAGE, addPreset, removePreset } from "../stage/stage";

  const live = useLive();
  const stageScreens = live.stageScreens;
  const stageMessage = live.stageMessage;

  let picked = $state<string | null>(null);
  let target = $derived($stageScreens.find((s) => s.screen === picked) ?? $stageScreens[0] ?? null);
  let layouts = $derived(stageState.stageLayoutDocs);
  let text = $state("");
  let flash = $state(false);

  async function send(t = text) {
    if (await stageState.stageMessage(t, flash)) text = t.trim();
  }
</script>

<div class="stage" data-testid="compact-stage">
  {#if target}
    <div class="row">
      {#if $stageScreens.length > 1}
        <label class="pick">
          <span>Theme on</span>
          <select value={target.screen} onchange={(e) => (picked = e.currentTarget.value)} aria-label="Stage screen">
            {#each $stageScreens as s (s.screen)}<option value={s.screen}>{s.name || "Stage"}</option>{/each}
          </select>
        </label>
      {:else}
        <span class="lbl"><Monitor size={13} />Theme on {target.name || "Stage"}</span>
      {/if}
    </div>
    <div class="layouts" role="group" aria-label="Stage themes">
      {#each layouts as l (l.id)}
        {@const on = target.layout === l.id}
        <button class="lay" class:on aria-pressed={on} onclick={() => stageState.setStageLayout(target.screen, l.id)} title="Show it now, until the next look change">
          <span class="lname">{l.name || "Theme"}</span>
          {#if on}<span class="cur">Showing</span>{/if}
        </button>
      {:else}
        <button class="lay on" aria-pressed="true" disabled>{BUILT_IN_LAYOUT} (built-in)</button>
      {/each}
    </div>
    <p class="none">A switch lasts until the next look change. <button class="link" onclick={() => shell.go("screens")}>Themes per look</button></p>
  {:else}
    <p class="none">No stage screens. <button class="link" onclick={() => shell.go("screens")}>Configure screens</button></p>
  {/if}

  <div class="msg">
    <span class="lbl">Message to the performers{#if $stageMessage}<span class="onair" title={$stageMessage.text}>ON STAGE{$stageMessage.flash ? " · FLASHED" : ""}</span>{/if}</span>
    <input
      type="text"
      bind:value={text}
      maxlength={MAX_MESSAGE}
      placeholder={$stageMessage?.text ?? "Message"}
      onkeydown={(e) => {
        e.stopPropagation();
        if (e.key === "Enter") void send();
      }}
      aria-label="Stage message"
      data-testid="compact-stage-message"
    />
    <div class="btns">
      <Button size="sm" variant="primary" disabled={!text.trim()} onclick={() => void send()} data-testid="stage-message-show">Show</Button>
      <Button size="sm" disabled={!$stageMessage} onclick={() => void stageState.stageMessageClear()} data-testid="stage-message-clear">Hide</Button>
      <label class="check"><input type="checkbox" bind:checked={flash} data-testid="stage-message-flash" />Flash</label>
    </div>
    <div class="presets" aria-label="Message presets">
      {#each stageState.stagePresets as p, i (`${i}:${p}`)}
        <span class="chip" class:live={$stageMessage?.text === p}>
          <button class="ctext" onclick={() => void send(p)} title="Show on the stage screens">{p}</button>
          <button class="cx" onclick={() => stageState.setStagePresets(removePreset(stageState.stagePresets, i))} aria-label={`Remove preset ${p}`}><X size={11} /></button>
        </span>
      {/each}
      <Button size="sm" variant="ghost" icon={Plus} onclick={() => stageState.setStagePresets(addPreset(stageState.stagePresets, text))} disabled={!text.trim()}>Save as preset</Button>
    </div>
  </div>
</div>

<style>
  .stage {
    padding: 10px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    align-items: stretch;
  }
  .lbl {
    display: flex;
    align-items: center;
    gap: 6px;
    color: var(--text-2);
    font-size: 12px;
  }
  .pick {
    display: flex;
    align-items: center;
    gap: 6px;
    color: var(--text-2);
    font-size: 12px;
  }
  .layouts {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .lay {
    display: flex;
    justify-content: space-between;
    align-items: center;
    padding: 8px 10px;
    border: 1px solid var(--line);
    border-radius: var(--r);
    background: var(--surface-raised);
    color: var(--text);
    font-size: 12px;
    text-align: left;
  }
  .lay:hover:not(:disabled) {
    background: var(--surface-overlay);
  }
  .lay.on {
    border-color: var(--accent-ring);
  }
  .cur {
    color: var(--text-meta);
  }
  .msg {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin-top: 4px;
  }
  .btns {
    display: flex;
    gap: 6px;
  }
  .check {
    display: flex;
    align-items: center;
    gap: 5px;
    color: var(--text-2);
    font-size: 12px;
  }
  .presets {
    display: flex;
    flex-wrap: wrap;
    gap: 5px;
    align-items: center;
  }
  .chip {
    display: inline-flex;
    align-items: center;
    max-width: 100%;
    border: 1px solid var(--line-strong);
    border-radius: var(--r-pill);
    background: var(--surface-raised);
    overflow: hidden;
  }
  .chip.live {
    border-color: var(--live);
  }
  .ctext {
    padding: 3px 3px 3px 9px;
    border: 0;
    background: none;
    color: var(--text);
    font-size: 12px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .cx {
    display: flex;
    padding: 3px 7px 3px 3px;
    border: 0;
    background: none;
    color: var(--text-label);
  }
  .cx:hover {
    color: var(--text);
  }
  .onair {
    margin-left: auto;
    padding: 0 5px;
    border-radius: 3px;
    background: var(--live);
    color: var(--live-ink);
    font-size: 10px;
    font-weight: 700;
  }
  .none {
    margin: 0;
    color: var(--text-label);
    font-size: 12px;
  }
  .link {
    padding: 0;
    border: 0;
    background: none;
    color: var(--accent-link);
    font-size: 12px;
  }
  .link:hover {
    color: var(--accent-link-hover);
    text-decoration: underline;
  }
</style>
