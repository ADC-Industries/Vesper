<script lang="ts">
  // The install: what to install and from where (ready), then each product's progress, a
  // failure with Try again, a stop with Carry on, and done.
  import * as L from "../logic";
  import { SOURCE_WORDS, type LauncherState } from "../state.svelte";
  import ItemsList from "./ItemsList.svelte";
  import RemoveWarning from "./RemoveWarning.svelte";
  import Tick from "../Tick.svelte";

  let { st }: { st: LauncherState } = $props();
  let wz = $derived(st.wz!);
  let run = $derived(st.ov?.run);
  let phase = $derived(st.installPhase());
  let linux = $derived(L.osName(st.machine?.platform ?? st.ov?.status.platform) === "Linux");
  let creates = $derived(L.isServerRole(st.roleNow()));
  let src = $derived(wz.source || st.machine?.source || "auto");
  let total = $derived(wz.review?.downloadBytes);
  let found = $derived(st.foundSites);
  let sources = $derived<[string, string, string][]>([
    ["auto", "The usual way", "Your church's server when this PC reaches it, else Vesper's official releases."],
    ["site", "From your church's server", found.length ? `We found ${found[0]!.name} on this network. It can hand over what this PC needs.` : "It hands over what this PC needs, once this PC reaches it."],
    ["file", "From a USB stick or a downloaded file", "Download each installer and its .minisig file on another computer, then choose them here."],
    ["internet", "From the internet", "Vesper's official releases. Check the cable or Wi-Fi first."],
  ]);
  let prods = $derived(run?.products ?? []);
  let failed = $derived(prods.find((p) => p.phase === "failed"));
  let failMsg = $derived(failed?.message ?? (run?.steps ?? []).find((s) => s.state === "failed")?.message ?? "Something didn't finish.");
  let cut = $derived(failMsg.indexOf(". "));
  let failTitle = $derived(cut > 0 && cut < 90 ? failMsg.slice(0, cut) : "The install stopped");
  let failRest = $derived(cut > 0 && cut < 90 ? failMsg.slice(cut + 2) : failMsg);
  let details = $derived(
    [failed?.details ?? (run?.steps ?? []).find((s) => s.state === "failed")?.details, failed ? "attempt " + failed.attempt : ""].filter(Boolean).join(" · "),
  );
  let installedNames = $derived(prods.filter((p) => p.action === "install").map((p) => p.name));
  let title = $derived(
    phase === "ok"
      ? wz.manage
        ? "The changes are made"
        : "Everything is installed"
      : phase === "run"
        ? wz.manage
          ? "Making the changes…"
          : "Installing…"
        : phase === "fail"
          ? "The install stopped"
          : phase === "stopped"
            ? "The install was stopped"
            : "Choose what to install",
  );
  let sub = $derived(
    phase === "ready"
      ? "What we suggested from your answers is ticked. Every one is optional: tick or untick what you want on this PC."
      : phase === "run"
        ? "This usually takes a few minutes. Don't switch the PC off."
        : phase === "fail"
          ? "It got part of the way. You can carry on from where it stopped."
          : phase === "stopped"
            ? "Nothing was lost."
            : "Press Next to carry on.",
  );
  const otherWay = () => Object.assign(wz, { putAt: 0, otherOpen: true, reviewKey: "", error: "" });
</script>

