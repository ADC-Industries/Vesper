<script lang="ts">
  // The setup's frame: its title and steps, the step shown, and its footer (Back, the main
  // button and a note). The first-run setup, or Add or remove products (`wz.manage`).
  import { untrack } from "svelte";
  import * as L from "../logic";
  import type { LauncherState } from "../state.svelte";
  import { footerFor, shownStep, type BackAct, type FootAct } from "../wizard";
  import AppIcon from "../AppIcon.svelte";
  import RoleStep from "./RoleStep.svelte";
  import ServerStep from "./ServerStep.svelte";
  import ReviewStep from "./ReviewStep.svelte";
  import InstallStep from "./InstallStep.svelte";
  import JoinStep from "./JoinStep.svelte";
  import DoneStep from "./DoneStep.svelte";

  let { st }: { st: LauncherState } = $props();
  let wz = $derived(st.wz!);
  let s = $derived(st.steps());
  let step = $derived(shownStep(st));
  let f = $derived(footerFor(st));
  let closable = $derived(L.setupClosable(st.machine, st.ov, wz.manage));

  // A step the order no longer has (the role changed): the one it falls back to.
  $effect(() => {
    if (wz.step !== step) wz.step = step;
  });
  // Approved while the join step waits: done.
  $effect(() => {
    if (step === "join" && st.ov?.setup.join.state === "joined" && !wz.joinedBy) {
      wz.joinedBy = "approval";
      wz.step = "done";
    }
  });
  // The review follows the choice (the review step, and the install step before it starts).
  $effect(() => {
    if (step === "review" || (step === "install" && st.installPhase() === "ready")) {
      JSON.stringify(st.choice());
      untrack(() => void st.loadReview());
    }
  });

  function act(a: FootAct) {
    void st.act(async () => {
      switch (a) {
        case "next":
          return st.next();
        case "apply":
          return st.apply();
        case "install-skip":
          return st.skipInstall();
        case "to-join":
          wz.step = "join";
          return;
        case "to-done":
          wz.step = "done";
          wz.joinedBy = "created";
          return;
        case "join":
          return st.join();
        case "join-tv":
          return st.joinOnTv();
        case "done-oriel":
          return st.finish(true);
        case "done-close":
          return st.finish(false);
      }
    });
  }
  function back(a: BackAct) {
    void st.act(() => (a === "run-cancel" ? st.cancelRun() : a === "join-cancel" ? st.cancelJoin() : st.back()));
  }
</script>

<div class="frame setup">
  <header class="wz-head">
    <AppIcon product="vesper-launcher" size={24} /><span class="ttl">{wz.manage ? "Add or remove products" : "Set up Vesper on this PC"}</span><span class="grow"></span>
    <ol class="steps" aria-label="Steps">
      {#each s.order as id, i (id)}
        <li aria-current={i === s.idx ? "step" : undefined} class={i < s.idx ? "past" : ""}>
          <span class="num" aria-hidden="true">{i < s.idx ? "✓" : i + 1}</span>{L.STEP_NAMES[id]}{#if i < s.idx}<span class="sr">{" "}(done)</span>{/if}{#if i < s.order.length - 1}<span
              class="gap"
              aria-hidden="true"
            ></span>{/if}
        </li>
      {/each}
    </ol>
    {#if closable}<button type="button" class="link" data-act="setup-close" onclick={() => st.closeSetup()}>Close</button>{/if}
  </header>
  <main class="scroll wz-main" id="main">
    {#if step === "role"}<RoleStep {st} />
    {:else if step === "server"}<ServerStep {st} />
    {:else if step === "review"}<ReviewStep {st} />
    {:else if step === "install"}<InstallStep {st} />
    {:else if step === "join" && !(st.ov?.setup.join.state === "joined" && !wz.joinedBy)}<JoinStep {st} />
    {:else}<DoneStep {st} />{/if}
  </main>
  <footer class="wz-foot">
    <span class="note">{f.note}</span>
    {#if f.back}<button type="button" class="btn" data-act={f.backAct} onclick={() => back(f.backAct)}>{f.backLabel}</button>{/if}
    <button type="button" class="btn pri" data-act={f.act} disabled={f.off} onclick={() => act(f.act)}>{f.label}</button>
  </footer>
</div>
