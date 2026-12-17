<script lang="ts">
  // The Cameras panel (the owner's canvas): pick a camera, its status, the pan pad (held moves,
  // let go stops; the middle is Home) with its speed, Wide/Tele and focus (held), Auto focus,
  // and presets 1–9: a click recalls, Shift+click or a long press stores or renames (asked
  // first). Camera settings are in Config. Each camera's chip shows its tally (red on program,
  // green on preview, through any layer of the scene there).
  import type { CameraFocus, CameraMove, TranseptCameraEntry } from "$protocol";
  import Button from "@vesper/ui/Button.svelte";
  import Dialog from "@vesper/ui/Dialog.svelte";
  import Slider from "@vesper/ui/Slider.svelte";
  import StatusDot from "@vesper/ui/StatusDot.svelte";
  import Settings from "lucide-svelte/icons/settings";
  import * as act from "./actions";
  import { session } from "./session.svelte";
  import { PAD, PRESET_LONG_PRESS_MS, cameraStatus, canMove, presetLabel, speedValue, tallyOf } from "./switcher";

  let { cameras, enabled }: { cameras: TranseptCameraEntry[]; enabled: boolean } = $props();

  let picked = $state<string | null>(null);
  let cam = $derived(cameras.find((c) => c.id === picked) ?? cameras[0]);
  let status = $derived(cam ? cameraStatus(cam.status) : null);
  let movable = $derived(enabled && !!cam && canMove(cam));
  let speed = $state(5);
  /** The control held down (shown pressed). */
  let held = $state<string | null>(null);

  function move(m: CameraMove) {
    if (cam) void act.moveCamera(cam.id, m);
  }

  /** Press-and-hold: `start` on press, `stop` on release (pointer or Space/Enter). */
  function holdable(id: string, start: () => void, stop: () => void) {
    const begin = () => {
      if (!movable || held) return;
      held = id;
      start();
    };
    const end = () => {
      if (held !== id) return;
      held = null;
      stop();
    };
    return {
      onpointerdown: (e: PointerEvent) => {
        if (e.button !== 0) return;
        (e.currentTarget as HTMLElement).setPointerCapture?.(e.pointerId);
        begin();
      },
      onpointerup: end,
      onpointercancel: end,
      onlostpointercapture: end,
      onkeydown: (e: KeyboardEvent) => {
        if (e.key !== " " && e.key !== "Enter") return;
        e.preventDefault();
        e.stopPropagation();
        if (!e.repeat) begin();
      },
      onkeyup: (e: KeyboardEvent) => {
        if (e.key !== " " && e.key !== "Enter") return;
        e.preventDefault();
        e.stopPropagation();
        end();
      },
      onblur: end,
    };
  }

  const padHandlers = PAD.map((p, i) =>
    p.pan === 0 && p.tilt === 0
      ? null
      : holdable(
          `pad${i}`,
          () => move({ move: "drive", pan: p.pan, tilt: p.tilt, speed: speedValue(speed) }),
          () => move({ move: "stop" }),
        ),
  );
  const zoom = (dir: -1 | 1) =>
    holdable(
      dir < 0 ? "wide" : "tele",
      () => move({ move: "zoom", speed: dir * speedValue(speed) }),
      () => move({ move: "zoom", speed: 0 }),
    );
  const focus = (f: Extract<CameraFocus, "near" | "far">) =>
    holdable(
      f,
      () => move({ move: "focus", focus: f, speed: speedValue(speed) }),
      () => move({ move: "focus", focus: "stop" }),
    );
  const wide = zoom(-1);
  const tele = zoom(1);
  const near = focus("near");
  const far = focus("far");

  // ---- presets
  let editing = $state<{ camera: string; cameraName: string; n: number; name: string } | null>(null);
  let busy = $state(false);
  let longTimer: ReturnType<typeof setTimeout> | null = null;
  let longFired = false;

  function presetDown(e: PointerEvent, n: number) {
    if (e.button !== 0 || !movable) return;
    longFired = false;
    longTimer = setTimeout(() => {
      longTimer = null;
      longFired = true;
      openPreset(n);
    }, PRESET_LONG_PRESS_MS);
  }

  function presetUp() {
    if (longTimer) clearTimeout(longTimer);
    longTimer = null;
  }

  function presetClick(e: MouseEvent, n: number) {
    if (longFired) {
      longFired = false;
      return;
    }
    if (!cam || !movable) return;
    if (e.shiftKey) openPreset(n);
    else void act.recallPreset(cam.id, n);
  }

  function openPreset(n: number) {
    if (!cam) return;
    editing = { camera: cam.id, cameraName: cam.name, n, name: cam.presets.find((p) => p.number === n)?.name ?? "" };
  }

  async function store() {
    if (!editing) return;
    busy = true;
    if (await act.storePreset(editing.camera, editing.n)) editing = null;
    busy = false;
  }

  async function rename() {
    if (!editing) return;
    busy = true;
    if (await act.renamePreset(editing.camera, editing.n, editing.name.trim())) editing = null;
    busy = false;
  }
