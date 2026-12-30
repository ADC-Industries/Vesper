<script lang="ts">
  // The Config page from the owner's design (TranseptConfig): the sections on the left, the
  // section's title with Transept at a glance, the "locked while live" banner, the section.
  import Monitor from "lucide-svelte/icons/monitor";
  import Circle from "lucide-svelte/icons/circle";
  import Radio from "lucide-svelte/icons/radio";
  import Video from "lucide-svelte/icons/video";
  import Volume2 from "lucide-svelte/icons/volume-2";
  import Captions from "lucide-svelte/icons/captions";
  import Keyboard from "lucide-svelte/icons/keyboard";
  import type { IconComponent } from "@vesper/ui";
  import { unsaved } from "./unsaved.svelte";
  import { session } from "./session.svelte";
  import { CONFIG_SECTIONS, cantSwitch, formatText, type ConfigSection } from "./logic";
  import { cameraStatus } from "./switcher";
  import ConfigCameras from "./ConfigCameras.svelte";
  import ConfigCaptions from "./ConfigCaptions.svelte";
  import ConfigControllers from "./ConfigControllers.svelte";
  import { controllers } from "./controllers.svelte";
  import ConfigOutput from "./ConfigOutput.svelte";
  import ConfigSound from "./ConfigSound.svelte";
  import ConfigRecording from "./ConfigRecording.svelte";
  import ConfigStreaming from "./ConfigStreaming.svelte";
  import { output } from "./output.svelte";
  import { streams } from "./streams.svelte";
  import { configLock, liveIds } from "./streams";

  const ICONS: Record<ConfigSection, IconComponent> = { output: Monitor, recording: Circle, streaming: Radio, sound: Volume2, cameras: Video, captions: Captions, controllers: Keyboard };

  let t = $derived(session.transept);
  let cameras = $derived(t?.cameras ?? []);
  let section = $derived(CONFIG_SECTIONS.find((s) => s.id === session.configSection) ?? CONFIG_SECTIONS.find((s) => s.id === "cameras")!);
  let answering = $derived(cameras.filter((c) => cameraStatus(c.status).status === "ok").length);
  let failing = $derived(cameras.filter((c) => cameraStatus(c.status).status === "error").length);

  /**
   * Why the section can't (all) change now: while something streams or records (the streams'
   * `busy`), else the server's last refusal of a format change (409) on Output.
   */
  let lockText = $derived(configLock(section.id, streams.status) ?? (section.id === "output" ? output.lock : null));
  let destinations = $derived(streams.settings?.destinations ?? []);

  function hint(id: ConfigSection): string {
    if (id === "cameras") return cameras.length ? String(cameras.length) : "None";
    if (id === "output") return t ? formatText(t.format) : "";
    if (id === "sound") return t ? String(t.streamMix.sources.length) : "";
    if (id === "captions") return !t?.captions || t.captions.settings.mode === "off" ? "Off" : t.captions.on ? "On" : "Set up";
    if (id === "streaming") return streams.settings ? (destinations.length ? String(destinations.length) : "None") : "";
    if (id === "recording") return streams.settings ? streams.settings.recording.container.toUpperCase() : "";
    if (id === "controllers") return controllers.available ? String(controllers.snapshot.decks.length + controllers.snapshot.midi.length || "None") : "";
    return "";
  }

  let glance = $derived([
    { k: "Format", v: t ? formatText(t.runningFormat ?? t.format) : "…", dot: "var(--accent-ring)" },
    { k: "Engine", v: t?.running ? "running" : cantSwitch(t) === "The switcher is starting" ? "starting" : "stopped", dot: t?.running ? "var(--ok)" : "var(--danger)" },
    ...(streams.status
      ? [
          { k: "Stream", v: liveIds(streams.status).size ? "live" : "off air", dot: liveIds(streams.status).size ? "#e5484d" : "var(--off)" },
          { k: "Recording", v: streams.status.recording ? (streams.status.recording.paused ? "paused" : "on") : "off", dot: streams.status.recording ? "#e5484d" : "var(--off)" },
        ]
      : []),
    {
      k: "Cameras",
      v: cameras.length ? `${answering} of ${cameras.length} ready` : "none",
      dot: failing ? "var(--danger)" : cameras.length ? "var(--ok)" : "var(--off)",
    },
  ]);
