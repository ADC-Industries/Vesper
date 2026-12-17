<script lang="ts">
  // One input in the Library's Inputs tab: its picture (cut from the multiview while a tile
  // shows it), its problem, what it is, the scenes and global layers that show it, and (admins)
  // Edit and Remove; a title's lines can be changed live by operators too.
  import AlertTriangle from "lucide-svelte/icons/triangle-alert";
  import Pencil from "lucide-svelte/icons/pencil";
  import Trash from "lucide-svelte/icons/trash-2";
  import Type from "lucide-svelte/icons/type";
  import Loader from "lucide-svelte/icons/loader-circle";
  import Button from "@vesper/ui/Button.svelte";
  import { errorText } from "@vesper/client";
  import type { ScreenEntry, TranseptCameraEntry, TranseptInputEntry, TranseptScene, SceneLayer, MultiviewTile } from "$protocol";
  import * as lib from "./libraryActions";
  import { session } from "./session.svelte";
  import { INPUT_KIND_LABEL, inputDetail, inputUses, layerName, tileFor, type LibraryRights } from "./library";
  import type { VideoClient } from "./videoClient.svelte";
  import Thumb from "./Thumb.svelte";
  import InputIcon from "./InputIcon.svelte";
  import { tallyOf } from "./switcher";

  let {
    input,
    inputs,
    cameras,
    scenes,
    globals,
    multiview,
    screens,
    client,
    rights,
    onedit,
    onremoved,
    onopenscene,
  }: {
    input: TranseptInputEntry;
    inputs: TranseptInputEntry[];
    cameras: TranseptCameraEntry[];
    scenes: TranseptScene[];
    globals: SceneLayer[];
    multiview: MultiviewTile[];
    screens: ScreenEntry[];
    client: VideoClient | null;
    rights: LibraryRights;
    onedit: () => void;
    onremoved: () => void;
    onopenscene: (id: string) => void;
  } = $props();

  let uses = $derived(inputUses(input.id, scenes, globals));
  let removeError = $state<string | null>(null);
  let removing = $state(false);
  let confirming = $state(false);

  // A title's live text.
  let text = $state("");
  let subtext = $state("");
  let textBusy = $state(false);
  let textError = $state<string | null>(null);
  let shownFor = "";
  $effect.pre(() => {
    // Reset the fields when another input is shown or the server's text changes (not while typing it).
    const s = input.source;
    const key = `${input.id}|${s.kind === "title" ? `${s.title.text}\u0000${s.title.subtext}` : ""}`;
    if (key !== shownFor && !textBusy) {
      shownFor = key;
      text = s.kind === "title" ? s.title.text : "";
      subtext = s.kind === "title" ? s.title.subtext : "";
      textError = null;
    }
  });
  $effect.pre(() => {
    void input.id;
    removeError = null;
    confirming = false;
  });

  let textDirty = $derived(input.source.kind === "title" && (text !== input.source.title.text || subtext !== input.source.title.subtext));

  async function sendText(e: SubmitEvent) {
    e.preventDefault();
    if (!textDirty || textBusy) return;
    textBusy = true;
    textError = null;
    try {
      await lib.setTitleText(input.id, { text, subtext });
    } catch (err) {
      textError = errorText(err);
    } finally {
      textBusy = false;
    }
  }

  async function remove() {
    if (!confirming) return void (confirming = true);
    removing = true;
    removeError = null;
    try {
      await lib.removeInput(input.id);
      onremoved();
    } catch (err) {
      removeError = errorText(err);
      confirming = false;
    } finally {
      removing = false;
    }
  }

  const names = $derived({ cameras, inputs, scenes });

  // A still's image name, from the media library.
  let media = $state.raw(new Map<string, string>());
  $effect(() => {
    const s = input.source;
    const conn = session.conn;
    if (s.kind !== "still" || !conn || media.has(s.media)) return;
    void conn.rest.media(s.media).then(
      (m) => (media = new Map(media).set(s.media, m.asset.name ?? "Image")),
      () => {},
    );
  });
</script>