<div class="col" style="gap:3px"><h1 class="h">{title}</h1><p class="p">{sub}</p></div>
{#if phase === "ready"}
  <div class="col"><ItemsList {st} choosing={true} /></div>
  <RemoveWarning {st} />
  {#if wz.reviewError}<div role="alert" class="alert bad"><span class="b">{wz.reviewError}</span></div>{/if}
  <div class="row" style="font-size:12.5px;color:var(--label)">
    <span class="dot ok" aria-hidden="true"></span><span class="grow">Installs from {SOURCE_WORDS[src]}{total ? ", " + L.mb(total) + " in all" : ""}.</span>
    <button type="button" class="link" data-act="other" aria-expanded={wz.otherOpen} onclick={() => (wz.otherOpen = !wz.otherOpen)}>{wz.otherOpen ? "Hide" : "Install another way"}</button>
  </div>
  {#if wz.otherOpen}
    <div class="col" role="radiogroup" aria-label="Where to install from">
      {#each sources as [id, n, d] (id)}
        <button
          type="button"
          role="radio"
          class="choice"
          aria-checked={src === id}
          data-act="source"
          data-v={id}
          onclick={() => {
            wz.source = id;
            wz.reviewKey = "";
            void st.loadReview();
          }}><span class="n">{n}</span><span class="d">{d}</span></button
        >
      {/each}
    </div>
  {/if}
  {#if src === "file"}
    <div class="card col" style="padding:10px 12px">
      <label class="lab"
        >Installers and their signatures<input
          id="files"
          type="file"
          multiple
          accept=".deb,.exe,.msi,.zip,.minisig"
          data-act="files"
          onchange={(e) => void st.uploadFiles([...(e.currentTarget.files ?? [])])}
        /><span class="hint"
          >Choose each installer together with its .minisig file (for example vesper-oriel_….deb and vesper-oriel_….deb.minisig). Each is checked against Vesper's signing keys.</span
        ></label
      >
      {#each wz.files as x, i (x.name + i)}
        <div class="row" style="font-size:12.5px">
          <span class="dot {x.ok ? 'ok' : x.busy ? 'work' : 'bad'}" aria-hidden="true"></span><span class="grow">{x.name}</span><span class={x.ok ? "c-ok" : x.busy ? "c-work" : "c-bad"}>{x.text}</span>
        </div>
      {/each}
    </div>
  {/if}
  <div class="card prompt">
    <div class="mock" aria-hidden="true">
      <b>{linux ? "Authentication required" : "User Account Control"}</b><span>{linux ? "Enter your password to install Vesper." : "Do you want to allow this app to make changes to your device? Vesper Launcher"}</span
      ><span class="row" style="gap:4px;justify-content:flex-end"><span class="yes">{linux ? "Authenticate" : "Yes"}</span><span class="no">{linux ? "Cancel" : "No"}</span></span>
    </div>
    <span class="txt"
      >{linux
        ? "When you press Install, this PC may ask for its password. That's normal: it's the PC checking you're allowed to install software. Type the password you use to log in to this PC."
        : "When you press Install, Windows may ask this question, sometimes more than once. Choose Yes each time. That's Windows checking you meant to install something."}</span
    >
  </div>
  {#if wz.error}<div role="alert" class="alert bad"><span class="b">{wz.error}</span></div>{/if}
{:else}
  <div class="col">
    {#each prods as p (p.key + p.action)}
      {@const g = L.progress(p)}
      {@const what = p.action === "remove" ? "Being removed from this PC" : p.action === "join" ? "Joining the site" : (st.machine?.products?.find((x) => x.key === p.key)?.what ?? "")}
      <div class="card item">
        <div class="top">
          <span class="col grow" style="gap:1px"><span class="nm">{p.name}</span><span class="wh">{what}</span></span><span
            class="st {g.failed || p.phase === 'stopped' ? 'c-bad' : g.bar === 'ok' ? 'c-ok' : ''}">{g.text}</span
          >
        </div>
        <div class="bar" role="progressbar" aria-label={p.name} aria-valuemin="0" aria-valuemax="100" aria-valuenow={g.pct}><div class={g.bar} style="width:{g.pct}%"></div></div>
      </div>
    {:else}
      <div class="empty">Starting…</div>
    {/each}
  </div>
  {#if phase === "fail"}
    <div role="alert" class="alert bad">
      <span class="t">{failTitle}</span><span class="b">{failRest}</span>
      <div class="row">
        <button type="button" class="btn pri" data-act="run-retry" onclick={() => void st.act(() => st.retryRun())}>Try again</button><button type="button" class="btn" data-act="other-way" onclick={otherWay}
          >Install another way</button
        ><span class="grow"></span>
        {#if details}<button type="button" class="link" data-act="details" aria-expanded={wz.detailsOpen} onclick={() => (wz.detailsOpen = !wz.detailsOpen)}
            >{wz.detailsOpen ? "Hide details" : "Details"}</button
          >{/if}
      </div>
      {#if wz.detailsOpen && details}<span class="details">{details}</span>{/if}
    </div>
  {:else if phase === "stopped"}
    <div role="status" class="alert warn">
      <span class="t">Stopped</span><span class="b">What's already downloaded is kept. Carry on when you're ready: it picks up from where it stopped.</span>
      <div class="row">
        <button type="button" class="btn pri" data-act="run-retry" onclick={() => void st.act(() => st.retryRun())}>Carry on</button><button type="button" class="btn" data-act="other-way" onclick={otherWay}
          >Install another way</button
        >
      </div>
    </div>
  {:else if phase === "ok"}
    <div role="status" class="alert ok">
      <Tick /><span
        >{installedNames.length ? installedNames.join(", ") + (installedNames.length > 1 ? " are" : " is") + " installed. " : ""}{wz.manage || creates
          ? "Press Next to finish."
          : "Next, join your church's site."}</span
      >
    </div>
  {/if}
  {#each run?.notes ?? [] as n, i (i)}<p class="p">{n}</p>{/each}
{/if}
