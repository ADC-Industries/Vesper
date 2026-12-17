<script lang="ts">
  // The action editor, one for slides (the Edit view's inspector, InspActions) and macros (the
  // Show page's Macros tab): the actions in order, each enabled or not, moved up and down,
  // removed, and opened for its settings (what it acts on and how). Add opens the Add Action
  // menu (ProPresenter's kinds, each a submenu of what it acts on) with the Action Palette
  // (Alt+A: every action, searchable). Each editable action has a delay (seconds after the
  // trigger, 0–3600), shown as a badge on its row. Media cues and imported kinds are read-only. The owner
  // saves each change (`onadd`, `onset`, `onmove`, `onremove`). Logic: ../edit/actions.
  import Plus from "lucide-svelte/icons/plus";
  import Trash from "lucide-svelte/icons/trash-2";
  import ChevronUp from "lucide-svelte/icons/chevron-up";
  import ChevronDown from "lucide-svelte/icons/chevron-down";
  import Search from "lucide-svelte/icons/search";
  import Clock from "lucide-svelte/icons/clock";
  import Num from "../pages/editor/Num.svelte";
  import type { ActionKind, CaptureOperation, ClearLayer, CommProtocol, HttpMethod, SlideAction, TimerOperation } from "$protocol";
  import type { Connection } from "@vesper/client";
  import { shell } from "../state/shell.svelte";
  import { showDocsState } from "../state/showDocs.svelte";
  import { uuid } from "../edit/ids";
  import type { MenuItem } from "../shell/menu";
  import { formatDuration, parseDuration } from "../pages/timers/timers";
  import Button from "@vesper/ui/Button.svelte";
  import {
    actionMenu,
    actionSummary,
    addressFor,
    addressProblem,
    CAPTURE_OPS,
    CLEAR_TARGETS,
    delayLabel,
    flattenMenu,
    isEditable,
    KIND_LABELS,
    makeAction,
    MAX_DELAY,
    searchPalette,
    type Choice,
    type PaletteEntry,
    withDelay,
  } from "../edit/actions";
  import { currentChoices, currentNames, wantChoices } from "../edit/actionChoices.svelte";

  let {
    actions,
    conn,
    note = "No actions.",
    title = "Actions",
    self,
    disabled = false,
    open = $bindable(null),
    onadd,
    onset,
    onmove,
    onremove,
  }: {
    actions: SlideAction[];
    conn: Connection | null;
    note?: string;
    title?: string;
    /** The macro being edited (left out of the Macro submenu). */
    self?: string;
    disabled?: boolean;
    open?: string | null;
    onadd: (a: SlideAction, label: string) => Promise<boolean> | boolean | void;
    onset: (a: SlideAction, label: string) => void;
    onmove: (index: number, delta: -1 | 1) => void;
    onremove: (a: SlideAction) => void;
  } = $props();

  $effect(() => wantChoices());

  let choices = $derived(currentChoices());
  let names = $derived(currentNames(choices));

  async function add(kind: ActionKind) {
    const a = makeAction(uuid(), kind);
    const ok = await onadd(a, `Add ${KIND_LABELS[kind.type]} Action`);
    if (ok !== false) open = a.id;
  }

  /** The Add Action menu, ending with the Action Palette. */
  export function menuItems(): MenuItem[] {
    return [...actionMenu(choices, (k) => void add(k), self), { type: "separator" }, { type: "item", id: "palette", label: "Action Palette…", shortcut: "Alt+A", run: () => openPalette() }];
  }

  function addMenu(e: MouseEvent) {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    shell.contextMenu = { x: r.left, y: r.bottom + 2, items: menuItems() };
  }

  // ---- the Action Palette ----
  let palette = $state<PaletteEntry[] | null>(null);
  let query = $state("");
  let hot = $state(0);
  let found = $derived(palette ? searchPalette(palette, query) : []);
  export function openPalette() {
    if (disabled) return;
    shell.contextMenu = null;
    palette = flattenMenu(actionMenu(choices, (k) => void add(k), self));
    query = "";
    hot = 0;
  }
  function pick(e: PaletteEntry | undefined) {
    if (!e || e.disabled) return;
    palette = null;
    e.run?.();
  }
  function paletteKey(e: KeyboardEvent) {
    e.stopPropagation();
    if (e.key === "Escape") palette = null;
    else if (e.key === "ArrowDown") hot = Math.min(hot + 1, found.length - 1);
    else if (e.key === "ArrowUp") hot = Math.max(hot - 1, 0);
    else if (e.key === "Enter") pick(found[hot]);
    else return;
    e.preventDefault();
  }
  function focus(el: HTMLElement) {
    el.focus();
  }

  // ---- changes ----
  function set(a: SlideAction, label = "Change Action") {
    onset(a, label);
  }
  function setKind(a: SlideAction, kind: ActionKind) {
    set({ ...a, kind });
  }
  /** A new protocol, the address converted or cleared with it (a URL never goes to TCP or
   *  UDP: the server refuses it). */
  function setProtocol(a: SlideAction, k: Extract<ActionKind, { type: "communication" }>, protocol: CommProtocol) {
    setKind(a, { ...k, protocol, address: addressFor(k.address ?? "", k.protocol, protocol) });
  }
  function link(list: Choice[], id: string) {
    const d = list.find((x) => x.id === id);
    return { id, ...(d?.name ? { name: d.name } : {}) };
  }
  function opKind(op: TimerOperation | undefined): string {
    return op?.type ?? "start";
  }
  function setOp(a: SlideAction & { kind: { type: "timer" } }, type: string, seconds?: number) {
    const s = seconds ?? (a.kind.operation && "seconds" in a.kind.operation ? a.kind.operation.seconds : 60);
    const op: TimerOperation = type === "set" || type === "adjust" ? { type, seconds: s } : ({ type } as TimerOperation);
    setKind(a, { ...a.kind, operation: op });
  }
  function toggleTarget(a: SlideAction & { kind: { type: "clearLayer" } }, layer: ClearLayer, on: boolean) {
    const cur = a.kind.targets ?? [];
    const has = cur.some((t) => (t.layer ?? "all") === layer);
    if (on === has) return;
    const targets = on ? [...cur, layer === "all" ? {} : { layer }] : cur.filter((t) => (t.layer ?? "all") !== layer);
    setKind(a, { ...a.kind, targets });
  }
  function tokensOf(id: string) {
    return showDocsState.messageDocs.find((m) => m.id === id)?.tokens?.filter((t) => !t.kind || t.kind.type === "text") ?? [];
  }
  function setToken(a: SlideAction & { kind: { type: "message" } }, name: string, value: string) {
    const values = (a.kind.values ?? []).filter((v) => v.name !== name);
    if (value) values.push({ name, value });
    setKind(a, { ...a.kind, values });
  }
  function setCapture(a: SlideAction & { kind: { type: "capture" } }, type: string, target?: string) {
    const op = (type === "startStream" || type === "stopStream" ? { type, ...(target ? { target } : {}) } : { type }) as CaptureOperation;
    setKind(a, { type: "capture", operation: op });
  }

  // Items of the media playlist / audio playlist an open action names (fetched when opened).
  let items = $state<Record<string, Choice[] | undefined>>({});
  function itemsOf(kind: "bin" | "playlist", id: string): Choice[] | undefined {
    const key = `${kind}:${id}`;
    const have = items[key];
    if (have === undefined && conn) {
      items[key] = [];
      const p =
        kind === "bin"
          ? conn.rest.mediaBin(id).then((d) => d.items.map((i) => ({ id: i.id, name: i.name })))
          : conn.rest.playlist(id).then((d) => d.items.filter((i) => i.kind.type === "media").map((i) => ({ id: i.id, name: i.displayName })));
      p.then((l) => (items[key] = l)).catch(() => (items[key] = []));
    }
    return have;
  }

  function keydown(e: KeyboardEvent) {
    if (e.altKey && !e.ctrlKey && !e.metaKey && e.code === "KeyA") {
      e.preventDefault();
      e.stopPropagation();
      openPalette();
    }
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<section class="acts" data-testid="action-list" onkeydown={keydown} aria-label={title}>
  <div class="line between">
    <h4>{title}</h4>
    <span class="btns">
      <Button size="sm" iconOnly onclick={openPalette} {disabled} title="Action Palette (Alt+A)" aria-label="Action Palette"><Search size={13} /></Button>
      <Button size="sm" onclick={addMenu} {disabled} data-testid="add-action"><Plus size={13} /> Add</Button>
    </span>
  </div>
  {#if !actions.length}<p class="note">{note}</p>{/if}
  <ul>
    {#each actions as a, i (a.id)}
      {@const editable = isEditable(a)}
      {@const delay = delayLabel(a.delay)}
      <li class:off={a.enabled === false} class:open={open === a.id} data-testid="action-row">
        <div class="row">
          <input type="checkbox" checked={a.enabled !== false} {disabled} onchange={(e) => set({ ...a, enabled: e.currentTarget.checked }, e.currentTarget.checked ? "Enable Action" : "Disable Action")} aria-label="Enabled" title="Enabled" />
          <button class="sum" onclick={() => (open = open === a.id ? null : a.id)} disabled={!editable} title={editable ? "Edit" : "Read-only"}>
            <span class="top">
              <span class="kind">{KIND_LABELS[a.kind.type]}</span>
              {#if delay}<span class="badge" data-testid="action-delay" title={`Runs ${delay} after the trigger`}><Clock size={10} />{delay}</span>{/if}
            </span>
            <span class="what">{actionSummary(a, names)}</span>
          </button>
          <button class="tg" onclick={() => onmove(i, -1)} disabled={disabled || i === 0} aria-label="Move up"><ChevronUp size={13} /></button>
          <button class="tg" onclick={() => onmove(i, 1)} disabled={disabled || i === actions.length - 1} aria-label="Move down"><ChevronDown size={13} /></button>
          <button class="tg" onclick={() => onremove(a)} {disabled} aria-label="Remove action" title="Remove"><Trash size={13} /></button>
        </div>
        {#if open === a.id && editable}
          <div class="ed">
            {#if a.kind.type === "timer"}
              {@const k = a.kind}
              <select value={k.timer.id} onchange={(e) => setKind(a, { ...k, timer: link(choices.timers, e.currentTarget.value) })} aria-label="Timer">
                {#if !names.timers?.has(k.timer.id)}<option value={k.timer.id}>{k.timer.name ?? "(missing)"}</option>{/if}
                {#each choices.timers as t (t.id)}<option value={t.id}>{t.name || "Timer"}</option>{/each}
              </select>
              <select value={opKind(k.operation)} onchange={(e) => setOp({ ...a, kind: k }, e.currentTarget.value)} aria-label="Operation">
                <option value="start">Start</option>
                <option value="stop">Stop</option>
                <option value="reset">Reset</option>
                <option value="restart">Reset and start</option>
                <option value="set">Set to…</option>
                <option value="adjust">Add / subtract…</option>
              </select>
              {#if k.operation?.type === "set" || k.operation?.type === "adjust"}
                {@const sec = k.operation.seconds}
                <input
                  type="text"
                  value={(sec < 0 ? "-" : "") + formatDuration(Math.abs(sec))}
                  onchange={(e) => {
                    const v = e.currentTarget.value.trim();
                    const neg = v.startsWith("-");
                    const p = parseDuration(neg ? v.slice(1) : v);
                    if (p !== null) setOp({ ...a, kind: k }, k.operation!.type, neg ? -p : p);
                  }}
                  onkeydown={(e) => e.stopPropagation()}
                  aria-label="Seconds"
                  title="m:ss (a bare number is minutes)"
                />
              {/if}
            {:else if a.kind.type === "message"}
              {@const k = a.kind}
              <select value={k.message.id} onchange={(e) => setKind(a, { ...k, message: link(choices.messages, e.currentTarget.value), values: [] })} aria-label="Message">
                {#if !names.messages?.has(k.message.id)}<option value={k.message.id}>{k.message.name ?? "(missing)"}</option>{/if}
                {#each choices.messages as m (m.id)}<option value={m.id}>{m.name || "Message"}</option>{/each}
              </select>
              <select value={k.show === false ? "hide" : "show"} onchange={(e) => setKind(a, { ...k, show: e.currentTarget.value === "show" })} aria-label="Show or hide">
                <option value="show">Show</option>
                <option value="hide">Hide</option>
              </select>
              {#if k.show !== false}
                {#each tokensOf(k.message.id) as t (t.name)}
                  <label class="tok"><span>{t.name}</span><input type="text" value={k.values?.find((v) => v.name === t.name)?.value ?? ""} placeholder={t.kind?.type === "text" ? (t.kind.defaultValue ?? "") : ""} onchange={(e) => setToken({ ...a, kind: k }, t.name, e.currentTarget.value)} onkeydown={(e) => e.stopPropagation()} /></label>
                {/each}
              {/if}
            {:else if a.kind.type === "prop"}
              {@const k = a.kind}
              <select value={k.prop.id} onchange={(e) => setKind(a, { ...k, prop: link(choices.props, e.currentTarget.value) })} aria-label="Prop">
                {#if !names.props?.has(k.prop.id)}<option value={k.prop.id}>{k.prop.name ?? "(missing)"}</option>{/if}
                {#each choices.props as p (p.id)}<option value={p.id}>{p.name || "Prop"}</option>{/each}
              </select>
              <select value={k.show === false ? "hide" : "show"} onchange={(e) => setKind(a, { ...k, show: e.currentTarget.value === "show" })} aria-label="Show or hide">
                <option value="show">Show</option>
                <option value="hide">Hide</option>
              </select>
            {:else if a.kind.type === "look"}
              {@const k = a.kind}
              <select value={k.look.id} onchange={(e) => setKind(a, { ...k, look: link(choices.looks, e.currentTarget.value) })} aria-label="Look">
                {#if !names.looks?.has(k.look.id)}<option value={k.look.id}>{k.look.name ?? "(missing)"}</option>{/if}
                {#each choices.looks as l (l.id)}<option value={l.id}>{l.name || "Look"}</option>{/each}
              </select>
            {:else if a.kind.type === "clearGroup"}
              {@const k = a.kind}
              <select value={k.group.id} onchange={(e) => setKind(a, { ...k, group: link(choices.clearGroups, e.currentTarget.value) })} aria-label="Clear group">
                {#if !names.clearGroups?.has(k.group.id)}<option value={k.group.id}>{k.group.name ?? "(missing)"}</option>{/if}
                {#each choices.clearGroups as g (g.id)}<option value={g.id}>{g.name || "Clear Group"}</option>{/each}
              </select>
            {:else if a.kind.type === "clearLayer"}
              {@const k = a.kind}
              <div class="targets">
                {#each CLEAR_TARGETS as t (t.layer)}
                  <label class="check"><input type="checkbox" checked={(k.targets ?? []).some((x) => (x.layer ?? "all") === t.layer)} onchange={(e) => toggleTarget({ ...a, kind: k }, t.layer, e.currentTarget.checked)} />{t.label}</label>
                {/each}
              </div>
            {:else if a.kind.type === "stageLayout"}
              {@const k = a.kind}
              {@const cur = k.assignments?.[0]?.layout}
              <select value={cur?.id ?? ""} onchange={(e) => setKind(a, { ...k, assignments: [{ layout: link(choices.stageLayouts, e.currentTarget.value) }] })} aria-label="Stage theme">
                {#if cur && !names.stageLayouts?.has(cur.id)}<option value={cur.id}>{cur.name ?? "(missing)"}</option>{/if}
                {#each choices.stageLayouts as l (l.id)}<option value={l.id}>{l.name || "Stage theme"}</option>{/each}
              </select>
              <span class="hint">On every stage screen, until the next look change</span>
            {:else if a.kind.type === "macro"}
              {@const k = a.kind}
              <select value={k.target.id} onchange={(e) => setKind(a, { ...k, target: link(choices.macros, e.currentTarget.value) })} aria-label="Macro">
                {#if !names.macros?.has(k.target.id)}<option value={k.target.id}>{k.target.name ?? "(missing)"}</option>{/if}
                {#each choices.macros.filter((m) => m.id !== self) as m (m.id)}<option value={m.id}>{m.name || "Macro"}</option>{/each}
              </select>
            {:else if a.kind.type === "videoInput"}
              {@const k = a.kind}
              <select value={k.input.id} onchange={(e) => setKind(a, { ...k, input: link(choices.videoInputs, e.currentTarget.value) })} aria-label="Video input">
                {#if !names.videoInputs?.has(k.input.id)}<option value={k.input.id}>{k.input.name ?? "(missing)"}</option>{/if}
                {#each choices.videoInputs as v (v.id)}<option value={v.id}>{v.name || "Video input"}</option>{/each}
              </select>
            {:else if a.kind.type === "audioInput"}
              {@const k = a.kind}
              <select value={k.input.id} onchange={(e) => setKind(a, { ...k, input: link(choices.audioInputs, e.currentTarget.value) })} aria-label="Audio input">
                {#if !names.audioInputs?.has(k.input.id)}<option value={k.input.id}>{k.input.name ?? "(missing)"}</option>{/if}
                {#each choices.audioInputs as v (v.id)}<option value={v.id}>{v.name || "Audio input"}</option>{/each}
              </select>
              <select
                value={k.on === true ? "on" : k.on === false ? "off" : "keep"}
                onchange={(e) => {
                  const v = e.currentTarget.value;
                  const { on: _, ...rest } = k;
                  setKind(a, v === "keep" ? rest : { ...rest, on: v === "on" });
                }}
                aria-label="On or off"
              >
                <option value="on">Turn on</option>
                <option value="off">Turn off</option>
                <option value="keep">Leave on or off</option>
              </select>
              <label class="check">
                <input
                  type="checkbox"
                  checked={k.levelDb !== undefined}
                  onchange={(e) => {
                    const { levelDb: _, ...rest } = k;
                    setKind(a, e.currentTarget.checked ? { ...rest, levelDb: 0 } : rest);
                  }}
                />Set level
              </label>
              {#if k.levelDb !== undefined}
                <label class="tok"
                  ><span>Level (dB)</span><input
                    type="number"
                    min="-60"
                    max="12"
                    step="0.5"
                    value={k.levelDb}
                    onchange={(e) => {
                      const v = Number(e.currentTarget.value);
                      if (Number.isFinite(v)) setKind(a, { ...k, levelDb: Math.round(Math.min(12, Math.max(-60, v)) * 10) / 10 });
                    }}
                    onkeydown={(e) => e.stopPropagation()}
                  /></label
                >
              {/if}
              <span class="hint">Stays on until turned off, or until the audio layer is cleared</span>
            {:else if a.kind.type === "slideDestination"}
              {@const k = a.kind}
              <select value={k.target === "stageOnly" ? "stageOnly" : "all"} onchange={(e) => setKind(a, e.currentTarget.value === "stageOnly" ? { type: "slideDestination", target: "stageOnly" } : { type: "slideDestination" })} aria-label="Slide destination">
                <option value="all">Audience and stage</option>
                <option value="stageOnly">Stage only</option>
              </select>
              <span class="hint">Where slides go until another slide destination action</span>
            {:else if a.kind.type === "mediaPlaylist"}
              {@const k = a.kind}
              {@const list = itemsOf("bin", k.bin.id)}
              <select value={k.bin.id} onchange={(e) => setKind(a, { type: "mediaPlaylist", bin: link(choices.mediaBins, e.currentTarget.value) })} aria-label="Media playlist">
                {#if !names.mediaBins?.has(k.bin.id)}<option value={k.bin.id}>{k.bin.name ?? "(missing)"}</option>{/if}
                {#each choices.mediaBins as b (b.id)}<option value={b.id}>{b.name || "Media playlist"}</option>{/each}
              </select>
              <select value={k.item ?? ""} onchange={(e) => setKind(a, { type: "mediaPlaylist", bin: k.bin, ...(e.currentTarget.value ? { item: e.currentTarget.value } : {}) })} aria-label="Item">
                <option value="">First item</option>
                {#if k.item && !list?.some((x) => x.id === k.item)}<option value={k.item}>{list === undefined || !list.length ? "…" : "(missing)"}</option>{/if}
                {#each list ?? [] as it (it.id)}<option value={it.id}>{it.name || "Item"}</option>{/each}
              </select>
            {:else if a.kind.type === "audioPlaylist"}
              {@const k = a.kind}
              {@const list = itemsOf("playlist", k.playlist.id)}
              <select value={k.playlist.id} onchange={(e) => setKind(a, { type: "audioPlaylist", playlist: link(choices.audioPlaylists, e.currentTarget.value) })} aria-label="Audio playlist">
                {#if !names.audioPlaylists?.has(k.playlist.id)}<option value={k.playlist.id}>{k.playlist.name ?? "(missing)"}</option>{/if}
                {#each choices.audioPlaylists as p (p.id)}<option value={p.id}>{p.name || "Audio playlist"}</option>{/each}
              </select>
              <select value={k.item ?? ""} onchange={(e) => setKind(a, { type: "audioPlaylist", playlist: k.playlist, ...(e.currentTarget.value ? { item: e.currentTarget.value } : {}) })} aria-label="Start at">
                <option value="">From the start</option>
                {#if k.item && !list?.some((x) => x.id === k.item)}<option value={k.item}>{list === undefined || !list.length ? "…" : "(missing)"}</option>{/if}
                {#each list ?? [] as it (it.id)}<option value={it.id}>{it.name || "Track"}</option>{/each}
              </select>
            {:else if a.kind.type === "communication"}
              {@const k = a.kind}
              {@const problem = addressProblem(k.protocol, k.address ?? "")}
              <select value={k.protocol ?? "tcp"} onchange={(e) => setProtocol(a, k, e.currentTarget.value as CommProtocol)} aria-label="Protocol">
                <option value="tcp">TCP</option>
                <option value="udp">UDP</option>
                <option value="http">HTTP</option>
              </select>
              {#if k.protocol === "http"}
                <select value={k.method ?? "GET"} onchange={(e) => setKind(a, { ...k, method: e.currentTarget.value as HttpMethod })} aria-label="Method">
                  <option value="GET">GET</option>
                  <option value="POST">POST</option>
                  <option value="PUT">PUT</option>
                </select>
              {/if}
              <input class="wide" type="text" value={k.address ?? ""} placeholder={k.protocol === "http" ? "http://192.168.1.20/cue" : "192.168.1.20:9000"} onchange={(e) => setKind(a, { ...k, address: e.currentTarget.value.trim() })} onkeydown={(e) => e.stopPropagation()} aria-label="Address" aria-invalid={!!problem} />
              {#if problem}<span class="warn">{problem}</span>{/if}
              <textarea class="wide" rows="2" value={k.message ?? ""} placeholder={k.protocol === "http" ? "Body (empty: none)" : "Text to send, e.g. GO 1\\r"} onchange={(e) => setKind(a, { ...k, message: e.currentTarget.value })} onkeydown={(e) => e.stopPropagation()} aria-label="Message"></textarea>
              {#if k.protocol !== "http"}<span class="hint">\r \n \t \xHH stand for control bytes</span>{/if}
            {:else if a.kind.type === "capture"}
              {@const k = a.kind}
              {@const op = k.operation ?? { type: "startRecording" }}
              <select value={op.type} onchange={(e) => setCapture({ ...a, kind: k }, e.currentTarget.value)} aria-label="Capture">
                {#each CAPTURE_OPS as o (o.type)}<option value={o.type}>{o.label}</option>{/each}
              </select>
              {#if op.type === "startStream" || op.type === "stopStream"}
                <select value={op.target ?? ""} onchange={(e) => setCapture({ ...a, kind: k }, op.type, e.currentTarget.value)} aria-label="Stream target">
                  <option value="">Every target</option>
                  {#if op.target && !names.streamTargets?.has(op.target)}<option value={op.target}>{op.target}</option>{/if}
                  {#each choices.streamTargets as t (t.id)}<option value={t.id}>{t.name || "Target"}</option>{/each}
                </select>
              {/if}
            {:else if a.kind.type === "cantorTrack"}
              {@const k = a.kind}
              <select value={k.track ?? ""} onchange={(e) => setKind(a, { ...k, track: e.currentTarget.value })} aria-label="Backing track">
                {#if !k.track}<option value="">Choose a track…</option>{/if}
                {#if k.track && !names.cantorTracks?.has(k.track)}<option value={k.track}>{k.track} (missing)</option>{/if}
                {#each choices.cantorTracks as t (t.id)}<option value={t.id}>{t.name || t.id}</option>{/each}
              </select>
              <label class="hint"><input type="checkbox" checked={k.countIn !== false} onchange={(e) => setKind(a, { ...k, countIn: e.currentTarget.checked })} /> count it in (the track's own count-in, else the desk's click)</label>
              <span class="hint">Cantor | Live plays the set list from this track on</span>
            {/if}
            <div class="dl">
              <span>Delay</span>
              <Num value={a.delay ?? 0} min={0} max={MAX_DELAY} step={0.1} digits={3} unit="s" width={60} {disabled} label="Delay, seconds after the trigger (0–3600)" onchange={(v) => set(withDelay(a, v), "Change Action Delay")} />
              <span class="hint">after the trigger</span>
            </div>
          </div>
        {/if}
      </li>
    {/each}
  </ul>
</section>

{#if palette}
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div class="scrim" onclick={() => (palette = null)}>
    <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
    <div class="palette" role="dialog" aria-label="Action Palette" tabindex="-1" onclick={(e) => e.stopPropagation()} data-testid="action-palette">
      <div class="phead">
        <Search size={14} />
        <input use:focus bind:value={query} oninput={() => (hot = 0)} onkeydown={paletteKey} placeholder="Find an action (timer, look, stage only…)" aria-label="Find an action" />
      </div>
      <ul class="hits" role="listbox" aria-label="Actions">
        {#each found.slice(0, 200) as e, i (e.label)}
          <li role="option" aria-selected={i === hot} aria-disabled={e.disabled}>
            <button class:hot={i === hot} disabled={e.disabled} title={e.title} onmouseenter={() => (hot = i)} onclick={() => pick(e)}>
              <span class="pl">{e.label}</span>
              {#if e.disabled && e.title}<span class="why">{e.title}</span>{/if}
            </button>
          </li>
        {:else}
          <li class="none">No action matches “{query}”.</li>
        {/each}
      </ul>
    </div>
  </div>
{/if}

<style>
  .line {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }
  h4 {
    margin: 0;
    font-size: 12px;
    font-weight: 600;
    color: var(--text-strong);
  }
  .note {
    margin: 6px 0 0;
    color: var(--text-label);
    font-size: 11.5px;
    line-height: 1.45;
  }
  .ed select,
  .ed input[type="text"],
  .ed textarea {
    height: 28px;
    padding: 0 8px;
    background: var(--surface-raised);
    border: 1px solid var(--line);
    border-radius: var(--r);
    color: var(--text);
    font: inherit;
    font-size: 12.5px;
  }
  .ed textarea {
    height: auto;
    padding: 6px 8px;
  }
  .ed input[aria-invalid="true"] {
    border-color: var(--warn, #e0a030);
  }
  .check {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 12px;
  }
  .btns {
    display: inline-flex;
    gap: 4px;
  }
  ul {
    list-style: none;
    margin: 6px 0 0;
    padding: 0;
  }
  li {
    border: 1px solid var(--line);
    border-radius: 2px;
    background: var(--surface-panel);
    margin-bottom: 4px;
  }
  li.open {
    border-color: var(--accent);
  }
  li.off .sum {
    opacity: 0.5;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 3px 4px 3px 6px;
  }
  .sum {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    padding: 1px 4px;
    border: 0;
    background: transparent;
    color: var(--text);
    text-align: left;
  }
  .sum:disabled {
    cursor: default;
    color: var(--text-2);
  }
  .top {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 2px 6px;
  }
  .badge {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    padding: 0 5px;
    border: 1px solid var(--line-strong);
    border-radius: 8px;
    font-size: 10.5px;
    line-height: 15px;
    color: var(--text-2);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
    flex-shrink: 0;
  }
  .dl {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 12px;
    color: var(--text-2);
  }
  .kind {
    font-size: 11px;
    text-transform: uppercase;
    letter-spacing: 0.03em;
    color: var(--accent-ring);
  }
  .what {
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .tg {
    width: 22px !important;
    height: 22px !important;
  }
  .tg:disabled {
    opacity: 0.4;
  }
  .ed {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    padding: 6px 8px 8px;
    border-top: 1px solid var(--line);
  }
  .ed select {
    max-width: 100%;
  }
  .ed input[type="text"] {
    width: 80px;
  }
  .ed .wide,
  .ed input.wide[type="text"] {
    width: 100%;
    font: inherit;
  }
  textarea.wide {
    resize: vertical;
    font-family: var(--font-mono, monospace);
    font-size: 12px;
  }
  .hint {
    color: var(--text-meta);
    font-size: 11px;
  }
  .warn {
    color: var(--warn, #e0a030);
    font-size: 11px;
  }
  .tok {
    display: flex;
    align-items: center;
    gap: 6px;
    width: 100%;
  }
  .tok span {
    min-width: 60px;
    color: var(--text-2);
  }
  .tok input {
    flex: 1;
  }
  .targets {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 4px 10px;
  }
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 900;
    display: flex;
    justify-content: center;
    align-items: flex-start;
    padding-top: 12vh;
    background: rgb(0 0 0 / 0.35);
  }
  .palette {
    width: min(560px, calc(100vw - 32px));
    max-height: 60vh;
    display: flex;
    flex-direction: column;
    border: 1px solid var(--line-strong);
    border-radius: 10px;
    background: var(--surface-overlay);
    box-shadow: 0 16px 48px rgb(0 0 0 / 0.45);
    overflow: hidden;
  }
  .phead {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 10px 12px;
    border-bottom: 1px solid var(--line);
    color: var(--text-2);
  }
  .phead input {
    flex: 1;
    border: 0;
    background: transparent;
    color: var(--text-strong);
    font-size: 14px;
    outline: none;
  }
  .hits {
    margin: 0;
    padding: 4px;
    overflow-y: auto;
  }
  .hits li {
    border: 0;
    margin: 0;
    background: none;
  }
  .hits button {
    width: 100%;
    display: flex;
    align-items: baseline;
    gap: 10px;
    padding: 6px 10px;
    border: 0;
    border-radius: 6px;
    background: none;
    color: var(--text);
    text-align: left;
    font-size: 13px;
  }
  .hits button.hot {
    background: var(--accent-sel);
    color: var(--text-strong);
  }
  .hits button:disabled {
    color: var(--text-meta);
  }
  .why {
    margin-left: auto;
    font-size: 11px;
    color: var(--text-meta);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .hits .none {
    padding: 10px;
    color: var(--text-meta);
    font-size: 12px;
  }
</style>