</script>

<section class="cameras" aria-label="Cameras" data-testid="cameras">
  <div class="head">
    <h2 class="label">Cameras</h2>
    {#if cameras.length}
      <div class="pick" role="radiogroup" aria-label="Camera to aim">
        {#each cameras as c (c.id)}
          {@const st = cameraStatus(c.status)}
          {@const tally = tallyOf([c.id], session.transept?.switcher)}
          <button type="button" role="radio" aria-checked={c.id === cam?.id} class:on={c.id === cam?.id} class:pgm={tally === "program"} class:pvw={tally === "preview"} data-tally={tally ?? undefined} onclick={() => (picked = c.id)} title={`${c.name}: ${st.text}${tally ? ` · on ${tally}` : ""}`}>
            <StatusDot status={st.status} />{c.name}
          </button>
        {/each}
      </div>
    {/if}
    <span class="spacer"></span>
    <Button size="sm" iconOnly icon={Settings} aria-label="Camera settings (in Config)" title="This camera's settings, in Config ▸ Cameras" onclick={() => session.openConfig("cameras", cam?.id ?? null)} />
  </div>
  {#if !cam}
    <p class="quiet">No cameras yet: an admin adds them in Config.</p>
  {:else}
    <div class="status" data-testid="camera-status">
      <StatusDot status={status?.status ?? "off"} pulse={status?.status === "warn"} />
      <span class="st">{status?.text}</span>
      {#if status?.detail}<span class="detail" title={status.detail}>{status.detail}</span>{/if}
    </div>
    <div class="body">
      <div class="padcol">
        <div class="pad" role="group" aria-label="Move camera (hold)">
          {#each PAD as p, i (i)}
            {@const h = padHandlers[i]}
            {#if h}
              <button type="button" aria-label={`${p.label} (hold)`} title={`${p.label} (hold)`} aria-pressed={held === `pad${i}`} disabled={!movable} {...h}>{p.glyph}</button>
            {:else}
              <button type="button" class="home" aria-label="Home" title="Home position" disabled={!movable} onclick={() => move({ move: "home" })}>{p.glyph}</button>
            {/if}
          {/each}
        </div>
        <div class="speed"><Slider label="Speed" min={1} max={10} bind:value={speed} disabled={!movable} format={(v) => `${v}`} /></div>
      </div>
      <div class="side">
        <div class="pair" role="group" aria-label="Zoom (hold)">
          <button type="button" class="btn" aria-pressed={held === "wide"} disabled={!movable} title="Zoom out (hold)" {...wide}>− Wide</button>
          <button type="button" class="btn" aria-pressed={held === "tele"} disabled={!movable} title="Zoom in (hold)" {...tele}>Tele +</button>
        </div>
        <div class="trio" role="group" aria-label="Focus">
          <button type="button" class="btn" aria-pressed={held === "near"} disabled={!movable} title="Focus nearer (hold)" {...near}>Focus −</button>
          <button type="button" class="btn" disabled={!movable} title="Let the camera focus by itself" onclick={() => move({ move: "focus", focus: "auto" })}>Auto</button>
          <button type="button" class="btn" aria-pressed={held === "far"} disabled={!movable} title="Focus farther (hold)" {...far}>Focus +</button>
        </div>
        <div class="presets" role="group" aria-label="Presets">
          {#each cam.presets.slice(0, 9) as p (p.number)}
            {@const label = presetLabel(p)}
            <button
              type="button"
              class="preset"
              class:on={cam.status.lastPreset === p.number}
              class:moving={cam.status.movingTo === p.number}
              disabled={!movable}
              aria-label={`Recall ${label}`}
              title={`Recall ${label} · Shift+click or hold to store or rename`}
              onpointerdown={(e) => presetDown(e, p.number)}
              onpointerup={presetUp}
              onpointerleave={presetUp}
              onpointercancel={presetUp}
              onclick={(e) => presetClick(e, p.number)}
            >
              <span class="pn">{p.number}</span><span class="pname">{p.name || "—"}</span>
            </button>
          {/each}
        </div>
      </div>
    </div>
  {/if}
</section>

{#if editing}
  <Dialog title={`Preset ${editing.n} · ${editing.cameraName}`} onclose={() => (editing = null)} width={420} escape>
    <div class="dlg">
      <label class="field">
        <span>Name</span>
        <input type="text" maxlength="32" placeholder={`Preset ${editing.n}`} bind:value={editing.name} disabled={busy} />
      </label>
      <p class="quiet">Store saves where {editing.cameraName} points now as preset {editing.n}, replacing what it held.</p>
    </div>
    {#snippet footer()}
      <Button onclick={() => (editing = null)}>Cancel</Button>
      <Button disabled={busy} onclick={() => void rename()}>Save name</Button>
      <Button variant="primary" disabled={busy} onclick={() => void store()}>Store position</Button>
    {/snippet}
  </Dialog>
{/if}

<style>
  .cameras {
    flex: 1 0 auto;
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 12px;
    min-height: 0;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
  }
  .label {
    margin: 0;
    font-size: var(--fs-xs);
    font-weight: 600;
    letter-spacing: var(--label-tracking);
    text-transform: uppercase;
    color: var(--text-label);
  }
  .spacer {
    flex: 1;
  }
  .pick {
    display: flex;
    gap: 4px;
    min-width: 0;
    overflow-x: auto;
  }
  .pick button {
    display: flex;
    align-items: center;
    gap: 6px;
    height: 28px;
    padding: 0 10px;
    border-radius: var(--r-pill);
    border: 1px solid var(--line);
    background: var(--surface-sunk);
    color: var(--text-2);
    font: inherit;
    font-size: var(--fs-sm);
    white-space: nowrap;
    cursor: pointer;
  }
  .pick button.on {
    border-color: var(--accent);
    background: var(--accent-sel);
    color: var(--text);
  }
  .pick button.pgm {
    border-color: var(--danger);
    box-shadow: inset 0 0 0 1px var(--danger);
  }
  .pick button.pvw {
    border-color: var(--ok);
    box-shadow: inset 0 0 0 1px var(--ok);
  }
  .quiet {
    margin: 0;
    color: var(--text-faint);
    font-size: var(--fs-sm);
  }
  .status {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
    font-size: var(--fs-sm);
  }
  .st {
    flex: none;
    font-weight: 600;
  }
  .detail {
    color: var(--danger-text);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .body {
    display: flex;
    gap: 12px;
    min-height: 0;
  }
  .padcol {
    flex: none;
    display: flex;
    flex-direction: column;
    gap: 6px;
    width: 138px;
  }
  .pad {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 4px;
  }
  .pad button {
    height: 34px;
    border-radius: var(--r);
    border: 1px solid var(--line-strong);
    background: var(--surface-raised);
    color: var(--text);
    font-size: 16px;
    cursor: pointer;
    user-select: none;
    touch-action: none;
  }
  .pad button.home {
    background: var(--surface-sunk);
    color: var(--text-2);
  }
  .speed :global(.ui-slider) {
    width: 100%;
  }
  .side {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .pair,
  .trio {
    display: grid;
    gap: 4px;
  }
  .pair {
    grid-template-columns: 1fr 1fr;
  }
  .trio {
    grid-template-columns: 1fr 1fr 1fr;
  }
  .btn {
    height: 30px;
    padding: 0 8px;
    border-radius: var(--r);
    border: 1px solid var(--line-strong);
    background: var(--surface-raised);
    color: var(--text);
    font: inherit;
    font-size: var(--fs-sm);
    cursor: pointer;
    user-select: none;
    touch-action: none;
    white-space: nowrap;
  }
  button[aria-pressed="true"] {
    background: var(--accent);
    border-color: var(--accent);
    color: #fff;
  }
  button:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .presets {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 4px;
  }
  .preset {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    height: 30px;
    padding: 0 8px;
    border-radius: var(--r);
    border: 1px solid var(--line);
    background: var(--surface-sunk);
    color: var(--text);
    font: inherit;
    font-size: var(--fs-sm);
    text-align: left;
    cursor: pointer;
    user-select: none;
  }
  .preset.on {
    border-color: var(--ok);
  }
  .preset.moving {
    border-color: var(--live);
    background: var(--live-soft);
  }
  .pn {
    flex: none;
    color: var(--text-label);
    font-weight: 700;
    font-variant-numeric: tabular-nums;
  }
  .pname {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .dlg {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 12px;
    color: var(--text-dim);
  }
</style>
