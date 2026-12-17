<script lang="ts">
  // Cantor Live's Tracks page (the track player, IDN's desk): backing tracks with a click for
  // the in-ears. Big and clear on top: what plays, its section, bar and beat, the time; the
  // transport (count in and play: the track's own count-in, else the desk's click; play, pause,
  // stop with a fade, next with no gap); the sections to jump to (at the bar line, or at once)
  // and to loop (vamp). Below: the set list (ordered, loaded into the player), the tracks on the
  // server (add a folder of WAV stems, describe it, delete it) and where each stem role plays
  // (admins): the click and the guide on channels for the ears only, which the page marks and
  // warns about. The player and a soundcheck are one at a time. Operators run it; admins patch.
  import Play from "lucide-svelte/icons/play";
  import Pause from "lucide-svelte/icons/pause";
  import Square from "lucide-svelte/icons/square";
  import SkipForward from "lucide-svelte/icons/skip-forward";
  import Repeat from "lucide-svelte/icons/repeat";
  import Ear from "lucide-svelte/icons/ear";
  import FolderPlus from "lucide-svelte/icons/folder-plus";
  import Pencil from "lucide-svelte/icons/pencil";
  import Trash from "lucide-svelte/icons/trash-2";
  import ArrowUp from "lucide-svelte/icons/arrow-up";
  import ArrowDown from "lucide-svelte/icons/arrow-down";
  import X from "lucide-svelte/icons/x";
  import Plus from "lucide-svelte/icons/plus";
  import TriangleAlert from "lucide-svelte/icons/triangle-alert";
  import Timer from "lucide-svelte/icons/timer";
  import Button from "@vesper/ui/Button.svelte";
  import Dialog from "@vesper/ui/Dialog.svelte";
  import { session } from "../session.svelte";
  import { clockText } from "../recordings/recordings";
  import { readSoundcheck } from "../recordings/recordings";
  import DescribeDialog from "./DescribeDialog.svelte";
  import { trackStore } from "./trackStore.svelte";
  import {
    barBeat,
    currentTrack,
    earOnly,
    earOnlyChannels,
    earWarnings,
    descriptionOf,
    isEarRole,
    jump,
    loadSet,
    moveIn,
    next,
    patchRole,
    pause,
    play,
    playerAt,
    readPatch,
    rolesOf,
    sectionAt,
    setList,
    startCurrent,
    stop,
    unload,
    vamp,
  } from "./tracks";

  let player = $derived(trackStore.player);
  let cur = $derived(currentTrack(player));
  let at = $derived(player ? playerAt(player, session.deskReadAt, trackStore.now) : 0);
  let section = $derived(player?.section?.name ?? sectionAt(cur, at)?.name ?? null);
  let bb = $derived(cur ? barBeat(at, cur.tempo, cur.timeSignature) : null);
  let tracks = $derived(trackStore.list?.tracks ?? []);
  let set = $derived(session.cantor?.setList ?? []);
  let soundcheck = $derived(readSoundcheck(session.desk));
  let admin = $derived(session.role === "admin");
  let patch = $derived(readPatch(session.desk));
  let ears = $derived(earOnlyChannels(session.desk));
  let roles = $derived(rolesOf(tracks, set.length ? set : undefined));
  let warnings = $derived(earWarnings(patch, ears));
  let channels = $derived(session.deskView?.channels ?? []);
  let fade = $state(2);
  let bars = $state(1);
  let atOnce = $state(false);
  let deleting = $state<string | null>(null);
  let picker = $state<HTMLInputElement | null>(null);
  const byFolder = (f: string) => tracks.find((t) => t.folder === f);

  $effect(() => trackStore.follow());
  $effect(() => {
    void session.conn;
    void trackStore.refresh();
  });

  function picked(e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const files = [...(input.files ?? [])];
    input.value = "";
    void trackStore.addFolder(files).then(() => {
      // A new track goes at the end of the set list.
      const f = trackStore.editing?.folder ?? trackStore.adding?.folder;
      if (f && !set.includes(f)) void trackStore.command(setList([...set, f]));
    });
  }

  const cmd = (...c: Parameters<typeof session.command>[0]) => trackStore.command(...c);
  const chName = (n: number) => channels.find((c) => c.n === n)?.name || `Ch ${n}`;
</script>

