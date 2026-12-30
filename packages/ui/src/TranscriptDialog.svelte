<script lang="ts">
  // A recording's transcript: made when asked (its language, speech model and track, the model
  // downloaded first when it isn't on the server; progress, Cancel), then read beside the
  // sound: a click on a line plays from there, a search, Save as text or subtitles, Make again,
  // Delete. The sound plays on this computer only. During a service nothing is made, and one
  // under way waits: the window says so.
  import { untrack } from "svelte";
  import type { RecordingTranscript, TranscriptItem, TranscriptKept } from "$protocol";
  import {
    AUTO_LANGUAGE,
    FilePlayer,
    PiecePlayer,
    deleteTranscript,
    errorText,
    keptLabel,
    lineAt,
    markText,
    modelLabel,
    modelSize,
    modelsFor,
    pickModel,
    readSound,
    readTranscript,
    readTranscriptItem,
    sameKept,
    searchLines,
    transcriptClock,
    transcriptFile,
    transcriptFileName,
    type TranscriptPlayer,
    type TranscriptsWatch,
  } from "@vesper/client";
  import Play from "lucide-svelte/icons/play";
  import Pause from "lucide-svelte/icons/pause";
  import Search from "lucide-svelte/icons/search";
  import Download from "lucide-svelte/icons/download";
  import Button from "./Button.svelte";
  import Dialog from "./Dialog.svelte";
  import Select from "./Select.svelte";
  import Slider from "./Slider.svelte";

  let {
    item: id,
    title,
    watch,
    src = null,
    escape = false,
    onclose,
    onchange,
  }: {
    /** The media library's id. */
    item: string;
    title: string;
    watch: TranscriptsWatch;
    /** A sound file's address for this computer's player (a desk recording's sound is read by itself). */
    src?: string | null;
    escape?: boolean;
    onclose: () => void;
    /** A transcript was made or deleted. */
    onchange?: () => void;
  } = $props();

  let info = $state.raw<TranscriptItem | null>(null);
  let shown = $state.raw<TranscriptKept | null>(null);
  let doc = $state.raw<RecordingTranscript | null>(null);
  let problem = $state<string | null>(null);
  let asking = $state(false);
  let deleting = $state(false);
  let busy = $state(false);

  let st = $derived(watch.status);
  let job = $derived(watch.jobFor(id));
  let form = $derived(!!info && !job && (asking || !info.kept.length));

  $effect(() => watch.follow());

  // ---- What is kept ----
  async function load(want: TranscriptKept | null = null) {
    try {
      const i = await watch.call((rest) => readTranscriptItem(rest, id));
      info = i;
      const next = i.kept.find((k) => sameKept(k, want)) ?? i.kept.find((k) => sameKept(k, shown)) ?? i.kept[0] ?? null;
      await show(next);
    } catch (e) {
      problem = errorText(e);
    }
  }
  async function show(k: TranscriptKept | null) {
    shown = k;
    doc = null;
    if (!k) return;
    try {
      const d = await watch.call((rest) => readTranscript(rest, id, k));
      if (shown === k) doc = d;
    } catch (e) {
      problem = errorText(e);
    }
  }
  $effect(() => {
    void id;
    untrack(() => void load());
  });

  // A job's end: the text it made, or why it made none.
  let following = $state<number | null>(null);
  $effect(() => {
    if (job) {
      following = job.job;
      return;
    }
    const was = following;
    if (was === null || !st) return;
    following = null;
    const end = watch.ended(was);
    if (end?.state === "failed") problem = end.error ?? "The transcript couldn't be made.";
    if (end?.state !== "done") return;
    asking = false;
    onchange?.();
    void untrack(() => load(end.language === AUTO_LANGUAGE ? null : { track: end.track, language: end.language }));
  });

  // ---- Making one ----
  let language = $state("en");
  let model = $state("");
  let track = $state("");
  let models = $derived(modelsFor(st?.models ?? [], language));
  let chosen = $derived(models.find((m) => m.name === model) ?? models.find((m) => m.name === pickModel(models, language)) ?? null);
  let languages = $derived([...(st?.languages ?? []).map((l) => ({ value: l.code, label: l.name })), { value: AUTO_LANGUAGE, label: "Not sure: let it listen" }]);
  let tracks = $derived([{ value: "", label: "Everything" }, ...(info?.tracks ?? []).map((t) => ({ value: String(t.track), label: t.name }))]);
  let replaces = $derived(!!info?.kept.some((k) => sameKept(k, { track: track === "" ? null : Number(track), language })));

  async function run(fn: () => Promise<unknown>) {
    busy = true;
    problem = null;
    try {
      await fn();
    } catch (e) {
      problem = errorText(e);
    } finally {
      busy = false;
    }
  }
  const make = () =>
    run(async () => {
      const j = await watch.make(id, { language, model: chosen!.name, ...(track === "" ? {} : { track: Number(track) }), again: asking });
      if (j) following = j.job;
      else {
        asking = false;
        await load();
      }
    });
  const remove = () =>
    run(async () => {
      const k = shown!;
      info = await watch.call((rest) => deleteTranscript(rest, id, k));
      deleting = false;
      onchange?.();
      await show(info.kept[0] ?? null);
    });
  const save = (format: "txt" | "srt") =>
    run(async () => {
      const k = shown!;
      const url = URL.createObjectURL(await watch.call((rest) => transcriptFile(rest, id, k, format)));
      const a = document.createElement("a");
      a.href = url;
      a.download = transcriptFileName(info?.title || title, format);
      document.body.appendChild(a);
      a.click();
      a.remove();
      setTimeout(() => URL.revokeObjectURL(url), 10_000);
    });

  // ---- The sound ----
  let player = $state.raw<TranscriptPlayer | null>(null);
  let soundProblem = $state<string | null>(null);
  $effect(() => {
    const d = doc;
    if (!d) return;
    const recording = untrack(() => info?.recording);
    let gone = false;
    let p: TranscriptPlayer | null = null;
    soundProblem = null;
    const use = (n: TranscriptPlayer) => {
      p = n;
      player = n;
    };
    if (recording) {
      watch
        .call((rest) => readSound(rest, id))
        .then((s) => gone || use(PiecePlayer.of(watch.call, id, d.track, s)))
        .catch((e) => gone || (soundProblem = errorText(e)));
    } else if (src) use(new FilePlayer(src, untrack(() => info?.seconds ?? null)));
    return () => {
      gone = true;
      p?.close();
      player = null;
    };
  });

  let query = $state("");
  let lines = $derived(doc?.lines ?? []);
  let found = $derived(searchLines(lines, query));
  let here = $derived(player && (player.playing || player.at > 0) ? lineAt(lines, player.at * 1000 + 50) : -1);
  let list = $state<HTMLElement>();
  // The line being heard stays in sight.
  $effect(() => {
    const n = here;
    if (n < 0 || !untrack(() => player?.playing)) return;
    list?.querySelector(`[data-line="${n}"]`)?.scrollIntoView({ block: "nearest" });
  });
  function jump(ms: number) {
    if (!player) return;
    player.seek(ms / 1000);
    player.play();
  }

  let downloading = $derived(st?.download ?? null);
  let downloaded = $derived(downloading?.size ? Math.min(1, downloading.downloaded / downloading.size) : null);
