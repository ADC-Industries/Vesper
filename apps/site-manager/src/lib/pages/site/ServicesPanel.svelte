<script lang="ts">
  // A Vesper server's services, opened from its line in Devices: how each one is, what it does, who and
  // what uses it now, a switch and Restart (admins); on the Codex's line the library it shows.
  // Read again every few seconds while it is open. The questions before a change and their order
  // are the shared `changeService`'s (`@vesper/client`), as in the Launcher's Services tab.
  import type { ServerServices, ServiceId, ServiceStatus } from "$protocol";
  import { onMount } from "svelte";
  import { Button, StatusDot, Switch } from "@vesper/ui";
  import { SERVICES_POLL_MS, SERVICE_BUSY, canRestart, changeService, errorText, serviceActText, serviceAnswer, serviceLight, serviceNote, type ServiceAct, type ServiceAnswer } from "@vesper/client";
  import { useSite } from "../../site/host";
  import { boxCodexOf } from "../../site/boxCodex.svelte";
  import { formatWhen } from "./logic";
  import BoxCodexPicker from "./BoxCodexPicker.svelte";

  let {
    fingerprint,
    name,
    canAdmin,
  }: {
    /** The server's device in the site; null: the server connected to, which has none. */
    fingerprint: string | null;
    name: string;
    canAdmin: boolean;
  } = $props();
  const { page: site } = useSite();
  const codex = boxCodexOf(site);

  let data = $state.raw<ServerServices | null>(null);
  let problem = $state<string | null>(null);
  let busy = $state.raw<{ id: ServiceId; act: ServiceAct } | null>(null);
  /** Its Core restarts: it is away for a few seconds, which isn't a problem. */
  let coming = $derived(site.coreRestarts(fingerprint));
  let gone = false;
  /** Counts the reads and changes: an answer older than the newest one is dropped. */
  let seq = 0;

  async function load() {
    const s = site.client();
    if (!s) return;
    const n = ++seq;
    try {
      const v = await s.services(fingerprint);
      if (n !== seq || gone || (coming && !v.reachable)) return;
      data = v;
      problem = null;
    } catch (e) {
      if (n !== seq || gone || coming) return;
      problem = errorText(e);
      if (data) data = { ...data, reachable: false };
    }
  }
  onMount(() => {
    void load();
    void codex.load();
    const t = setInterval(() => void load(), SERVICES_POLL_MS);
    return () => {
      gone = true;
      clearInterval(t);
    };
  });

  async function change(s: ServiceStatus, act: ServiceAct) {
    if (busy || coming) return;
    const what = serviceActText(s.name, act, name);
    try {
      const v = await changeService(s, act, name, {
        ask: (q) => (gone ? Promise.resolve(false) : site.confirm(q.title, q.text, q.confirm, true, q.uses)),
        send: async (confirm) =>
          (await site.admin<ServiceAnswer>(what, async () => {
            const c = site.client();
            if (!c) return null;
            busy = { id: s.id, act };
            try {
              return await serviceAnswer(act === "restart" ? c.restartService(fingerprint, s.id, { confirm }) : c.setService(fingerprint, s.id, { enabled: act === "on", confirm }));
            } finally {
              busy = null;
            }
          })) ?? null,
      });
      if (v) {
        seq++;
        data = v;
        problem = null;
        if (act === "restart" && s.id === "core") void site.coreRestarted(fingerprint).then(() => (gone ? undefined : load()));
      }
    } catch (e) {
      site.fail(e, what);
    }
    if (!gone) void load();
  }
</script>