<div class="page" data-testid="page-tracks">
  <div class="content">
    {#if soundcheck}
      <p class="warnbox" data-testid="tracks-soundcheck"><TriangleAlert size={16} aria-hidden="true" /> A soundcheck plays a recording now. The track player and a soundcheck are one at a time: end the soundcheck on the Recordings page first.</p>
    {/if}

    <section class="card now" class:playing={player?.playing} data-testid="player-card">
      {#if player && cur}
        <div class="big">
          <div class="what">
            <div class="label">{player.countingIn ? "Counting in" : player.playing ? "Playing" : "Ready"}</div>
            <div class="title" data-testid="player-track">{cur.name}</div>
            <div class="sub">
              {#if section}<span class="sec">{section}</span>{/if}
              {#if player.queued}<span class="tag">→ {player.queued.name} at the bar line</span>{/if}
              {#if player.looping}<span class="tag loop"><Repeat size={12} aria-hidden="true" /> Vamping {player.looping.name}</span>{/if}
              {#if player.countingIn}<span class="tag count"><Timer size={12} aria-hidden="true" /> Count-in</span>{/if}
            </div>
          </div>
          <div class="clockbox">
            {#if bb}<div class="bars" data-testid="player-bars">Bar {bb.bar} · {bb.beat}</div>{/if}
            <div class="time">{clockText(at)} / {clockText(cur.seconds)}</div>
            <div class="meta">{cur.tempo ? `${cur.tempo} bpm · ${cur.timeSignature[0]}/${cur.timeSignature[1]}` : "No tempo"} · count-in: {cur.countIn === "own" ? "the track's own" : "the desk's click"}</div>
          </div>
        </div>
        <div class="bar"><div class="fill" style:width={`${cur.seconds > 0 ? Math.min(100, (at / cur.seconds) * 100) : 0}%`}></div>
          {#each cur.sections as s (s.id)}<span class="tick" style:left={`${cur.seconds > 0 ? (s.at / cur.seconds) * 100 : 0}%`} title={s.name}></span>{/each}
        </div>
        <div class="transport">
          <Button variant="primary" icon={Timer} disabled={trackStore.busy || player.playing} onclick={() => cmd(startCurrent(cur, bars))} data-testid="player-countin">
            {cur.countIn === "own" ? "Play (own count-in)" : `Count in ${bars} ${bars === 1 ? "bar" : "bars"}`}
          </Button>
          <select bind:value={bars} aria-label="Bars of count-in" disabled={cur.countIn === "own"}>
            {#each [1, 2, 4] as b (b)}<option value={b}>{b} {b === 1 ? "bar" : "bars"}</option>{/each}
          </select>
          {#if player.playing}
            <Button icon={Pause} onclick={() => cmd(pause())}>Pause</Button>
          {:else}
            <Button icon={Play} onclick={() => cmd(play())} data-testid="player-play">Play now</Button>
          {/if}
          <Button icon={Square} onclick={() => cmd(stop(fade))} data-testid="player-stop">Stop</Button>
          <select bind:value={fade} aria-label="Stop's fade">
            {#each [0, 1, 2, 4, 8] as f (f)}<option value={f}>{f === 0 ? "no fade" : `${f} s fade`}</option>{/each}
          </select>
          <Button icon={SkipForward} disabled={player.current >= player.tracks.length - 1} onclick={() => cmd(next())} title="The next track of the set: at once with no gap while playing, else cued">Next</Button>
          <span class="spacer"></span>
          <Button variant="ghost" onclick={() => cmd(unload())}>Unload</Button>
        </div>
        {#if cur.sections.length}
          <div class="sections" role="group" aria-label="Sections">
            <span class="label">Jump to</span>
            {#each cur.sections as s (s.id)}
              <button
                class="secbtn"
                class:on={section === s.name}
                class:queued={player.queued?.name === s.name}
                style:--sc={s.color ?? "var(--accent)"}
                onclick={() => cmd(player.playing ? jump(s.name, atOnce) : play(undefined, s.name))}
                title={player.playing ? (atOnce ? "Go there now" : "Go there at the next bar line") : "Play from here"}>{s.name}</button
              >
            {/each}
            <label class="chk"><input type="checkbox" bind:checked={atOnce} /> at once (not at the bar line)</label>
            <span class="spacer"></span>
            <Button icon={Repeat} pressed={!!player.looping} disabled={!player.playing && !player.looping} onclick={() => cmd(vamp(!player.looping))} data-testid="player-vamp">
              {player.looping ? `Let go of ${player.looping.name}` : `Vamp ${section ?? "this section"}`}
            </Button>
          </div>
        {/if}
        {#if player.unpatched.length}<p class="warnbox"><TriangleAlert size={16} aria-hidden="true" /> Not heard: {player.unpatched.join(", ")} play on no channel ({admin ? "set them below" : "an admin sets them below"}).</p>{/if}
        {#if player.error}<p class="warnbox"><TriangleAlert size={16} aria-hidden="true" /> {player.error}</p>{/if}
      {:else}
        <div class="idle">
          <div class="title">Nothing loaded</div>
          <p class="meta">Load the set list into the player; then count it in. A slide in Vesper can start a track too (its action “Start track”).</p>
          <Button variant="primary" disabled={set.length === 0 || !!soundcheck || trackStore.busy} onclick={() => cmd(loadSet(set))} data-testid="load-set">Load the set list ({set.length})</Button>
        </div>
      {/if}
    </section>

    <div class="cols">
      <section class="card" data-testid="set-list">
        <div class="row">
          <h3>Set list</h3>
          <span class="spacer"></span>
          {#if player}<Button size="sm" disabled={!!soundcheck || set.length === 0} onclick={() => cmd(loadSet(set))}>Load again</Button>{/if}
        </div>
        {#if set.length === 0}
          <p class="meta">Add tracks from the list beside.</p>
        {:else}
          <ol class="setl">
            {#each set as f, i (f)}
              {@const t = byFolder(f)}
              <li class:current={player?.track === f} class:bad={!t || !!t.problem}>
                <span class="n">{i + 1}</span>
                <span class="nm">{t?.name ?? f}{#if !t}<span class="meta"> (not on the server)</span>{/if}</span>
                <span class="meta">{t ? `${clockText(t.seconds)}${t.tempoBpm ? ` · ${t.tempoBpm} bpm` : ""}` : ""}</span>
                {#if player?.tracks.some((x) => x.folder === f)}<Button size="sm" variant="ghost" icon={Play} iconOnly aria-label={`Play ${t?.name ?? f}`} onclick={() => cmd(play(f))} />{/if}
                <Button size="sm" variant="ghost" icon={ArrowUp} iconOnly aria-label="Up" disabled={i === 0} onclick={() => cmd(setList(moveIn(set, f, -1)))} />
                <Button size="sm" variant="ghost" icon={ArrowDown} iconOnly aria-label="Down" disabled={i === set.length - 1} onclick={() => cmd(setList(moveIn(set, f, 1)))} />
                <Button size="sm" variant="ghost" icon={X} iconOnly aria-label="Take out of the set" onclick={() => cmd(setList(set.filter((x) => x !== f)))} />
              </li>
            {/each}
          </ol>
        {/if}
      </section>

      <section class="card" data-testid="track-library">
        <div class="row">
          <h3>Tracks on {session.server?.name ?? "the server"}</h3>
          <span class="spacer"></span>
          <input bind:this={picker} type="file" webkitdirectory multiple hidden onchange={picked} />
          <Button size="sm" icon={FolderPlus} disabled={trackStore.busy} onclick={() => picker?.click()} data-testid="track-add">Add a track folder…</Button>
        </div>
        {#if trackStore.adding}
          {@const a = trackStore.adding}
          <p class="meta" data-testid="track-uploading">Adding “{a.folder}”: {a.done} of {a.files} stems{a.now ? ` (${a.now})` : ""}…</p>
        {/if}
        {#if trackStore.list?.problem}
          <p class="meta">{trackStore.list.problem}</p>
        {:else if tracks.length === 0}
          <p class="meta">No tracks yet. A track is a folder of WAV stems (click, guide, band parts), as bought; add the folder, then say which stem is which.</p>
        {:else}
          <ul class="lib">
            {#each tracks as t (t.folder)}
              <li class:bad={!!t.problem}>
                <div class="nm">
                  {t.name}
                  <span class="meta">{t.stems.length ? `${t.stems.length} stems` : `${t.files.length} files`}{t.seconds ? ` · ${clockText(t.seconds)}` : ""}{t.tempoBpm ? ` · ${t.tempoBpm} bpm` : ""}</span>
                  {#if t.problem}<div class="prob"><TriangleAlert size={12} aria-hidden="true" /> {t.problem}</div>{/if}
                </div>
                <Button size="sm" icon={Plus} disabled={set.includes(t.folder)} onclick={() => cmd(setList([...set, t.folder]))}>{set.includes(t.folder) ? "In the set" : "Add to set"}</Button>
                <Button size="sm" variant="ghost" icon={Pencil} iconOnly aria-label={`Describe ${t.name}`} title="Tempo, time signature, stems, sections" onclick={() => (trackStore.editing = { folder: t.folder, description: descriptionOf(t), isNew: !t.described })} />
                <Button size="sm" variant="ghost" icon={Trash} iconOnly aria-label={`Delete ${t.name}`} onclick={() => (deleting = t.folder)} />
              </li>
            {/each}
          </ul>
          <p class="meta">Kept in the desk's tracks folder on the server ({trackStore.list?.folder}).</p>
        {/if}
      </section>

      <section class="card" data-testid="track-patch">
        <div class="row">
          <h3><Ear size={13} aria-hidden="true" /> Where each stem plays</h3>
        </div>
        <p class="meta">Each stem role plays on a desk channel in place of its input. The click and the guide go on channels <b>for the ears only</b>: the in-ear mixes hear them, the room, the wedges, the stream and the recordings never do.</p>
        {#if roles.length === 0}
          <p class="meta">The tracks' stem roles show here once a track is described.</p>
        {:else}
          <table class="patch">
            <thead><tr><th>Stem role</th><th>Channel</th><th>Heard by</th></tr></thead>
            <tbody>
              {#each roles as r (r)}
                {@const ch = patch[r] ?? null}
                {@const ear = ch !== null && ears.includes(ch)}
                <tr class:warn={isEarRole(r) && ch !== null && !ear}>
                  <td>{r}{#if isEarRole(r)}<span class="earrole" title="Belongs in the in-ears only"><Ear size={11} aria-hidden="true" /></span>{/if}</td>
                  <td>
                    <select value={ch ?? ""} disabled={!admin || trackStore.busy} aria-label={`Channel for ${r}`} onchange={(e) => { const v = (e.currentTarget as HTMLSelectElement).value; void cmd(patchRole(r, v ? Number(v) : null)); }}>
                      <option value="">Not played</option>
                      {#each channels as c (c.n)}<option value={c.n}>{c.n} {c.name}</option>{/each}
                    </select>
                  </td>
                  <td>
                    {#if ch === null}
                      <span class="meta">Nobody</span>
                    {:else if ear}
                      <span class="earonly" data-testid={`ear-only-${ch}`}><Ear size={12} aria-hidden="true" /> In-ears only</span>
                      {#if admin}<button class="link" onclick={() => cmd(earOnly(ch, false))}>Let the room hear it</button>{/if}
                    {:else}
                      <span class={isEarRole(r) ? "danger" : "meta"}>{isEarRole(r) ? "The room too!" : "Room, wedges and in-ears (as mixed)"}</span>
                      {#if admin && isEarRole(r)}<button class="link" onclick={() => cmd(earOnly(ch, true))}>Make {chName(ch)} in-ears only</button>{/if}
                    {/if}
                  </td>
                </tr>
              {/each}
            </tbody>
          </table>
          {#if warnings.length}
            <p class="warnbox" data-testid="ear-warning"><TriangleAlert size={16} aria-hidden="true" /> {warnings.map((w) => `${w.role} (channel ${w.channel})`).join(", ")} would be heard in the room: make {warnings.length === 1 ? "its channel" : "their channels"} for the ears only.</p>
          {/if}
          {#if !admin}<p class="meta">An admin sets where stems play.</p>{/if}
        {/if}
      </section>
    </div>
  </div>
</div>

{#if trackStore.editing}
  <DescribeDialog />
{/if}

{#if deleting}
  {@const t = byFolder(deleting)}
  <Dialog title={`Delete “${t?.name ?? deleting}”?`} onclose={() => (deleting = null)} width={420}>
    <p>Its folder and its {t?.files.length ?? 0} WAV files are deleted from the server.</p>
    {#snippet footer()}
      <Button onclick={() => (deleting = null)}>Cancel</Button>
      <Button
        variant="danger"
        onclick={async () => {
          const f = deleting!;
          deleting = null;
          if (await trackStore.remove(f)) await cmd(setList(set.filter((x) => x !== f)));
        }}>Delete</Button
      >
    {/snippet}
  </Dialog>
{/if}

<style>
  .page {
    flex: 1;
    min-height: 0;
    display: flex;
  }
  .content {
    flex: 1;
    min-width: 0;
    overflow: auto;
    padding: 16px 20px 24px;
  }
  .card {
    background: var(--surface-panel);
    border: 1px solid var(--line);
    border-radius: var(--r-card);
    padding: 14px;
    margin-bottom: 14px;
  }
  .now.playing {
    border-color: var(--accent);
  }
  .big {
    display: flex;
    align-items: flex-end;
    gap: 20px;
  }
  .what {
    flex: 1;
    min-width: 0;
  }
  .label {
    color: var(--text-label);
    font-size: var(--fs-sm);
    text-transform: uppercase;
    letter-spacing: 0.04em;
  }
  .title {
    font-size: 30px;
    font-weight: 700;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .sub {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-top: 4px;
  }
  .sec {
    font-size: 22px;
    font-weight: 600;
    color: var(--accent-link);
  }
  .tag {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 2px 8px;
    border-radius: var(--r-pill);
    background: var(--surface-sunk);
    font-size: var(--fs-sm);
  }
  .tag.loop {
    background: color-mix(in srgb, var(--warn) 28%, transparent);
  }
  .tag.count {
    background: color-mix(in srgb, var(--danger) 28%, transparent);
  }
  .clockbox {
    text-align: right;
  }
  .bars {
    font-family: var(--mono);
    font-size: 26px;
    font-weight: 700;
    font-variant-numeric: tabular-nums;
  }
  .time {
    font-family: var(--mono);
    font-size: 18px;
    font-variant-numeric: tabular-nums;
  }
  .bar {
    position: relative;
    height: 8px;
    margin: 12px 0;
    border-radius: 4px;
    background: var(--surface-well);
    overflow: hidden;
  }
  .fill {
    height: 100%;
    background: var(--accent);
  }
  .tick {
    position: absolute;
    top: 0;
    width: 2px;
    height: 100%;
    background: var(--text-strong);
    opacity: 0.6;
  }
  .transport,
  .sections,
  .row {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
  }
  .row {
    margin-bottom: 8px;
  }
  .sections {
    margin-top: 10px;
  }
  .secbtn {
    height: 34px;
    padding: 0 14px;
    border-radius: var(--r-sm);
    border: 1px solid var(--line);
    border-left: 4px solid var(--sc);
    background: var(--surface-sunk);
    color: var(--text);
    font-weight: 600;
  }
  .secbtn.on {
    background: color-mix(in srgb, var(--accent) 26%, var(--surface-sunk));
    border-color: var(--accent);
  }
  .secbtn.queued {
    outline: 2px dashed var(--accent);
  }
  .chk {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: var(--fs-sm);
    color: var(--text-meta);
  }
  .spacer {
    flex: 1;
  }
  .idle .title {
    font-size: 22px;
  }
  .idle {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 8px;
  }
  h3 {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 0;
    font-size: 13px;
    color: var(--text-label);
    text-transform: uppercase;
    letter-spacing: 0.04em;
  }
  .cols {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(360px, 1fr));
    gap: 14px;
  }
  .cols .card {
    margin-bottom: 0;
  }
  .meta {
    color: var(--text-meta);
    font-size: var(--fs-sm);
  }
  .setl,
  .lib {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .setl li,
  .lib li {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 5px 4px;
    border-bottom: 1px solid var(--line);
  }
  .setl li.current {
    background: color-mix(in srgb, var(--accent) 14%, transparent);
  }
  .bad .nm {
    color: var(--text-meta);
  }
  .n {
    font-family: var(--mono);
    color: var(--text-meta);
    min-width: 2ch;
    text-align: right;
  }
  .nm {
    flex: 1;
    min-width: 0;
    font-weight: 600;
  }
  .nm .meta {
    font-weight: 400;
    margin-left: 6px;
  }
  .prob {
    color: var(--warn-text, var(--text-meta));
    font-weight: 400;
    font-size: var(--fs-sm);
    display: flex;
    align-items: center;
    gap: 4px;
  }
  .patch {
    width: 100%;
    border-collapse: collapse;
  }
  .patch th {
    text-align: left;
    font-weight: 500;
    color: var(--text-label);
    font-size: var(--fs-sm);
    padding: 4px 6px;
    border-bottom: 1px solid var(--line);
  }
  .patch td {
    padding: 5px 6px;
    border-bottom: 1px solid var(--line);
  }
  .patch tr.warn td {
    background: color-mix(in srgb, var(--danger) 12%, transparent);
  }
  .earrole {
    margin-left: 4px;
    color: var(--accent-link);
  }
  .earonly {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 1px 8px;
    border-radius: var(--r-pill);
    background: color-mix(in srgb, var(--accent) 22%, transparent);
    border: 1px solid var(--accent);
    font-size: var(--fs-sm);
    font-weight: 600;
  }
  .danger {
    color: var(--danger-text);
    font-weight: 600;
  }
  .link {
    background: none;
    border: none;
    padding: 0 0 0 8px;
    color: var(--accent-link);
    cursor: pointer;
    font-size: var(--fs-sm);
  }
  .warnbox {
    display: flex;
    gap: 8px;
    align-items: flex-start;
    padding: 8px 10px;
    margin: 10px 0 0;
    border-radius: var(--r-sm);
    background: color-mix(in srgb, var(--warn) 16%, transparent);
    border: 1px solid color-mix(in srgb, var(--warn) 50%, transparent);
  }
  .content > .warnbox {
    margin: 0 0 14px;
  }
</style>
