<script lang="ts">
  // Mute groups, the engineer's headphones and talkback (CantorConsoleB's middle column):
  // the eight mute groups; Phones: solo heard before (PFL) or after (AFL) the fader, the
  // headphone bus's level and meter, and this computer's headphones (Config); Talk: to the
  // wedges, the in-ears or the room, held to talk. This computer's sound goes through
  // `pcAudioPort` (see pcAudioPort.svelte.ts); while the headphones play, a small status under
  // Config says how ("IDN media" or "web audio", why in its tooltip).
  import Popover from "@vesper/ui/Popover.svelte";
  import Switch from "@vesper/ui/Switch.svelte";
  import type { BusView, MuteGroupView } from "./desk";
  import { dbText } from "./law";
  import Fader from "./Fader.svelte";
  import { TALK_TARGETS, pcAudioPort, type TalkTarget } from "./pcAudioPort.svelte";

  let {
    muteGroups,
    headphones,
    soloAfl,
    readOnly = false,
    onmutegroup,
    onphones,
    onsoloafl,
  }: {
    muteGroups: MuteGroupView[];
    headphones: BusView;
    soloAfl: boolean;
    readOnly?: boolean;
    onmutegroup: (g: MuteGroupView) => void;
    onphones: (db: number) => void;
    onsoloafl: (afl: boolean) => void;
  } = $props();

  let talkTo = $state<TalkTarget>("wedges");
  let cfgOpen = $state(false);
  const phones = pcAudioPort.phones;
  const talk = pcAudioPort.talk;
  let phonesMeters = $derived(headphones.meter ? [`out:${headphones.meter[0]}`, `out:${headphones.meter[1]}`] : []);

  function press(e: PointerEvent) {
    if (e.button > 0) return;
    e.preventDefault();
    (e.currentTarget as HTMLElement).setPointerCapture?.(e.pointerId);
    talk.press(talkTo);
  }
  function release() {
    if (talk.talking) talk.release();
  }
  function key(e: KeyboardEvent) {
    // Space or Enter held on the focused button talks too.
    if ((e.key === " " || e.key === "Enter") && !e.repeat) {
      e.preventDefault();
      if (e.type === "keydown") talk.press(talkTo);
      else release();
    }
  }
</script>

