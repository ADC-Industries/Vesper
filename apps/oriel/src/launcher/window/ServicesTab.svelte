<script lang="ts">
  // Services (behind the gear, on a PC with the Vesper server): what the server on this PC does,
  // a line each: how it is, who and what uses it now, a switch and Restart. Everyone at this PC
  // sees it; a change needs the site's admin password, when the site has one.
  import { onMount } from "svelte";
  import { SERVICE_BUSY, canRestart, serviceLight, serviceNote } from "@vesper/client";
  import { formatWhen } from "@vesper/client/site";
  import { ServicesState } from "../services.svelte";
  import type { LauncherState } from "../state.svelte";
  import ServiceDialog from "./ServiceDialog.svelte";

  let { st }: { st: LauncherState } = $props();
  // svelte-ignore state_referenced_locally
  const sv = new ServicesState(st.api);
  onMount(() => {
    sv.open();
    return () => sv.close();
  });
  const DOT = { ok: "ok", warn: "work", error: "bad", off: "off", info: "info" } as const;
  const WORD = { ok: "c-ok", warn: "c-work", error: "c-bad", off: "c-off", info: "c-upd" } as const;
  let fixed = $derived(sv.silent || sv.restarting || !!sv.busy);
</script>

{#if sv.silent}
  <div class="alert warn" role="status" data-testid="services-silent">
    <span class="t">The Vesper server on this PC doesn't answer</span>
    <span class="b"
      >{sv.data ? `This is how it was ${formatWhen(sv.data.at)}. ` : ""}It may still be starting. If this stays, look at Vesper server in Programs, or restart this computer when nobody is using it.</span
    >
  </div>
{/if}
{#if sv.restarting}
  <p class="hint" role="status" data-testid="services-restarting">Core is restarting. The Vesper server on this PC answers again in a few seconds.</p>
{/if}
{#if sv.failed}
  <div class="alert bad" role="alert" data-testid="services-failed"><span class="b">{sv.failed}</span></div>
{/if}
{#if sv.data}
  <ul class="card list" aria-label="Services of this PC's Vesper server" data-testid="launcher-services">
    {#each sv.data.services as s (s.id)}
      {@const working = sv.busy?.id === s.id ? sv.busy.act : sv.restarting && s.id === "core" ? "restart" : null}
      {@const light = working ? { status: "info" as const, text: SERVICE_BUSY[working] } : serviceLight(s)}
      {@const tone = sv.silent ? "off" : light.status}
      {@const note = serviceNote(s)}
      <li data-service={s.id}>
        <span class="what"><span class="n">{s.name}</span><span class="d">{s.about}</span></span>
        <span class="how">
          <span class="light {WORD[tone]}"><span class="dot {DOT[tone]}" aria-hidden="true"></span>{light.text}</span>
          {#if note}<span class="d" class:c-bad={s.state === "down"}>{note}</span>{/if}
        </span>
        <span class="uses"><span class="cap2">In use by</span>{#each s.uses as u, i (i)}<span>{u.text}</span>{:else}<span class="d">–</span>{/each}</span>
        <span class="sw">
          {#if !s.locked}<button type="button" role="switch" class="switch" aria-checked={s.enabled} aria-label={s.name} data-act="service-switch" disabled={fixed} onclick={() => void sv.change(s, s.enabled ? "off" : "on")}
              ><span class="knob" aria-hidden="true"></span></button
            >{/if}
        </span>
        {#if canRestart(s)}<button type="button" class="btn sm" data-act="service-restart" disabled={fixed || !s.enabled} onclick={() => void sv.change(s, "restart")}>Restart<span class="sr">{" "}{s.name}</span></button>{/if}
        {#if s.locked}<span class="d locked">{s.locked}</span>{/if}
      </li>
    {/each}
  </ul>
  <span class="hint">Turned off, a service doesn't run on this PC. Its settings and files stay, and turning it on brings all of it back.</span>
{:else if !sv.silent}
  <p class="empty">Reading…</p>
{/if}
<ServiceDialog {sv} />

<style>
  .list {
    flex: none;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: grid;
    grid-template-columns: minmax(0, 1.2fr) minmax(0, 1.1fr) minmax(0, 1.5fr) 76px minmax(66px, auto);
    align-items: start;
    gap: 4px 14px;
    padding: 11px 14px;
  }
  li + li {
    border-top: 1px solid var(--line);
  }
  .what,
  .how,
  .uses {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .n {
    font-weight: 650;
  }
  .d {
    font-size: 12px;
    line-height: 1.4;
    color: var(--label);
  }
  .d.c-bad {
    color: var(--bad-text);
  }
  .light {
    display: flex;
    align-items: baseline;
    gap: 7px;
  }
  .uses {
    font-size: 12.5px;
  }
  .cap2 {
    font-size: 11px;
    color: var(--meta);
  }
  .switch {
    position: relative;
    display: block;
    width: 38px;
    height: 22px;
    padding: 0;
    border: 0;
    border-radius: 11px;
    background: var(--line-2);
    cursor: pointer;
  }
  .switch[aria-checked="true"] {
    background: var(--ok);
  }
  .knob {
    position: absolute;
    top: 3px;
    left: 3px;
    width: 16px;
    height: 16px;
    border-radius: 50%;
    background: #fff;
  }
  .switch[aria-checked="true"] .knob {
    left: 19px;
  }
  /* A narrow window: the switch and Restart beside the name, the rest under it. */
  .locked {
    grid-column: 1 / -1;
  }
  @media (max-width: 600px) {
    li {
      grid-template-columns: minmax(0, 1fr) auto auto;
      align-items: center;
    }
    .what {
      grid-area: 1 / 1;
    }
    .sw {
      grid-area: 1 / 2;
    }
    li > .btn {
      grid-area: 1 / 3;
    }
    .how {
      grid-area: 2 / 1 / 3 / 4;
    }
    .uses {
      grid-area: 3 / 1 / 4 / 4;
    }
  }
</style>
