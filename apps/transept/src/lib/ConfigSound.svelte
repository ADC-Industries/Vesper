<script lang="ts">
  // Config ▸ Stream sound: which sources are in the stream mix (`PUT /api/v1/transept/sound/
  // sources`, admins; operators read it). Vesper's show sound, each camera's and network
  // input's own sound, and one sound card input of the box (device and first channel).
  // Levels, mutes and solos are on the Switcher page's strip. While Vesper Cantor runs on the
  // server the stream is mixed in Cantor (its Stream bus); these sources are the stream's sound
  // when it doesn't. The vertical version's desk bus (when it's switched on its own) is here too,
  // and the limiter on Transept's own outputs (off until a person turns it on).
  import Lock from "lucide-svelte/icons/lock";
  import Select from "@vesper/ui/Select.svelte";
  import Switch from "@vesper/ui/Switch.svelte";
  import type { AudioInputDeviceInfo, TranseptSoundKind } from "$protocol";
  import { session } from "./session.svelte";
  import { sound } from "./sound.svelte";
  import { CANTOR_VERTICAL_BUS, LIMITER_MIN_DB, MAX_SOURCES, canTapMore, deskBusOptions, limiterWith, sourceChoices, toggledSources } from "./streamMix";

  let t = $derived(session.transept);
  let mix = $derived(t?.streamMix);
  let canEdit = $derived(session.role === "admin");
  let choices = $derived(sourceChoices({ cameras: t?.cameras ?? [], inputs: t?.inputs ?? [] }));
  let inMix = $derived(new Set((mix?.sources ?? []).map((s) => s.id)));
  let card = $derived(mix?.sources.find((s) => s.kind === "card"));
  let full = $derived((mix?.sources.length ?? 0) >= MAX_SOURCES);

  let devices = $state.raw<AudioInputDeviceInfo[]>([]);
  $effect(() => {
    const conn = session.conn;
    if (!conn) return;
    conn.rest
      .get<AudioInputDeviceInfo[]>("/audio-input-devices")
      .then((d) => {
        if (session.conn === conn) devices = d;
      })
      .catch(() => {
        /* an older server: the default device only */
      });
  });

  let cardDevice = $state("");
  let cardFirst = $state("0");
  $effect(() => {
    if (card) {
      cardDevice = card.device ?? "";
      cardFirst = String(card.firstChannel);
    }
  });
  let deviceOptions = $derived([
    { value: "", label: "The default capture device" },
    ...devices.filter((d) => d.name !== "default").map((d) => ({ value: d.name, label: d.description ? `${d.description} (${d.name})` : d.name })),
    // The card's device while the list doesn't have it (not read yet, unplugged).
    ...(cardDevice && !devices.some((d) => d.name === cardDevice) ? [{ value: cardDevice, label: cardDevice }] : []),
  ]);
  let channelCount = $derived(devices.find((d) => d.name === cardDevice)?.channels ?? 2);
  let channelOptions = $derived(
    Array.from({ length: Math.max(1, Math.ceil(channelCount / 2)) }, (_, k) => ({
      value: String(2 * k),
      label: channelCount === 1 ? "Channel 1" : `Channels ${2 * k + 1} and ${2 * k + 2}`,
    })),
  );

  function set(c: { key: string; kind: TranseptSoundKind; target?: string }, on: boolean) {
    if (!mix) return;
    void sound.sources(toggledSources(mix.sources, c, on, { device: cardDevice || undefined, firstChannel: Number(cardFirst) }));
  }

  const busOptions = deskBusOptions();
  let vbus = $state(CANTOR_VERTICAL_BUS);
  $effect(() => {
    vbus = mix?.cantorVerticalBus ?? CANTOR_VERTICAL_BUS;
  });

  let limiter = $derived(mix?.outputLimiter ?? { on: false, ceilingDb: -1 });
  /** The ceiling typed: sent unless it is empty; the field then shows what the server has. */
  async function ceilingChanged(ev: Event) {
    const input = ev.currentTarget as HTMLInputElement;
    if (input.value.trim() !== "" && Number.isFinite(input.valueAsNumber)) await sound.outputLimiter(limiterWith(limiter, { ceilingDb: input.valueAsNumber }));
    input.value = String(limiter.ceilingDb);
  }

  function cardChanged() {
    if (card) set({ key: "card", kind: "card" }, true);
  }
</script>

