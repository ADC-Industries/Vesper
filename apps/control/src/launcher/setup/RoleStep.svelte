<script lang="ts">
  // The setup's first step: which Vesper server this PC uses, and whether someone runs services
  // from it; what that suggests installing.
  import * as L from "../logic";
  import type { LauncherState } from "../state.svelte";

  let { st }: { st: LauncherState } = $props();
  // The first question's answers: [id, name, words, drawing, highlight] (the design's).
  const CONNS: [string, string, string, string, string][] = [
    ["local", "On this PC", "This PC runs its own server. For a church using one computer, or the first server in a new site.", "M30 6h60v36H30zM52 52h16M60 42v10", "M40 14h18v8H40zM40 26h40"],
    ["remote", "On another computer", "The server is somewhere else on the network. This PC connects to it.", "M6 10h44v30H6zM20 50h16M28 40v10M80 8h32v20H80zM80 32h32v20H80z", "M50 25h30M73 20l7 5-7 5"],
    ["both", "Both", "This PC runs a server too, and works with the site’s other servers.", "M6 10h44v30H6zM20 50h16M28 40v10M80 8h32v20H80zM80 32h32v20H80z", "M14 18h16v7H14zM50 25h30M73 20l7 5-7 5"],
  ];
  let a = $derived(st.answers());
  let rec = $derived(L.suggestedConn(st.foundSites.length));
  let off = $derived(st.roleOffHere(st.roleNow()));
  let names = $derived(
    Object.entries(st.ticks().ticked)
      .filter(([, on]) => on)
      .map(([k]) => st.machine?.products?.find((p) => p.key === k)?.name ?? k),
  );
  let ops = $derived([
    ["yes", "Yes"],
    ["no", a.conn === "remote" ? "No, it’s behind a TV" : "No, it sits in a rack or closet"],
  ]);
</script>

<div class="col" style="gap:3px">
  <h1 class="h" id="conn-h">Which Vesper server will this PC use?</h1>
  <p class="p">The server is what sends slides, lyrics and media to your screens. We’ll suggest what to install from your answers.</p>
</div>
<div role="radiogroup" aria-labelledby="conn-h" class="roles">
  {#each CONNS as [id, name, desc, art, hi] (id)}
    <button type="button" role="radio" class="role" aria-checked={a.conn === id} data-act="conn" data-v={id} onclick={() => st.pickConn(id)}>
      <svg viewBox="0 0 120 58" fill="none" stroke="#C5C8D1" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d={art} /><path d={hi} stroke="#A99BFF" /></svg>
      <span class="col" style="gap:6px;min-width:0"
        ><span class="row" style="gap:6px"><span class="n">{name}</span>{#if rec === id}<span class="tag rec">Suggested</span>{/if}</span>
        <span class="d">{desc}</span></span
      >
    </button>
  {/each}
</div>
<div class="q">
  <span class="qt" id="op-l">Will someone run services from this PC?</span>
  <div role="radiogroup" aria-labelledby="op-l" class="row" style="gap:4px">
    {#each ops as [v, n] (v)}
      <button type="button" role="radio" class="btn sm" aria-checked={a.operated === (v === "yes")} data-act="op" data-v={v} onclick={() => st.pickOp(v!)}>{n}</button>
    {/each}
  </div>
</div>
{#if st.machine}
  <div class="card suggest" role="status">
    <span class="cap">We’ll suggest installing</span><span style="font-weight:700">{!off && names.length ? names.join(" · ") : "Nothing yet"}</span>
    <span class="note" class:unavail={off}
      >{off
        ? "A display box can’t be set up on this kind of PC yet, so there is nothing to suggest. Choose another answer above."
        : "Every product is optional. You can tick or untick them on the install step, and add or remove them later from the Launcher."}</span
    >
  </div>
{:else}
  <div class="empty">Reading this PC…</div>
{/if}
<div class="row" style="font-size:12px;color:var(--meta)">
  <span>Coming later:</span>{#each st.machine?.laterRoles ?? [] as l (l.id)}<span class="later">{l.name} · Later</span>{/each}
</div>