<aside class="tools" aria-label="Mute groups, headphones and talk">
  <div class="box mg">
    <h2 class="h">Mute groups</h2>
    <div class="grid">
      {#each muteGroups as g (g.index)}
        <button type="button" class="mgb" class:on={g.on} aria-pressed={g.on} disabled={readOnly} title={`${g.on ? "Unmute" : "Mute"} ${g.name}`} onclick={() => onmutegroup(g)} data-testid={`mute-group-${g.index}`}>{g.name}</button>
      {/each}
    </div>
  </div>
  <div class="cols">
    <div class="box phones">
      <h2 class="h">Phones</h2>
      <div class="radios" role="radiogroup" aria-label="Solo listens">
        <button type="button" role="radio" class="pfl" class:on={!soloAfl} aria-checked={!soloAfl} title="Solo listens before the fader (PFL)" disabled={readOnly} onclick={() => soloAfl && onsoloafl(false)}>PFL</button>
        <button type="button" role="radio" class="pfl" class:on={soloAfl} aria-checked={soloAfl} title="Solo listens after the fader (AFL)" disabled={readOnly} onclick={() => !soloAfl && onsoloafl(true)}>AFL</button>
      </div>
      <Fader db={headphones.fader} label="Headphone level" meters={phonesMeters} disabled={readOnly} onchange={onphones} />
      <span class="db">{dbText(headphones.fader)}</span>
      <div class="anchor">
        <button type="button" class="cfg" class:open={cfgOpen} class:live={phones.on} aria-haspopup="dialog" aria-expanded={cfgOpen} title="Your headphones on this computer" onclick={() => (cfgOpen = !cfgOpen)} data-testid="phones-config">
          {phones.on ? "On" : "Config"}
        </button>
        {#if phones.mode}
          <span class="mode" class:idn={phones.mode === "idn"} title={phones.why} data-testid="phones-mode">{phones.mode === "idn" ? "IDN media" : "web audio"}</span>
        {/if}
        {#if cfgOpen}
          <Popover onclose={() => (cfgOpen = false)} side="above" align="left" width={290} label="Phones on this computer">
            <div class="pop">
              <h3 class="h">Phones on this computer</h3>
              <p>What you solo, else the main mix, played on this computer's sound output: plug your headphones in here.</p>
              <Switch label="Hear the desk's headphones here" showLabel checked={phones.on} onchange={(on) => (on ? phones.start() : phones.stop())} />
              {#if phones.problem}<p class="note">{phones.problem}</p>{:else if phones.on && !phones.live}<p class="note">Connecting…</p>{/if}
              {#if phones.mode}<p class="why" data-testid="phones-why"><b>{phones.mode === "idn" ? "IDN media" : "Web audio"}.</b> {phones.why}</p>{/if}
            </div>
          </Popover>
        {/if}
      </div>
    </div>
    <div class="box talk">
      <h2 class="h">Talk</h2>
      <div class="radios" role="radiogroup" aria-label="Talk to">
        {#each TALK_TARGETS as t (t.id)}
          <button type="button" role="radio" class="to" class:on={talkTo === t.id} aria-checked={talkTo === t.id} title={t.title} onclick={() => (talkTo = t.id)}>{t.label}</button>
        {/each}
      </div>
      <div class="spacer"></div>
      {#if talk.problem}<p class="note small" data-testid="talk-problem">{talk.problem}</p>{/if}
      <button
        type="button"
        class="hold"
        class:on={talk.talking}
        aria-pressed={talk.talking}
        title={talk.problem ?? `Hold to talk to the ${TALK_TARGETS.find((t) => t.id === talkTo)?.label.toLowerCase()}`}
        onpointerdown={press}
        onpointerup={release}
        onpointercancel={release}
        onlostpointercapture={release}
        onkeydown={key}
        onkeyup={key}
        onblur={release}
        data-testid="talk"
      >{talk.talking ? "Talking" : "Hold to talk"}</button>
    </div>
  </div>
</aside>

<style>
  .tools {
    flex: none;
    width: 161px;
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 4px 10px 10px;
    background: #15161a;
    border-left: 1px solid var(--line);
    /* No scrolling here: the phones' popover opens over the columns beside it. */
    overflow: visible;
    position: relative;
    z-index: 2;
    /* Its own height decides how tight it is (see the end). */
    container-type: size;
  }
  .h {
    margin: 0;
    font-size: 11px;
    font-weight: 600;
    letter-spacing: 0.04em;
    text-transform: uppercase;
    color: var(--text-label);
    text-align: center;
  }
  .box {
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 6px 3px 8px;
    border-radius: 6px;
    background: var(--surface-panel);
    border: 1px solid var(--line);
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 4px;
  }
  .mgb {
    height: 36px;
    min-width: 0;
    padding: 0 2px;
    border-radius: 6px;
    border: 1px solid #3a3d46;
    background: var(--surface-panel);
    color: var(--text);
    font-size: 12px;
    font-weight: 700;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    cursor: pointer;
  }
  .mgb.on {
    background: #e5484d;
    border-color: #ff7a80;
    color: #fff;
  }
  .cols {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: 69px minmax(0, 1fr);
    gap: 6px;
  }
  .phones {
    align-items: center;
    min-height: 0;
  }
  .radios {
    align-self: stretch;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .pfl,
  .to {
    height: 32px;
    padding: 0;
    border-radius: 6px;
    border: 1px solid #3a3d46;
    background: var(--surface-panel);
    color: var(--text);
    font-size: 12px;
    font-weight: 700;
    cursor: pointer;
  }
  .pfl.on {
    background: #e4d27a;
    border-color: #e4d27a;
    color: #1a1300;
  }
  .to.on {
    background: #2f2a55;
    border-color: var(--accent);
  }
  .db {
    font-size: 11px;
    color: var(--text-2);
    font-variant-numeric: tabular-nums;
  }
  .anchor {
    position: relative;
    align-self: stretch;
  }
  .cfg {
    width: 100%;
    height: 30px;
    padding: 0;
    border-radius: 6px;
    border: 1px solid #3a3d46;
    background: var(--surface-panel);
    color: var(--text);
    font-size: 12px;
    font-weight: 600;
    cursor: pointer;
  }
  .cfg.open {
    background: #2b2752;
    border-color: #7a6be0;
  }
  .cfg.live {
    border-color: #5fcb82;
  }
  .mode {
    position: absolute;
    left: 0;
    right: 0;
    top: calc(100% + 2px);
    font-size: 9.5px;
    line-height: 1.2;
    text-align: center;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    color: var(--text-2);
    cursor: help;
  }
  .mode.idn {
    color: #5fcb82;
  }
  .pop p.why {
    font-size: 11px;
    color: var(--text-2);
  }
  .pop {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 4px;
  }
  .pop .h {
    text-align: left;
  }
  .pop p {
    margin: 0;
    color: var(--text-label);
    font-size: 12px;
    line-height: 1.4;
  }
  .note {
    margin: 0;
    color: var(--text-label);
    font-size: 12px;
    line-height: 1.35;
  }
  .note.small {
    font-size: 11px;
    text-align: center;
  }
  .talk {
    min-height: 0;
  }
  .spacer {
    flex: 1;
  }
  .hold {
    height: 76px;
    padding: 0 4px;
    border-radius: 8px;
    border: 1px solid #3a3d46;
    background: #22252b;
    color: #fff;
    cursor: pointer;
    font-size: 12.5px;
    font-weight: 800;
    line-height: 1.25;
    letter-spacing: 0.04em;
    text-transform: uppercase;
    touch-action: none;
    user-select: none;
  }
  .hold.on {
    background: #b8364a;
    border-color: #ff7a8a;
    /* "Talking" is one word: it fits the narrow column at 1366 too. */
    font-size: 10px;
    letter-spacing: 0;
  }
  button:disabled {
    cursor: default;
    opacity: 0.6;
  }
  /* A low window, or warnings above the desk: everything stays in reach, without scrolling. */
  @container (max-height: 500px) {
    .mgb {
      height: 30px;
    }
  }
  @container (max-height: 460px) {
    .mgb,
    .pfl,
    .to,
    .cfg {
      height: 24px;
    }
    .hold {
      height: 48px;
    }
  }
</style>
