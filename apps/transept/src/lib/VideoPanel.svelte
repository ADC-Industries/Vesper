<script lang="ts">
  // Preview or Program: the tag and the scene's name over the live picture (a canvas the video
  // client draws on), with the engine's reason when the stream has no pictures, Fade to black
  // shown on Program, and how the picture comes ("IDN media" or "web previews") with its age.
  import type { Snippet } from "svelte";
  import type { TranseptVideoStream } from "$protocol";
  import VideoOff from "lucide-svelte/icons/video-off";
  import type { VideoClient } from "./videoClient.svelte";

  let {
    client,
    stream,
    tag,
    name,
    sub = "",
    faded = false,
    fadeLevel = 0,
    unavailable = null,
    note = "",
    overlay,
    children,
  }: {
    client: VideoClient | null;
    stream: Extract<TranseptVideoStream, "program" | "preview">;
    tag: string;
    name: string;
    sub?: string;
    /** Fade to black is on (Program). */
    faded?: boolean;
    /** How far it is faded, 0–1. */
    fadeLevel?: number;
    /** Why there is no video at all (the server has no video socket). */
    unavailable?: string | null;
    /** A note at the heading's end (Program: "CC on"). */
    note?: string;
    /** Drawn over the picture (Program: the closed captions going out). */
    overlay?: Snippet;
    children?: Snippet;
  } = $props();

  let view = $derived(client?.view(stream) ?? null);
  let reason = $derived(unavailable ?? view?.error ?? null);

  function canvas(node: HTMLCanvasElement) {
    client?.attach(stream, node);
    return () => client?.attach(stream, null);
  }
</script>

<section class="monitor {stream}" aria-label={tag === "PROGRAM" ? "Program" : "Preview"} data-testid={`monitor-${stream}`}>
  <div class="head">
    <span class="tag">{tag}</span>
    <span class="name" title={name}>{name}</span>
    <span class="spacer"></span>
    {#if sub}<span class="sub">{sub}</span>{/if}
    {#if note}<span class="note" data-testid={`monitor-note-${stream}`}>{note}</span>{/if}
    {#if client && view?.live}
      <!-- For support: how the picture comes (IDN media or the web previews) and its age. -->
      <span class="via" title={client.transportNote ?? ""} data-testid={`monitor-via-${stream}`}
        >{client.transportLabel}{view.latencyMs !== null ? ` · ${view.latencyMs} ms` : ""}</span
      >
    {/if}
  </div>
  <div class="screen-box">
    <div class="screen">
      {#if client}<canvas {@attach canvas} class:hidden={!view?.live || !!reason} aria-label={`${tag === "PROGRAM" ? "Program" : "Preview"}: ${name}`}></canvas>{/if}
      {#if reason}
        <div class="why" role="status"><VideoOff size={20} strokeWidth={1.8} aria-hidden="true" /><span>{reason}</span></div>
      {:else if !view?.live}
        <div class="why quiet" role="status"><span>Waiting for the picture…</span></div>
      {/if}
      {@render overlay?.()}
      {#if faded}
        <span class="ftb" style:opacity={0.35 + 0.65 * fadeLevel} aria-hidden="true">FADED TO BLACK</span>
      {/if}
    </div>
  </div>
  {@render children?.()}
</section>

<style>
  .monitor {
    flex: 1;
    min-width: 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 12px;
    background: var(--surface-panel);
  }
  .monitor.program {
    background: var(--surface-app);
  }
  .head {
    flex: none;
    display: flex;
    align-items: center;
    gap: 10px;
    height: 26px;
    min-width: 0;
  }
  .tag {
    flex: none;
    padding: 2px 8px;
    border-radius: var(--r-xs);
    color: #fff;
    font-size: var(--fs-xs);
    font-weight: 800;
    letter-spacing: 0.06em;
    background: #1e6b3a;
  }
  .program .tag {
    background: #b8323a;
  }
  .name {
    font-weight: 700;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .spacer {
    flex: 1;
  }
  .sub {
    color: var(--text-label);
    font-size: var(--fs-sm);
    white-space: nowrap;
  }
  .note {
    flex: none;
    padding: 1px 7px;
    border-radius: var(--r-pill);
    border: 1px solid var(--line-strong);
    color: var(--text-2);
    font-size: var(--fs-xs);
    font-weight: 700;
    white-space: nowrap;
  }
  .via {
    flex: none;
    color: var(--text-label);
    font-size: var(--fs-xs);
    white-space: nowrap;
  }
  .screen-box {
    flex: 1;
    min-height: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    container-type: size;
  }
  .screen {
    position: relative;
    width: min(100cqw, calc(100cqh * 16 / 9));
    aspect-ratio: 16 / 9;
    overflow: hidden;
    border-radius: var(--r);
    background: #000;
    box-shadow: 0 0 0 2px var(--ok);
  }
  .program .screen {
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
    gap: 8px;
    padding: 0 10%;
    text-align: center;
    color: var(--text-2);
    font-size: var(--fs-sm);
  }
  .why.quiet {
    color: var(--text-faint);
  }
  .ftb {
    position: absolute;
    top: 10px;
    left: 50%;
    transform: translateX(-50%);
    padding: 3px 10px;
    border-radius: var(--r-xs);
    background: rgba(0, 0, 0, 0.7);
    border: 1px solid var(--danger);
    color: #fff;
    font-size: var(--fs-xs);
    font-weight: 800;
    letter-spacing: 0.08em;
  }
</style>
