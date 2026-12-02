<script lang="ts">
  // The products the setup installs, each with its tick (`choosing`), what it is, and its size
  // or "Installed". Codex follows the site: shown, not ticked.
  import * as L from "../logic";
  import type { LauncherState } from "../state.svelte";

  let { st, choosing }: { st: LauncherState; choosing: boolean } = $props();
  let wz = $derived(st.wz!);
  let t = $derived(st.ticks());
  let rows = $derived(wz.review ? [...wz.review.installed, ...wz.review.kept, ...wz.review.removed] : []);
  let srv = $derived(L.isServerRole(st.roleNow()));
  let list = $derived((st.machine?.products ?? []).filter((p) => p.key !== "codex" || (srv && t.ticked.server)));
  const on = (k: string) => !!t.ticked[k as keyof L.Ticked];
</script>

{#each list as p (p.key)}
  {#if p.key === "codex"}
    <div class="card item" data-key="codex">
      <div class="top">
        {#if choosing}<span style="width:17px;flex:none"></span>{/if}<span class="col grow" style="gap:1px"
          ><span class="nm">{p.name}</span><span class="wh">The library: songs, media, themes and settings</span></span
        >
        <span class="st">{on("codex") ? "Kept on this PC" : "Uses the site's library"}</span>
      </div>
    </div>
  {:else}
    {@const off = !p.available}
    {@const size = rows.find((r) => r.key === p.key)?.sizeBytes}
    {@const status = p.installed ? "Installed" : size ? L.mb(size) : ""}
    {@const tag = !p.available ? "Not on this kind of PC yet" : t.defaults.has(p.key) ? "Suggested" : ""}
    <div class="card item {off ? 'off' : on(p.key) ? '' : 'unticked'}" data-key={p.key}>
      <label
        >{#if choosing}<input
            type="checkbox"
            data-act="tick"
            data-key={p.key}
            checked={on(p.key)}
            disabled={off}
            onchange={() => {
              st.tick(p.key);
              void st.loadReview();
            }}
          />{/if}
        <span class="col grow" style="gap:1px"
          ><span class="row" style="gap:8px"
            ><span class="nm">{p.name}</span>{#if tag}<span class="tag" style="color:{!p.available ? 'var(--warn)' : 'var(--text-2)'}">{tag}</span>{/if}</span
          ><span class="wh">{p.what}</span></span
        >
        <span class="st" style="color:{on(p.key) ? 'var(--text-2)' : 'var(--meta)'}">{status}</span></label
      >
    </div>
  {/if}
{/each}
