<script lang="ts">
  // The side panel of a display plugged into this server (Screens ▸ Displays): what drives it and
  // how it is doing, its name on it for a few seconds, a test pattern on its screen, and the way
  // to where it is set up (the Screens tab: those changes wait there for Apply).
  import { Button, StatusDot } from "@vesper/ui";
  import { ApiRequestError, errorText } from "@vesper/client";
  import { session } from "../../state/session.svelte";
  import { screensState } from "../../state/screens.svelte";
  import { ownPlace, ownScreens, ownStatus, type OwnTile } from "./displayGrid";
  import PanelHead from "./PanelHead.svelte";

  let { tile, identifying, onpattern, onclose }: { tile: OwnTile; identifying: boolean; onpattern: (screens: string[], on: boolean) => void; onclose: () => void } = $props();

  let s = $derived(ownStatus(tile));
  let screens = $derived(ownScreens([tile]));
  let pattern = $derived(tile.outputs.some((o) => o.testPattern));

  /** A display in use shows its screen's name (on every screen, as the server does it); a free
   * one its own. */
  async function identify() {
    if (tile.outputs.length) return void session.run({ type: "identifyScreens", enabled: !identifying });
    try {
      await session.conn?.rest.identifyDisplay(tile.display.id);
    } catch (e) {
      session.conn?.pushNotice(e instanceof ApiRequestError ? "warning" : "error", `Couldn't identify the display: ${errorText(e)}`, "display:identify");
    }
  }
</script>

<PanelHead title={tile.name} place={ownPlace(tile)} {onclose} />
<div class="st-row">
  <StatusDot status={s.status} label={s.label} />
</div>
{#if s.title}<p class="st-problem">{s.title}</p>{/if}
<div class="st-row">
  <Button size="sm" onclick={identify} disabled={!tile.display.connected} title={tile.outputs.length ? "Shows every screen's name on this server's outputs for a minute" : "Shows this display's name on it for a few seconds"}>
    {tile.outputs.length && identifying ? "Stop identifying" : "Identify"}
  </Button>
  <Button size="sm" onclick={() => onpattern(screens, !pattern)} disabled={!screens.length} title="On its screen, and so on that screen's other outputs too">{pattern ? "Test pattern off" : "Test pattern"}</Button>
</div>

{#each tile.outputs as o (o.id)}
  <div class="st-card" data-testid="own-output">
    <div class="st-two">
      <span class="st-strong">{o.screenName}{o.part != null ? ` · part ${o.part + 1}` : ""}</span>
      <span class="st-meta">Output {o.name}{o.state ? ` · ${o.state.width}×${o.state.height}` : ""}</span>
    </div>
    <div class="st-row"><Button size="sm" onclick={() => screensState.openScreen?.(o.screen)} data-testid="own-set-up">Set up in Screens</Button></div>
  </div>
{:else}
  <p class="st-note">No screen uses this display. To use it, pick a screen on the Screens tab, add an output and choose this display for it.</p>
  <div class="st-row"><Button size="sm" onclick={() => (screensState.tab = "screens")}>Go to Screens</Button></div>
{/each}
<p class="st-note">What it shows, its mode, colour and corners are set on the Screens tab, and go live when you press Apply there.</p>