</script>

<section class="config" aria-label="Config" data-testid="page-config">
  <nav aria-label="Config sections">
    {#each CONFIG_SECTIONS as s (s.id)}
      {@const Icon = ICONS[s.id]}
      <button
        type="button"
        aria-current={s.id === section.id ? "page" : undefined}
        class:on={s.id === section.id}
        onclick={() => s.id !== section.id && unsaved.leave(() => (session.configSection = s.id))}
        data-testid={`section-${s.id}`}
      >
        <Icon size={18} strokeWidth={1.8} aria-hidden="true" /><span class="nm">{s.label}</span><span class="hint">{hint(s.id)}</span>
      </button>
    {/each}
  </nav>
  <main>
    <div class="inner">
      <div class="head">
        <div class="titles">
          <h1>{section.label}</h1>
          <p class="sub">{section.sub}</p>
        </div>
        <div class="glance" aria-label="Transept at a glance">
          {#each glance as g (g.k)}
            <span class="chip"><span class="dot" style:background={g.dot} aria-hidden="true"></span><span class="k">{g.k}</span><span class="v">{g.v}</span></span>
          {/each}
        </div>
      </div>
      {#if lockText}
        <div class="lock" role="status" data-testid="config-lock">{lockText}</div>
      {/if}
      {#if section.id === "cameras"}
        <ConfigCameras />
      {:else if section.id === "output"}
        <ConfigOutput />
      {:else if section.id === "sound"}
        <ConfigSound />
      {:else if section.id === "controllers"}
        <ConfigControllers />
      {:else if section.id === "captions"}
        <ConfigCaptions />
      {:else if section.id === "streaming"}
        <ConfigStreaming />
      {:else}
        <ConfigRecording />
      {/if}
    </div>
  </main>
</section>

<style>
  .config {
    flex: 1;
    min-height: 0;
    display: flex;
    background: var(--surface-app);
  }
  nav {
    flex: 0 0 240px;
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 12px;
    background: var(--surface-sunk);
    border-right: 1px solid var(--surface-raised);
  }
  nav button {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 10px 12px;
    border: 0;
    border-radius: var(--r);
    background: transparent;
    color: var(--text-label);
    text-align: left;
    font-size: var(--fs);
    font-weight: 600;
  }
  nav button:hover:not(.on) {
    background: var(--surface-panel);
    color: var(--text);
  }
  nav button.on {
    background: var(--accent-sel-2);
    color: var(--text-strong);
  }
  .nm {
    flex: 1;
  }
  .hint {
    font-size: var(--fs-xs);
    font-weight: 500;
    color: var(--text-meta);
  }
  main {
    flex: 1;
    min-width: 0;
    overflow: auto;
    padding: 16px 24px 24px;
  }
  .inner {
    display: flex;
    flex-direction: column;
    gap: 14px;
    max-width: 1200px;
  }
  .head {
    display: flex;
    align-items: flex-end;
    gap: 16px;
    flex-wrap: wrap;
  }
  .titles {
    flex: 1;
    min-width: 300px;
  }
  h1 {
    margin: 0 0 4px;
    font-size: 22px;
    font-weight: 800;
  }
  .sub {
    margin: 0;
    font-size: var(--fs-sm);
    color: var(--text-meta);
    line-height: 1.45;
  }
  .glance {
    display: flex;
    gap: 6px;
    flex-wrap: wrap;
  }
  .chip {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 5px 10px;
    border-radius: var(--r-pill);
    background: var(--surface-panel);
    border: 1px solid var(--line);
    font-size: var(--fs-sm);
    white-space: nowrap;
  }
  .dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
  }
  .k {
    color: var(--text-meta);
  }
  .v {
    font-weight: 700;
  }
  .lock {
    max-width: 1000px;
    box-sizing: border-box;
    padding: 10px 12px;
    border-radius: var(--r-card);
    background: #2a2614;
    border: 1px solid #4a4220;
    color: #e4d27a;
    font-size: var(--fs-sm);
    line-height: 1.45;
  }
</style>