</script>

<!-- Esc also once the button last pressed is gone (the focus is then on no part of the dialog). -->
<svelte:window onkeydown={(e) => escape && e.key === "Escape" && onclose()} />
<Dialog title={`Transcript: ${title}`} {onclose} {escape} width={760} bare>
  <div class="body" data-testid="transcript">
    {#if problem ?? watch.problem}<p class="bad" role="alert">{problem ?? watch.problem}</p>{/if}
    {#if !info || !st}
      {#if !problem && !watch.problem}<p class="note">Loading…</p>{/if}
    {:else if job}
      <div class="making" data-testid="transcript-making">
        <h3>{job.state === "queued" ? "Waiting its turn" : st.busy ? "Paused" : "Writing it out…"} <span class="num">{Math.round(job.progress * 100)} %</span></h3>
        <progress max="1" value={job.progress} aria-label="Progress"></progress>
        {#if st.busy}
          <p class="wait">{st.busy} It goes on by itself afterwards.</p>
        {:else}
          <p class="note">This can take a while. You can close this window: the server carries on.</p>
        {/if}
        {#if job.text}<p class="sofar">{job.text}</p>{/if}
        <div><Button disabled={busy} onclick={() => run(() => watch.cancel(job!.job))} data-testid="transcript-cancel">Cancel</Button></div>
      </div>
    {:else if form}
      <div class="form" data-testid="transcript-form">
        {#if !st.available}
          <p class="wait">{st.problem ?? "This server can't make transcripts."}</p>
        {:else if info.problem}
          <p class="wait">{info.problem}</p>
        {:else}
          <p class="note">The server writes out what is said, on this church's own computer. Nothing is sent anywhere. Check names and quotes: it can mishear.</p>
          <div class="fields">
            <label><span>Language spoken</span><Select options={languages} bind:value={language} label="Language spoken" /></label>
            {#if info.recording && info.tracks.length > 1}
              <label><span>Listen to</span><Select options={tracks} bind:value={track} label="Listen to" /></label>
            {/if}
            <label class="wide"><span>Speech model</span>
              <Select options={models.map((m) => ({ value: m.name, label: modelLabel(m) }))} value={chosen?.name ?? ""} onchange={(v) => (model = v)} label="Speech model" />
            </label>
          </div>
          {#if info.recording && info.tracks.length > 1}<p class="note">With music in the recording, the speaker's own microphone gives the best text.</p>{/if}
          {#if st.busy}<p class="wait" data-testid="transcript-busy">{st.busy}</p>{/if}
          {#if downloading}
            <div class="making">
              <p>Downloading {downloading.model}{downloaded === null ? "…" : `: ${Math.round(downloaded * 100)} %`}</p>
              <progress max="1" value={downloaded ?? undefined} aria-label="Download"></progress>
              <div><Button size="sm" disabled={busy} onclick={() => run(() => watch.stopDownload(downloading!.model))}>Stop</Button></div>
            </div>
          {:else if chosen && !chosen.installed}
            <p class="note" data-testid="transcript-needs">{chosen.name} isn't on the server yet. It is downloaded once ({modelSize(chosen.sizeMb)}) and then works without the internet.</p>
          {/if}
          {#if st.downloadProblem && !downloading}<p class="bad">{st.downloadProblem}</p>{/if}
          {#if asking && replaces}<p class="note">The new transcript replaces the one there is.</p>{/if}
        {/if}
        <div class="buttons">
          {#if info.kept.length}<Button onclick={() => (asking = false)}>Back</Button>{/if}
          {#if st.available && !info.problem}
            {#if downloading && !chosen?.installed}
              <span class="note">Make the transcript once it is here.</span>
            {:else if chosen && !chosen.installed}
              <Button variant="primary" icon={Download} disabled={busy || !!st.busy} onclick={() => run(() => watch.download(chosen!.name))} data-testid="transcript-download">Download ({modelSize(chosen.sizeMb)})</Button>
            {:else}
              <Button variant="primary" disabled={busy || !!st.busy || !chosen} onclick={make} data-testid="transcript-make">Make transcript</Button>
            {/if}
          {/if}
        </div>
      </div>
    {:else}
      <div class="bar">
        {#if info.kept.length > 1}
          <Select
            options={info.kept.map((k, i) => ({ value: String(i), label: keptLabel(k, info, st) }))}
            value={String(info.kept.findIndex((k) => sameKept(k, shown)))}
            onchange={(v) => show(info!.kept[Number(v)] ?? null)}
            label="Transcript shown"
          />
        {:else if shown}<span class="note">{keptLabel(shown, info, st)}</span>{/if}
        <label class="search">
          <Search size={15} strokeWidth={1.8} aria-hidden="true" />
          <input type="search" placeholder="Search the text" bind:value={query} spellcheck="false" aria-label="Search the text" />
        </label>
        {#if query.trim()}<span class="note num" data-testid="transcript-found">{found.length} {found.length === 1 ? "line" : "lines"}</span>{/if}
      </div>
      <div class="lines" bind:this={list} data-testid="transcript-lines">
        {#if !doc}
          {#if !problem}<p class="note pad">Loading…</p>{/if}
        {:else if !lines.length}
          <p class="note pad">No speech was heard.</p>
        {:else}
          {#each found as n (n)}
            {@const l = lines[n]!}
            <button type="button" class="line" class:here={n === here} data-line={n} aria-current={n === here ? "true" : undefined} disabled={!player} title="Play from here" onclick={() => jump(l.startMs)}>
              <span class="time">{transcriptClock(l.startMs)}</span>
              <span>{#each markText(l.text, query) as part, i (i)}{#if i % 2}<mark>{part}</mark>{:else}{part}{/if}{/each}</span>
            </button>
          {:else}
            <p class="note pad">Nothing matches “{query.trim()}”.</p>
          {/each}
        {/if}
      </div>
      <div class="player">
        {#if player}
          <Button variant="primary" iconOnly icon={player.playing ? Pause : Play} aria-label={player.playing ? "Pause" : "Play"} onclick={() => (player!.playing ? player!.pause() : player!.play())} data-testid="transcript-play" />
          <span class="num">{transcriptClock(player.at * 1000)}</span>
          <span class="scrub"><Slider value={player.at} max={Math.max(player.seconds, 0.1)} step={0.1} label="Position" oninput={(v) => player!.seek(v)} /></span>
          <span class="num">{transcriptClock(player.seconds * 1000)}</span>
          <span class="note">On this computer, not in the room</span>
        {/if}
        {#if player?.problem ?? soundProblem}<span class="bad">{player?.problem ?? soundProblem}</span>{/if}
      </div>
    {/if}
  </div>
  {#if info?.kept.length && !form && !job}
    <div class="foot">
      {#if deleting}
        <span class="grow">Delete this transcript? The recording stays.</span>
        <Button onclick={() => (deleting = false)}>Keep it</Button>
        <Button variant="danger" disabled={busy} onclick={remove} data-testid="transcript-delete-confirm">Delete</Button>
      {:else}
        <Button variant="ghost" onclick={() => (deleting = true)} disabled={!shown}>Delete…</Button>
        <Button variant="ghost" onclick={() => ((asking = true), (problem = null))} data-testid="transcript-again">Make another…</Button>
        <span class="grow"></span>
        <Button disabled={busy || !doc} onclick={() => save("txt")}>Save as text</Button>
        <Button disabled={busy || !doc} onclick={() => save("srt")} title="A subtitle file for the video, with its times">Save as subtitles (SRT)</Button>
      {/if}
    </div>
  {/if}
</Dialog>

<style>
  .body {
    display: flex;
    flex-direction: column;
    min-height: 0;
    overflow-y: auto;
  }
  p {
    margin: 0;
  }
  .note {
    color: var(--text-meta);
    font-size: var(--fs-sm);
  }
  .num,
  .time {
    font-family: var(--mono);
    font-variant-numeric: tabular-nums;
    font-size: var(--fs-sm);
  }
  .body > .note,
  .pad {
    padding: 16px 18px;
  }
  .bad {
    color: var(--danger-text);
    font-size: var(--fs-sm);
  }
  .body > .bad {
    padding: 12px 18px 0;
  }
  .wait {
    padding: 8px 10px;
    border-radius: var(--r-sm);
    background: color-mix(in srgb, var(--warn) 16%, transparent);
    border: 1px solid color-mix(in srgb, var(--warn) 50%, transparent);
  }
  .form,
  .body > .making {
    padding: 16px 18px 18px;
  }
  .form,
  .making {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  h3 {
    margin: 0;
    font-size: var(--fs-md);
  }
  h3 .num {
    margin-left: 6px;
    color: var(--text-label);
    font-weight: 400;
  }
  progress {
    width: 100%;
    height: 6px;
    appearance: none;
    border: 0;
    border-radius: 3px;
    overflow: hidden;
    background: var(--surface-overlay);
  }
  progress::-webkit-progress-bar {
    background: var(--surface-overlay);
  }
  progress::-webkit-progress-value {
    background: var(--accent);
  }
  .sofar {
    color: var(--text-2);
    font-style: italic;
  }
  .fields {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(200px, 1fr));
    gap: 12px;
  }
  .fields label {
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
  }
  .fields .wide {
    grid-column: 1 / -1;
  }
  .fields label > span {
    color: var(--text-label);
    font-size: var(--fs-sm);
  }
  .fields :global(select) {
    width: 100%;
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
  .bar,
  .player,
  .foot {
    flex: none;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 10px 18px;
  }
  .search {
    flex: 1;
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 0 8px;
    border: 1px solid var(--line);
    border-radius: var(--r);
    background: var(--surface-raised);
    color: var(--text-label);
  }
  .search:focus-within {
    border-color: var(--accent);
  }
  .search input {
    flex: 1;
    min-width: 0;
    min-height: 28px;
    border: 0;
    padding: 0;
    background: transparent;
    outline: none;
    box-shadow: none;
  }
  .lines {
    height: min(52vh, 520px);
    overflow-y: auto;
    padding: 6px 10px;
    border-block: 1px solid var(--line);
    background: var(--surface-sunk);
  }
  .line {
    display: grid;
    grid-template-columns: 62px 1fr;
    gap: 8px;
    width: 100%;
    padding: 5px 8px;
    border: 0;
    border-radius: var(--r-sm);
    background: transparent;
    color: var(--text);
    font-size: var(--fs-md);
    line-height: 1.45;
    text-align: left;
    white-space: normal;
  }
  .line:hover:not(:disabled) {
    background: var(--surface-overlay);
  }
  .line.here {
    background: var(--accent-sel);
  }
  .time {
    color: var(--text-meta);
    line-height: 1.7;
  }
  mark {
    background: var(--live);
    color: var(--live-ink);
    border-radius: 2px;
  }
  .player {
    min-height: 50px;
  }
  .scrub {
    flex: 1;
    display: flex;
    min-width: 80px;
  }
  .scrub :global(.ui-slider),
  .scrub :global(input) {
    width: 100%;
  }
  .foot {
    border-top: 1px solid var(--line);
    background: var(--surface-sunk);
  }
  .grow {
    flex: 1;
  }
</style>
