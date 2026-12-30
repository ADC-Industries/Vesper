<script lang="ts">
  // The Library's video, to look at: its preview copy when the Codex has one (marked "Preview
  // copy"), else the original (previewCopy.ts says why). Nothing loads until Play: until then the
  // thumbnail with a Play button. Outputs always play the original.
  import Play from "lucide-svelte/icons/play";
  import type { Connection } from "@vesper/client";
  import type { CollectionMedia } from "$protocol";
  import { CodexClient, assetBlob } from "../../server/codex";
  import { hasPreviewCopy, libraryItemId, videoSource } from "./previewCopy";

  let { conn, media, poster }: { conn: Connection; media: CollectionMedia; poster: string | null } = $props();

  let codex = $derived(new CodexClient(conn.rest));
  let item = $derived(libraryItemId(media.asset));
  let preview = $derived(item ? codex.libraryPreviewUrl(item) : null);
  let original = $derived.by(() => {
    const b = assetBlob(media.asset);
    return b ? codex.blobUrl(b.sha256, b.ext) : null;
  });

  // Whether the Codex has a copy (asked again when the item's revision changes; no answer
  // within PREVIEW_ASK_MS: Play takes the original).
  let hasCopy = $state<boolean | null>(null);
  // (The ID and revision alone: the list is read again while files come back from the cloud,
  // which must not stop a video being watched.)
  let assetId = $derived(media.asset.id);
  let revision = $derived(media.revision);
  $effect(() => {
    const url = preview;
    void revision;
    hasCopy = null;
    if (!url) return;
    const ctl = new AbortController();
    void hasPreviewCopy(url, fetch, ctl.signal).then((ok) => {
      if (!ctl.signal.aborted) hasCopy = ok;
    });
    return () => ctl.abort();
  });
  let source = $derived(videoSource(original, preview, hasCopy));

  // The player comes only with Play (another video picked: its poster again).
  let playing = $state(false);
  $effect(() => {
    void assetId;
    playing = false;
  });
</script>

{#if source && playing}
  <!-- svelte-ignore a11y_media_has_caption -->
  <video src={source.src} poster={poster ?? undefined} controls autoplay data-testid="media-video"></video>
{:else if poster}
  <img src={poster} alt="" draggable="false" />
{/if}
{#if source && !playing}
  <button type="button" class="play" aria-label={source.copy ? "Play the preview copy" : "Play"} onclick={() => (playing = true)}><Play size={26} aria-hidden="true" /></button>
{/if}
{#if source?.copy}<span class="copy" title="A small copy made by the Codex for looking at it. Outputs play the original.">Preview copy</span>{/if}

<style>
  video,
  img {
    width: 100%;
    height: 100%;
    object-fit: contain;
    display: block;
    background: #000;
  }
  .play {
    position: absolute;
    left: 50%;
    top: 50%;
    transform: translate(-50%, -50%);
    width: 64px;
    height: 64px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    padding: 0 0 0 4px;
    border: 1px solid var(--line-strong);
    background: rgba(0, 0, 0, 0.55);
    color: #fff;
    cursor: pointer;
  }
  .play:hover {
    background: rgba(0, 0, 0, 0.75);
  }
  .copy {
    position: absolute;
    right: 12px;
    top: 12px;
    padding: 3px 9px;
    border-radius: 4px;
    background: rgba(0, 0, 0, 0.62);
    color: var(--text-strong);
    border: 1px solid var(--line-strong);
    font-size: var(--fs-sm);
    font-weight: 600;
    pointer-events: none;
  }
</style>