<div class="view" data-testid="input-view">
  <div class="head">
    <div class="titles">
      <h1>{input.name}</h1>
      <p class="kind"><InputIcon kind={input.source.kind} size={14} />{INPUT_KIND_LABEL[input.source.kind]} · {inputDetail(input.source, { cameras, screens, media })}</p>
    </div>
    {#if rights.edit || (rights.scenes && input.source.kind === "title")}
      <Button icon={Pencil} onclick={onedit}>Edit</Button>
      <Button variant={confirming ? "danger" : "secondary"} icon={Trash} disabled={removing} onclick={() => void remove()} data-testid="remove-input">
        {confirming ? "Remove for good" : "Remove"}
      </Button>
      {#if confirming}<Button onclick={() => (confirming = false)}>Keep</Button>{/if}
    {/if}
  </div>
  {#if removeError}
    <p class="error" role="alert" data-testid="input-in-use"><AlertTriangle size={16} aria-hidden="true" /><span>{removeError}</span></p>
  {/if}
  {#if input.problem}
    <p class="problem" role="status"><AlertTriangle size={16} aria-hidden="true" /> {input.problem}</p>
  {/if}

  <div class="body">
    <div class="pic">
      <Thumb {client} tile={tileFor("input", input.id, multiview)} label={`${input.name}: picture`} tally={tallyOf([input.id], session.transept?.switcher)}>
        {#if input.source.kind === "colour"}
          <span class="swatch" style:background={input.source.colour}></span>
        {:else if input.source.kind === "title"}
          {@const tt = input.source.title}
          <span class="tprev {tt.style}"><span class="tband" style:color={tt.colour ?? "#fff"}><b>{tt.text || "Text"}</b>{#if tt.subtext}<small>{tt.subtext}</small>{/if}</span></span>
        {:else if input.source.kind === "still"}
          <img class="still" src={session.conn?.rest.mediaThumbnailUrl(input.source.media, 640)} alt="" />
        {:else}
          <span class="nopic"><InputIcon kind={input.source.kind} size={28} /><span>{multiview.length ? "Not in the multiview now" : "The picture shows here while the switcher runs"}</span></span>
        {/if}
      </Thumb>
    </div>
    <div class="side">
      {#if input.source.kind === "title"}
        <form class="card" onsubmit={sendText} data-testid="title-text">
          <h2 class="label"><Type size={14} aria-hidden="true" /> Title text, live</h2>
          <input type="text" aria-label="Text" maxlength={200} bind:value={text} disabled={!rights.live} placeholder="Text" />
          <input type="text" aria-label="Second line" maxlength={200} bind:value={subtext} disabled={!rights.live} placeholder="Second line (empty: none)" />
          {#if textError}<p class="err" role="alert">{textError}</p>{/if}
          <div class="row">
            <span class="quiet">{rights.live ? "Changes on air at once wherever it shows." : "Operators and admins change it."}</span>
            <Button type="submit" variant="primary" size="sm" disabled={!rights.live || !textDirty || textBusy}>
              {#if textBusy}<Loader size={14} class="spin" />{/if} Update
            </Button>
          </div>
        </form>
      {/if}
      <section class="card">
        <h2 class="label">Used in</h2>
        {#if uses.scenes.length === 0 && uses.globals.length === 0}
          <p class="quiet">No scene shows it yet. Add it to a scene as a layer.</p>
        {:else}
          <ul>
            {#each uses.scenes as s (s.id)}
              <li><button type="button" class="link" onclick={() => onopenscene(s.id)}>{s.name}</button><span class="quiet">scene</span></li>
            {/each}
            {#each uses.globals as g (g.id)}
              <li><span>{layerName(g, names)}</span><span class="quiet">global layer</span></li>
            {/each}
          </ul>
        {/if}
      </section>
    </div>
  </div>
</div>

<style>
  .view {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 16px 20px;
    overflow: auto;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .titles {
    flex: 1;
    min-width: 0;
  }
  h1 {
    margin: 0 0 2px;
    font-size: 20px;
    font-weight: 800;
  }
  .kind {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 0;
    color: var(--text-meta);
    font-size: var(--fs-sm);
  }
  .body {
    display: grid;
    grid-template-columns: minmax(0, 1fr) clamp(260px, 26vw, 360px);
    gap: 16px;
    align-items: start;
  }
  .pic {
    max-width: 1100px;
  }
  .pic :global(.thumb) {
    border: 1px solid var(--line);
  }
  .swatch {
    position: absolute;
    inset: 0;
  }
  .still {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: contain;
  }
  .nopic {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    font-size: var(--fs-sm);
  }
  .tprev {
    position: absolute;
    inset: 0;
    background: linear-gradient(160deg, #2e3a30, #1b1d22);
  }
  .tband {
    position: absolute;
    display: flex;
    flex-direction: column;
    padding: 1.5% 3%;
    background: rgba(12, 13, 16, 0.78);
    font-size: clamp(12px, 2vw, 28px);
  }
  .tband small {
    font-size: 0.6em;
    opacity: 0.85;
  }
  .lowerThird .tband {
    left: 6%;
    bottom: 12%;
  }
  .centre .tband {
    left: 50%;
    top: 50%;
    transform: translate(-50%, -50%);
    align-items: center;
  }
  .top .tband {
    left: 0;
    right: 0;
    top: 0;
    align-items: center;
  }
  .side {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .card {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 12px;
    border-radius: var(--r-card);
    background: var(--surface-panel);
    border: 1px solid var(--line);
  }
  .label {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 0;
    font-size: var(--fs-xs);
    font-weight: 600;
    letter-spacing: var(--label-tracking);
    text-transform: uppercase;
    color: var(--text-label);
  }
  .row {
    display: flex;
    align-items: center;
    gap: 8px;
    justify-content: space-between;
  }
  .quiet {
    margin: 0;
    color: var(--text-faint);
    font-size: var(--fs-sm);
  }
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  li {
    display: flex;
    justify-content: space-between;
    gap: 8px;
  }
  .link {
    border: 0;
    background: none;
    padding: 0;
    color: var(--accent-link);
    font: inherit;
    cursor: pointer;
  }
  .error,
  .problem {
    display: flex;
    align-items: flex-start;
    gap: 8px;
    margin: 0;
    padding: 8px 10px;
    border-radius: var(--r);
    line-height: 1.45;
  }
  .error {
    color: var(--danger-text);
    background: var(--danger-soft);
    border: 1px solid rgba(240, 107, 107, 0.4);
  }
  .problem {
    background: var(--surface-raised);
    border: 1px solid var(--line);
    color: var(--text-2);
  }
  .err {
    margin: 0;
    color: var(--danger-text);
    font-size: var(--fs-sm);
  }
</style>