<div class="services" data-testid="services-panel" aria-label={`Services of ${name}`} role="group">
  {#if data}
    {#if coming}
      <p class="st-note" role="status" data-testid="services-restarting">Core is restarting. {name} answers again in a few seconds.</p>
    {:else if !data.reachable}
      <p class="away" role="status" data-testid="services-away">{name} can't be reached. This is how it was {formatWhen(data.at)}. Nothing can be switched until it answers again.</p>
    {:else if !canAdmin}
      <p class="st-note">Only an admin can turn services on or off.</p>
    {/if}
    <table class="svc">
      <thead><tr><th>Service</th><th>Status</th><th>In use by</th><th class="sw">On</th><th aria-label="Restart"></th></tr></thead>
      <tbody>
        {#each data.services as s (s.id)}
          {@const light = serviceLight(s)}
          {@const note = serviceNote(s)}
          {@const working = busy?.id === s.id ? busy.act : coming && s.id === "core" ? "restart" : null}
          {@const fixed = !data.reachable || !canAdmin || !!busy || coming}
          {@const picker = s.id === "codex" && !!fingerprint && !!codex.of(fingerprint)}
          <tr class:more={picker} data-service={s.id}>
            <td><span class="st-two"><span class="st-strong">{s.name}</span><span class="st-meta">{s.about}</span></span></td>
            <td class="state">
              <span class="st-two">
                <StatusDot status={working ? "info" : data.reachable ? light.status : "off"} label={working ? SERVICE_BUSY[working] : light.text} />
                {#if note}<span class="st-meta" class:bad={s.state === "down"}>{note}</span>{/if}
              </span>
            </td>
            <td class="uses">
              {#each s.uses as u, i (i)}<div>{u.text}</div>{:else}<span class="st-meta">–</span>{/each}
            </td>
            <td class="sw">
              {#if s.locked}<span class="st-meta">{s.locked}</span>
              {:else}<Switch checked={s.enabled} label={`${s.name} on ${name}`} disabled={fixed} onchange={(on) => void change(s, on ? "on" : "off")} />{/if}
            </td>
            <td class="go">{#if canRestart(s)}<Button size="sm" onclick={() => void change(s, "restart")} disabled={fixed || !s.enabled} aria-label={`Restart ${s.name}`}>Restart</Button>{/if}</td>
          </tr>
          {#if picker && fingerprint}<tr><td colspan="5" class="library"><BoxCodexPicker {fingerprint} /></td></tr>{/if}
        {/each}
      </tbody>
    </table>
  {:else if coming}
    <span class="st-note" role="status">Core is restarting. {name} answers again in a few seconds.</span>
  {:else if problem}
    <p class="st-problem" role="alert">Couldn't read {name}'s services: {problem}</p>
  {:else}
    <span class="st-empty">Reading…</span>
  {/if}
</div>

<style>
  .services {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .away {
    margin: 0;
    color: var(--warn);
    line-height: 1.5;
  }
  table {
    width: 100%;
    border-collapse: collapse;
  }
  .services table.svc th {
    padding: 2px 10px 6px 0;
    border: 0;
    background: none;
    color: var(--text-label);
    text-align: left;
    font-size: var(--fs-sm);
    font-weight: 600;
    letter-spacing: 0;
    text-transform: none;
  }
  .services table.svc td {
    padding: 8px 10px 8px 0;
    border: 0;
    border-top: 1px solid var(--line);
    vertical-align: top;
  }
  .services table.svc th:last-child,
  .services table.svc td:last-child {
    padding-right: 0;
  }
  .state {
    width: 24%;
    min-width: 150px;
  }
  .state :global(.ui-status .label) {
    white-space: normal;
  }
  .services .bad {
    color: var(--danger-text);
  }
  .uses {
    width: 32%;
    line-height: 1.5;
    overflow-wrap: anywhere;
  }
  .services table.svc .sw {
    width: 170px;
  }
  /* A small window: the services' own column keeps its room. */
  @media (max-width: 1150px) {
    .services table.svc .sw {
      width: 130px;
    }
    .services table.svc td:first-child {
      min-width: 125px;
    }
    .uses {
      width: 28%;
    }
  }
  .go {
    width: 1px;
  }
  .services table.svc td.library {
    padding-top: 0;
    border-top: 0;
  }
</style>
