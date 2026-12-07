<script lang="ts">
  // The vertical version on the Switcher page (while it is made). Switched on its own: a
  // compact 9:16 Preview and Program as live video (`vertPreview` / `vertProgram` on a video
  // socket of its own), the scene for its preview, "Match main", and its own Cut and Take.
  // Following program: its Program alone, larger, with a note (program's Cut and Take switch
  // it). Space and Enter stay the main program's.
  import { onMount } from "svelte";
  import VideoOff from "lucide-svelte/icons/video-off";
  import type { TranseptScene, TranseptVideoStream, VerticalStatus } from "$protocol";
  import Button from "@vesper/ui/Button.svelte";
  import Select from "@vesper/ui/Select.svelte";
  import { SESSION_HEADER } from "@vesper/client";
  import { session } from "./session.svelte";
  import { sceneName } from "./switcher";
  import { VideoClient } from "./videoClient.svelte";
  import { withSession } from "./video";
  import * as v from "./verticalActions";
  import { verticalFollows } from "./vertical";

  let {
    vertical,
    scenes,
    mainPreview,
    enabled,
    hasVideo,
  }: {
    vertical: VerticalStatus;
    scenes: readonly TranseptScene[];
    /** The main bus's preview scene ("Match main" puts it on the vertical preview). */
    mainPreview: string | undefined;
    enabled: boolean;
    hasVideo: boolean;
  } = $props();

  let sw = $derived(vertical.switcher);
  let follows = $derived(verticalFollows({ vertical }));
  let off = $derived(!enabled || !sw);
  let video = $state.raw<VideoClient | null>(null);

  onMount(() => {
    const conn = session.conn;
    if (!conn || !hasVideo) return;
    const url = () => withSession(conn.rest.url("/transept/video", {}, true), conn.rest.sessionHeader()[SESSION_HEADER]);
    const c = new VideoClient(url, verticalFollows({ vertical }) ? ["vertProgram"] : ["vertPreview", "vertProgram"]);
    video = c;
    c.start();
    return () => c.stop();
  });

  const options = $derived(scenes.map((s) => ({ value: s.id, label: s.name })));
</script>

{#snippet tile(stream: Extract<TranseptVideoStream, "vertPreview" | "vertProgram">, tag: string, scene: string | undefined)}
  {@const view = video?.view(stream) ?? null}
  {@const reason = hasVideo ? (view?.error ?? null) : "No video from this server"}
  <figure class="tile {stream}" data-testid={`monitor-${stream}`}>
    <figcaption><span class="tag">{tag}</span><span class="nm" title={sceneName(scenes, scene)}>{sceneName(scenes, scene)}</span></figcaption>
    <div class="screen">
      {#if video}
        <canvas
          {@attach (node: HTMLCanvasElement) => {
            video?.attach(stream, node);
            return () => video?.attach(stream, null);
          }}
          class:hidden={!view?.live || !!reason}
          aria-label={`Vertical ${tag.toLowerCase()}: ${sceneName(scenes, scene)}`}
        ></canvas>
      {/if}
      {#if reason}
        <div class="why" role="status"><VideoOff size={16} strokeWidth={1.8} aria-hidden="true" /><span>{reason}</span></div>
      {:else if !view?.live}
        <div class="why quiet" role="status">Waiting…</div>
      {/if}
    </div>
  </figure>
{/snippet}

<section class="vpair" aria-label="Vertical version" data-testid="vertical-pair">
  <div class="head">
    <h2>Vertical</h2>
    <span class="ratio">9:16</span>
    {#if sw?.inTransition}<span class="prog">{Math.round((sw.position ?? 0) * 100)}%</span>{/if}
  </div>
  {#if follows}
    <div class="tiles one">
      {@render tile("vertProgram", "PGM", sw?.program)}
    </div>
    <p class="follow" data-testid="vertical-follows">Follows program, cropped to the centre. Program's Cut and Take switch it.</p>
  {:else}
  <div class="tiles">
    {@render tile("vertPreview", "PVW", sw?.preview)}
    {@render tile("vertProgram", "PGM", sw?.program)}
  </div>
  <Select label="Vertical preview" options={options} value={sw?.preview ?? ""} disabled={off} onchange={(id) => void v.verticalPreview(id)} data-testid="vertical-preview-pick" />
  <Button size="sm" disabled={off || !mainPreview || mainPreview === sw?.preview} onclick={() => mainPreview && void v.verticalPreview(mainPreview)} title="Put main's preview scene on the vertical preview">
    Match main
  </Button>
  <div class="buttons">
    <Button size="sm" disabled={off} onclick={() => void v.verticalCut()} data-testid="vertical-cut">Cut</Button>
    <Button size="sm" variant="primary" disabled={off || sw?.inTransition} onclick={() => void v.verticalTake()} data-testid="vertical-take">Take</Button>
  </div>
  {/if}
</section>

<style>
  .vpair {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 12px 10px;
    min-width: 0;
    min-height: 0;
    background: var(--surface-panel);
    border-left: 1px solid var(--line);
  }
  .head {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  h2 {
    margin: 0;
    font-size: var(--fs-xs);
    font-weight: 600;
    letter-spacing: var(--label-tracking);
    text-transform: uppercase;
    color: var(--text-label);
  }
  .ratio {
    padding: 0 5px;
    border-radius: var(--r-xs);
    border: 1px solid #8a7cf0;
    color: #8a7cf0;
    font-size: var(--fs-xs);
    font-weight: 700;
  }
  .prog {
    margin-left: auto;
    color: var(--text-label);
    font-size: var(--fs-xs);
  }
  .tiles {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 6px;
    align-items: start;
  }
  .tiles.one {
    grid-template-columns: minmax(0, 0.62fr);
    justify-content: center;
  }
  .follow {
    margin: 0;
    color: var(--text-2);
    font-size: var(--fs-xs);
    line-height: 1.4;
  }
  figure {
    margin: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
  }
  figcaption {
    display: flex;
    align-items: center;
    gap: 4px;
    min-width: 0;
    font-size: var(--fs-xs);
  }
  .tag {
    flex: none;
    padding: 0 4px;
    border-radius: var(--r-xs);
    color: #fff;
    font-weight: 800;
    background: #1e6b3a;
  }
  .vertProgram .tag {
    background: #b8323a;
  }
  .nm {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-2);
  }
  .screen {
    position: relative;
    width: 100%;
    aspect-ratio: 9 / 16;
    max-height: 100%;
    overflow: hidden;
    border-radius: var(--r-xs);
    background: #000;
    box-shadow: 0 0 0 2px var(--ok);
  }
  .vertProgram .screen {
    box-shadow: 0 0 0 2px var(--danger);
  }
  canvas {
    display: block;
    width: 100%;
    height: 100%;
    object-fit: contain;
  }
  canvas.hidden {
    visibility: hidden;
  }
  .why {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 6px;
    padding: 0 8%;
    text-align: center;
    color: var(--text-2);
    font-size: var(--fs-xs);
  }
  .why.quiet {
    color: var(--text-faint);
  }
  .buttons {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 6px;
  }
  .vpair :global(.ui-select) {
    width: 100%;
    min-width: 0;
  }
</style>
