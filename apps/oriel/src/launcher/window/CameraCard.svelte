<script lang="ts">
  // Vesper Camera: a webcam on this PC that shows one of the site's pictures. The switch, what to
  // show, and one line that says how it stands or what to do.
  import Webcam from "lucide-svelte/icons/webcam";
  import { onMount } from "svelte";
  import { CameraUi, cameraChoices, cameraFixed, cameraLine } from "../camera.svelte";
  import type { LauncherState } from "../state.svelte";

  let { st }: { st: LauncherState } = $props();
  // svelte-ignore state_referenced_locally
  const cam = new CameraUi(st.api);
  onMount(() => {
    cam.open();
    return () => cam.close();
  });
  let v = $derived(cam.view);
  let line = $derived(v && cameraLine(v));
  let choices = $derived(v ? cameraChoices(v) : []);

  async function choose(el: HTMLSelectElement) {
    await cam.change({ picture: el.value });
    // (Refused: back to the one it shows.)
    el.value = cam.view?.picture?.id ?? "";
  }
</script>

{#if v && line}
  <section class="camera" aria-labelledby="camera-name" data-testid="camera" data-state={v.unsupported ? "unsupported" : v.state}>
    <span class="pic" aria-hidden="true"><Webcam size={19} /></span>
    <span class="txt"><strong id="camera-name">Vesper Camera</strong><span class="what">A webcam for video calls. Picture only, no sound.</span></span>
    {#if !v.unsupported && choices.length}
      <label class="show"
        ><span>What to show</span>
        <select class="field" data-act="camera-picture" disabled={cam.busy} value={v.picture?.id ?? ""} onchange={(e) => void choose(e.currentTarget)}>
          {#if !v.picture}<option value="" disabled>Choose…</option>{/if}
          {#each choices as p (p.id)}<option value={p.id}>{p.name}</option>{/each}
        </select></label
      >
    {/if}
    <button type="button" role="switch" class="switch" aria-checked={v.on} aria-labelledby="camera-name" data-act="camera-switch" disabled={cam.busy || cameraFixed(v)} onclick={() => void cam.change({ on: !v.on })}
      ><span class="knob" aria-hidden="true"></span></button
    >
    <div class="line" role="status" data-testid="camera-line">
      <span class="dot {line.tone}" aria-hidden="true"></span>
      <span class="grow" class:c-bad={line.tone === "bad"}>{line.text}</span>
      {#if v.on && v.retry}<button type="button" class="btn sm" data-act="camera-retry" disabled={cam.busy} onclick={() => void cam.change({ on: true })}>Try again</button>{/if}
    </div>
    {#if v.on && v.state === "problem" && v.detail}
      <details><summary>Details for support</summary><div class="details">{v.detail}</div></details>
    {/if}
    {#if cam.failed}<p class="c-bad failed" role="alert">{cam.failed}</p>{/if}
  </section>
{/if}

<style>
  .camera {
    flex: none;
    display: grid;
    grid-template-columns: 34px minmax(0, 1fr) auto auto;
    align-items: center;
    gap: 8px 12px;
    padding: 9px 12px;
    border-radius: 10px;
    background: var(--panel);
    border: 1px solid var(--line);
  }
  .pic {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 34px;
    height: 34px;
    border-radius: 8px;
    background: var(--raised);
    color: var(--text-2);
  }
  .txt {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .what,
  .show {
    font-size: 12.5px;
    color: var(--label);
  }
  .show {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }
  .show .field {
    width: 190px;
    color: var(--text);
  }
  .line,
  details,
  .failed {
    grid-column: 2 / -1;
    margin: 0;
    font-size: 12.5px;
  }
  .line {
    display: flex;
    align-items: baseline;
    gap: 8px;
    overflow-wrap: anywhere;
  }
  .line .btn {
    align-self: center;
  }
  summary {
    color: var(--label);
    cursor: pointer;
  }
  .details {
    margin-top: 6px;
  }
  .switch {
    grid-column: 4;
    grid-row: 1;
  }
  /* A narrow window: the list under the name. */
  @media (max-width: 600px) {
    .show {
      grid-column: 2 / -1;
      grid-row: 2;
    }
    .show .field {
      flex: 1;
      min-width: 0;
      width: auto;
    }
  }
</style>