<div class="sound" data-testid="config-sound">
  {#if !canEdit}
    <span class="readonly" data-testid="sound-readonly"><Lock size={14} aria-hidden="true" /> Only a site admin chooses the stream's sound. You can see it here.</span>
  {/if}
  <p class="note">Levels, mutes and solos are on the Switcher page's Stream mix strip.</p>
  {#if mix?.cantor}
    <p class="cantor" role="status" data-testid="sound-in-cantor">
      Mixed in Cantor: Vesper Cantor runs on this server, so the stream's sound is the desk's Stream bus. The sources below are the stream's sound when Cantor is off.
    </p>
  {/if}
  <ul class="list" aria-label="Sources for the stream">
    {#each choices as c (c.key)}
      {@const on = inMix.has(c.key)}
      {@const src = mix?.sources.find((s) => s.id === c.key)}
      {@const blocked = !on && (full || (c.kind !== "vesper" && !canTapMore(mix?.sources ?? [])))}
      <li data-testid={`sound-choice-${c.key}`}>
        <div class="txt">
          <span class="nm">{c.name}</span>
          <span class="detail">{src?.problem ?? c.detail}</span>
        </div>
        <Switch
          checked={on}
          label={`${c.name} in the stream`}
          disabled={!canEdit || sound.busy || blocked}
          title={blocked ? "The stream mix is full" : undefined}
          onchange={(v) => set(c, v)}
        />
      </li>
    {/each}
    <li class="card" data-testid="sound-choice-card">
      <div class="txt">
        <span class="nm">Sound card</span>
        <span class="detail">{card?.problem ?? "A sound card input of this server, such as a feed from the desk"}</span>
        <div class="cardrow">
          <Select options={deviceOptions} bind:value={cardDevice} label="Capture device" disabled={!canEdit || sound.busy} onchange={cardChanged} />
          <Select options={channelOptions} bind:value={cardFirst} label="Channels" disabled={!canEdit || sound.busy} onchange={cardChanged} />
        </div>
      </div>
      <Switch
        checked={!!card}
        label="The sound card in the stream"
        disabled={!canEdit || sound.busy || (!card && full)}
        onchange={(v) => set({ key: "card", kind: "card" }, v)}
      />
    </li>
  </ul>
  <p class="quiet">At most {MAX_SOURCES} sources; at most 7 cameras and inputs carry sound. A sound card one of Vesper's audio inputs uses may not open twice.</p>
  <div class="vbus" data-testid="sound-cantor-vertical">
    <div class="txt">
      <span class="nm">The vertical version in Cantor</span>
      <span class="detail">While Cantor mixes the stream, the vertical version follows the Stream bus when it follows program; switched on its own, it takes this desk bus.</span>
    </div>
    <div class="pick">
      <Select options={busOptions} bind:value={vbus} label="Desk bus for the vertical version" disabled={!canEdit || sound.busy} onchange={(v) => void sound.verticalBus(v === CANTOR_VERTICAL_BUS ? null : v)} />
    </div>
  </div>
  <div class="vbus" data-testid="sound-output-limiter">
    <div class="txt">
      <span class="nm">Output limiter</span>
      <span class="detail">Stops the sound of Transept's own outputs on the network from clipping, and makes it 1 ms later. Streams and recordings carry the stream mix, which this doesn't change.</span>
      {#if limiter.on}
        <label class="ceiling">
          <span>Never louder than</span>
          <input
            class="field"
            type="number"
            min={LIMITER_MIN_DB}
            max="0"
            step="0.5"
            value={limiter.ceilingDb}
            disabled={!canEdit || sound.busy}
            aria-label="Output limiter ceiling, dBFS"
            data-testid="limiter-ceiling"
            onchange={(ev) => void ceilingChanged(ev)}
          />
          <span>dBFS</span>
        </label>
      {/if}
    </div>
    <Switch checked={limiter.on} label="Output limiter" disabled={!canEdit || sound.busy || !mix} onchange={(on) => void sound.outputLimiter(limiterWith(limiter, { on }))} />
  </div>
</div>

<style>
  .sound {
    display: flex;
    flex-direction: column;
    gap: 14px;
    max-width: 760px;
  }
  .readonly {
    display: flex;
    align-items: center;
    gap: 8px;
    color: var(--text-2);
    font-size: var(--fs-sm);
  }
  .note,
  .quiet {
    margin: 0;
    color: var(--text-2);
    font-size: var(--fs-sm);
  }
  .quiet {
    color: var(--text-faint);
  }
  .cantor {
    margin: 0;
    padding: 8px 12px;
    border-radius: var(--r-sm);
    background: color-mix(in srgb, var(--accent) 12%, var(--surface-sunk));
    border: 1px solid color-mix(in srgb, var(--accent) 40%, transparent);
    font-size: var(--fs-sm);
  }
  .vbus {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 10px 14px;
    border: 1px solid var(--line);
    border-radius: var(--r-card);
    background: var(--surface-panel);
  }
  .ceiling {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-top: 6px;
    font-size: var(--fs-sm);
  }
  .ceiling input {
    width: 76px;
  }
  .pick {
    flex: none;
    width: 180px;
  }
  .list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    border: 1px solid var(--line);
    border-radius: var(--r-card);
    background: var(--surface-panel);
  }
  li {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 10px 14px;
  }
  li + li {
    border-top: 1px solid var(--line);
  }
  .txt {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .nm {
    font-weight: 600;
  }
  .detail {
    color: var(--text-faint);
    font-size: var(--fs-sm);
  }
  .cardrow {
    display: flex;
    gap: 8px;
    margin-top: 6px;
    max-width: 520px;
  }
</style>
