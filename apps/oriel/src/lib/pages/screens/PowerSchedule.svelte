<script lang="ts">
  // Screens ▸ Displays ▸ Display power (lane D10): each Vesper Mosaic Display box's weekly
  // schedule (in the site server's time zone; none: always on) and what holds its displays now,
  // and the editor: tick the boxes (a group), give the changes (days, a time, on or off) and
  // apply. A box's Off / On by hand holds until its next scheduled change; applying a schedule
  // ends those.
  import type { MosaicBox } from "$protocol";
  import { Button, Select, StatusDot } from "@vesper/ui";
  import { mosaicPage } from "../../state/mosaic.svelte";
  import { DAYS, boxPowerNote, eventsOf, rowsOf, sampleRows, scheduleText, toggleDay, type PowerRow } from "./power";

  let { boxes }: { boxes: MosaicBox[] } = $props();

  let picked = $state<string[]>([]);
  let rows = $state<PowerRow[]>([]);
  let editing = $state(false);
  let checked = $derived(eventsOf(rows));
  const ONOFF = [
    { value: "on", label: "On" },
    { value: "off", label: "Off" },
  ];

  function edit(b?: MosaicBox) {
    picked = b ? [b.machine] : boxes.map((x) => x.machine);
    const from = b ?? boxes[0];
    rows = from?.power?.schedule.length ? rowsOf(from.power.schedule) : sampleRows();
    editing = true;
  }
  function pick(machine: string, on: boolean) {
    picked = on ? [...picked, machine] : picked.filter((m) => m !== machine);
  }
  async function apply(alwaysOn = false) {
    const events = alwaysOn ? [] : checked.events;
    if (!alwaysOn && checked.error) return;
    const r = await mosaicPage.setPowerSchedule(picked, events);
    if (r !== undefined) editing = false;
  }
</script>

{#if boxes.length}
  <h2 class="st-section">Display power</h2>
  <p class="st-note">Each display box switches its screens off and on by its weekly schedule (this server's time zone). Off is DPMS (the display goes to standby), and HDMI-CEC for screens that use it. Off or On by hand holds until the box's next scheduled change.</p>
  <div class="st-table-wrap">
    <table class="st" data-testid="mosaic-power-boxes">
      <thead><tr><th>Display box</th><th>Now</th><th>Schedule</th><th aria-label="Actions"></th></tr></thead>
      <tbody>
        {#each boxes as b (b.machine)}
          <tr>
            <td><span class="st-strong">{b.name}</span></td>
            <td><span class="st-two"><StatusDot status={!b.power?.supported ? "warn" : b.power.on ? "ok" : "off"} label={!b.power?.supported ? "Can't switch" : b.power.on ? "On" : "Off"} /><span class="st-meta">{boxPowerNote(b.power)}</span></span></td>
            <td class="sched">{scheduleText(b.power?.schedule)}</td>
            <td class="actions">
              <Button size="sm" onclick={() => b.power && mosaicPage.setBoxPower(b.machine, !b.power.on)} disabled={!b.power?.supported}>{b.power?.on ? "Off" : "On"}</Button>
              <Button size="sm" onclick={() => edit(b)}>Schedule…</Button>
            </td>
          </tr>
        {/each}
      </tbody>
    </table>
  </div>
  {#if !editing}
    <div class="st-row"><Button size="sm" onclick={() => edit()} data-testid="mosaic-power-edit">Schedule for several boxes…</Button></div>
  {:else}
    <div class="st-card editor" data-testid="mosaic-power-editor">
      <div class="st-row boxes">
        <span class="lbl">Boxes</span>
        {#each boxes as b (b.machine)}
          <label class="tick"><input type="checkbox" checked={picked.includes(b.machine)} onchange={(e) => pick(b.machine, e.currentTarget.checked)} /> {b.name}</label>
        {/each}
      </div>
      {#each rows as r, i (i)}
        <div class="st-row change" data-testid="mosaic-power-row">
          <span class="days" role="group" aria-label={`Change ${i + 1}'s days`}>
            {#each DAYS as d, k (d)}
              <button type="button" class="day" class:on={r.days.includes(k)} aria-pressed={r.days.includes(k)} onclick={() => (rows[i] = toggleDay(r, k))}>{d}</button>
            {/each}
          </span>
          <input type="text" class="time" value={r.time} oninput={(e) => (rows[i] = { ...r, time: e.currentTarget.value })} aria-label={`Change ${i + 1}'s time`} placeholder="HH:MM" />
          <Select label={`Change ${i + 1}: on or off`} options={ONOFF} value={r.on ? "on" : "off"} onchange={(v) => (rows[i] = { ...r, on: v === "on" })} />
          <span class="st-meta">{r.days.length === 0 ? "every day" : ""}</span>
          <span class="st-grow"></span>
          <Button size="sm" onclick={() => (rows = rows.filter((_, j) => j !== i))}>Remove</Button>
        </div>
      {/each}
      {#if checked.error}<p class="st-problem">{checked.error}</p>{/if}
      <div class="st-row">
        <Button size="sm" onclick={() => (rows = [...rows, { days: [], time: "08:00", on: true }])}>Add a change</Button>
        <span class="st-grow"></span>
        <Button size="sm" onclick={() => (editing = false)}>Cancel</Button>
        <Button size="sm" onclick={() => apply(true)} disabled={!picked.length}>Always on</Button>
        <Button size="sm" variant="primary" onclick={() => apply()} disabled={!picked.length || !!checked.error || !rows.length} data-testid="mosaic-power-apply">Apply to {picked.length} box{picked.length === 1 ? "" : "es"}</Button>
      </div>
    </div>
  {/if}
{/if}

<style>
  .lbl {
    color: var(--text-label);
    min-width: 48px;
  }
  .sched {
    color: var(--text-2);
  }
  .editor {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .boxes {
    flex-wrap: wrap;
  }
  .tick {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .change {
    flex-wrap: wrap;
  }
  .days {
    display: inline-flex;
    gap: 2px;
  }
  .day {
    min-width: 38px;
    padding: 3px 6px;
    border: 1px solid var(--line);
    border-radius: var(--r);
    background: var(--surface-panel);
    color: var(--text-2);
    font: inherit;
    font-size: var(--fs-sm);
    cursor: pointer;
  }
  .day.on {
    border-color: var(--accent);
    background: var(--accent);
    color: var(--text-strong);
  }
  .time {
    width: 70px;
  }
</style>
