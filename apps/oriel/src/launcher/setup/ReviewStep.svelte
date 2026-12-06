<script lang="ts">
  // Add or remove products: what is kept, installed and removed, before anything happens.
  import * as L from "../logic";
  import type { LauncherState } from "../state.svelte";
  import type { ReviewRow } from "../types";
  import ItemsList from "./ItemsList.svelte";
  import RemoveWarning from "./RemoveWarning.svelte";

  let { st }: { st: LauncherState } = $props();
  let wz = $derived(st.wz!);
  let r = $derived(wz.review);
  let rows = $derived<[string, string, ReviewRow][]>(
    r
      ? [
          ...r.kept.map((x): [string, string, ReviewRow] => ["Kept", "", x]),
          ...r.installed.map((x): [string, string, ReviewRow] => ["Installed", "background:var(--ok-bg);color:var(--ok-soft)", x]),
          ...r.removed.map((x): [string, string, ReviewRow] => ["Removed", "background:var(--bad-bg);color:var(--bad-text)", x]),
        ]
      : [],
  );
</script>

<div class="col" style="gap:3px">
  <h1 class="h">Make these changes to this PC?</h1>
  <p class="p">Nothing happens until you press the button below.{r?.downloadBytes ? " " + L.mb(r.downloadBytes) + " to download." : ""}</p>
</div>
{#if wz.reviewError}<div role="alert" class="alert bad"><span class="b">{wz.reviewError}</span></div>{/if}
{#if r}
  <div class="col">
    {#each rows as [tag, style, x] (tag + x.key)}
      <div class="card review-row">
        <span class="tg"><span class="tag" {style}>{tag}</span></span><span class="col grow" style="gap:1px"
          ><span style="font-weight:700">{x.name}</span><span style="font-size:12px;color:var(--label);line-height:1.45">{x.detail}</span></span
        >
      </div>
    {/each}
  </div>
{:else if !wz.reviewError}
  <div class="empty">Working out what changes…</div>
{/if}
<RemoveWarning {st} />
<details class="card" style="padding:10px 12px" open={Object.keys(wz.over).length > 0}>
  <summary class="link" style="font-weight:600">Tick or untick products</summary>
  <p class="p" style="margin:8px 0">Tick what you want on this PC and untick what you don't. The list above follows.</p>
  <div class="col"><ItemsList {st} choosing={true} /></div>
</details>
{#if wz.error}<div role="alert" class="alert bad"><span class="b">{wz.error}</span></div>{/if}
