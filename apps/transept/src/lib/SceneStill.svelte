<script lang="ts">
  // A scene's thumbnail drawn by the engine (`GET /api/v1/transept/scenes/{id}/thumbnail`), for a
  // scene with no live multiview tile: asked for while on screen (./sceneThumb), each picture
  // loaded before it replaces the last; `children` (the scene drawn from its layers) until the
  // first one arrives, or while none can be had.
  import type { Snippet } from "svelte";
  import { session } from "./session.svelte";
  import { ThumbFetcher, ThumbPoller, thumbPath } from "./sceneThumb";

  let { id, look, children }: { id: string; /** The scene's look (`sceneLook`): a change asks again. */ look: string; children?: Snippet } = $props();

  let conn = $derived(session.conn);
  let on = $derived(!!conn && !!session.transept?.running && (session.server?.capabilities.includes("transeptThumbs") ?? false));
  let shown = $state<string | null>(null);
  let poller: ThumbPoller | null = null;

  function watch(node: HTMLElement) {
    if (!on) return;
    // Asked with its ETag: an unchanged picture is a 304, not a JPEG again.
    const f = new ThumbFetcher();
    let busy = false;
    let gone = false;
    const load = () => {
      const c = conn;
      if (!c || busy) return;
      busy = true;
      void f.load(c.rest.url(thumbPath(id), {}, true)).then((r) => {
        busy = false;
        // Not drawn (the engine stopped, the scene went): the scene's drawing until one is.
        if (!gone && conn === c && r !== "same") shown = f.url;
      });
    };
    const p = new ThumbPoller(load);
    poller = p;
    let inView = false;
    const update = () => p.visible(inView && document.visibilityState === "visible");
    const io = typeof IntersectionObserver === "function" ? new IntersectionObserver((es) => {
      inView = es.some((e) => e.isIntersecting);
      update();
    }) : null;
    if (io) io.observe(node);
    else {
      inView = true;
      update();
    }
    document.addEventListener("visibilitychange", update);
    return () => {
      io?.disconnect();
      document.removeEventListener("visibilitychange", update);
      p.stop();
      if (poller === p) poller = null;
      gone = true;
      shown = null;
      f.clear();
    };
  }

  // The scene changed: asked again once the edits settle.
  let lastLook: string | undefined;
  $effect(() => {
    const l = look;
    if (lastLook !== undefined && l !== lastLook) poller?.changed();
    lastLook = l;
  });
</script>

<span class="still">
  {@render children?.()}
  {#key `${id}:${on}`}
    <span class="watch" {@attach watch}></span>
  {/key}
  {#if on && shown}<img src={shown} alt="" draggable="false" />{/if}
</span>

<style>
  .still {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
  }
  .watch {
    position: absolute;
    inset: 0;
    pointer-events: none;
  }
  img {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
</style>
