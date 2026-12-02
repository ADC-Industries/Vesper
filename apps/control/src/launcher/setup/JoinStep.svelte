<script lang="ts">
  // Joining the site: the site found (or typed), how (ask, a pairing code, or a display box
  // finishing on the TV), then waiting for approval with the request's check code.
  import * as L from "../logic";
  import type { LauncherState } from "../state.svelte";
  import PcNameField from "./PcNameField.svelte";
  import SitePick from "./SitePick.svelte";

  let { st }: { st: LauncherState } = $props();
  let wz = $derived(st.wz!);
  let j = $derived(st.ov?.setup.join ?? { state: "notJoined" as const });
  let role = $derived(st.roleNow());
  let found = $derived(st.foundSites);
  let mins = $derived(Math.ceil((j.expiresInSeconds ?? 0) / 60));
  let code = $derived(j.checkCode ? L.spaced(j.checkCode) : "");
  let help = $derived(L.codeHelp(wz.code));
  let title = $derived(found.length === 0 ? "Find your church's site" : found.length === 1 ? "Join " + found[0]!.name : "Which site is this PC joining?");
  let sub = $derived(
    st.sites === "looking"
      ? "Looking on this network…"
      : found.length === 0
        ? "We looked on this network and found nothing yet."
        : found.length === 1
          ? "We found your church's site on this network."
          : "We found more than one on this network.",
  );
  let ways = $derived<[string, string, string][]>([
    ["ask", "Ask to join", "Someone running Oriel approves this PC. Best when the booth is staffed."],
    ["code", "I have a pairing code", "Type the 6-digit code shown in Oriel › Site."],
    ...(role === "display" ? [["tv", "Finish on the TV", "Skip this for now. Once it's behind the TV, the box shows a join code on screen for someone to approve."] as [string, string, string]] : []),
  ]);
</script>

{#if j.state === "waiting"}
  <div class="wait">
    <span class="spin" aria-hidden="true"></span>
    <h1 class="h">Waiting for someone to approve this PC</h1>
    {#if code}
      <div class="card col" style="align-items:center;gap:6px;padding:12px 26px;border-color:var(--info-line)">
        <span class="cap">Check code for this request</span><span class="bigcode" aria-label="Check code {L.digitsLabel(code)}">{code}</span>
      </div>
    {/if}
    <p class="p" style="max-width:500px">
      Ask someone at the booth to open <strong style="color:var(--text)">Oriel › Site › Pairings</strong> on {j.serverName || j.server}. They should see
      <strong style="color:var(--text)">Vesper Launcher – {st.ov?.setup.machineName}</strong>{code ? " with this same code, and approve only if the two match" : ""}. You can leave this window open; it carries on by itself.
    </p>
    <span style="color:var(--meta);font-size:12px">{mins > 0 ? `The request lasts another ${mins} minute${mins === 1 ? "" : "s"}.` : ""}</span>
  </div>
{:else}
  <div class="col" style="gap:3px"><h1 class="h">{title}</h1><p class="p">{sub}</p></div>
  <SitePick {st} list={found.length > 0 && !wz.typeOpen} toggle={false} />
  {#if !found.length && st.sites !== "looking"}
    <div class="card col" style="padding:12px;gap:8px">
      <span style="font-weight:700">We couldn't find a site on this network</span>
      <ul style="margin:0;padding-left:18px;color:var(--label);font-size:12.5px;line-height:1.6">
        <li>Is the server PC switched on?</li>
        <li>Is this PC on the same network (same Wi-Fi or switch) as the server?</li>
        <li>If this is the first PC for your church, go back and choose “On this PC”.</li>
      </ul>
      <div class="row"><button type="button" class="btn" data-act="look" onclick={() => void st.lookForSites()}>Look again</button></div>
    </div>
  {/if}
  <SitePick {st} list={false} />
  <PcNameField {st} placeholder="Booth PC" />
  <div role="radiogroup" aria-label="How to join" class={ways.length === 3 ? "grid3" : "grid2"}>
    {#each ways as [id, n, d] (id)}
      <button
        type="button"
        role="radio"
        class="choice"
        aria-checked={wz.way === id}
        data-act="way"
        data-v={id}
        onclick={() => {
          wz.way = id;
          wz.error = "";
        }}><span class="n">{n}</span><span class="d">{d}</span></button
      >
    {/each}
  </div>
  {#if wz.way === "code"}
    <label class="lab"
      >Pairing code from Oriel › Site<input
        class="field code"
        id="code"
        type="text"
        inputmode="numeric"
        value={wz.code}
        placeholder="000 000"
        aria-describedby="code-help"
        autocomplete="off"
        oninput={(e) => (wz.code = e.currentTarget.value)}
      /><span id="code-help" class="hint" style="color:{help[1] ? 'var(--ok-soft)' : 'var(--meta)'}">{help[0]}</span></label
    >
  {/if}
  {#if wz.error || j.problem}<div role="alert" class="alert bad"><span class="b">{wz.error || j.problem}</span></div>{/if}
{/if}
