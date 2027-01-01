<script lang="ts">
  // One phone's or browser's details under Devices: when it paired, the in-ear mixes or packs it
  // was given (read only: they are given in Cantor | Live), the date it stops, a new code, and Archive (off and
  // kept) or back. Rename and Remove are the row's own (`DevicesTab`).
  import type { Phone, PhoneExpiry, PhonePairing } from "$protocol";
  import { Button } from "@vesper/ui";
  import { useSite } from "../../site/host";
  import { formatWhen } from "./logic";
  import PhoneCode from "./PhoneCode.svelte";
  import { PHONE_EXPIRY, comesBackWithCode, dateValue, expiryOf, givenText, mayMakeCode, newCodeWarning } from "./phones";

  let { phone: p, canAdmin, now }: { phone: Phone; canAdmin: boolean; now: number } = $props();
  const { page: site } = useSite();

  let busy = $state(false);
  let pairing = $state.raw<PhonePairing | null>(null);
  const when = (ms: number) => formatWhen(new Date(ms).toISOString(), now);
  let facts = $derived([`Added ${when(p.createdMs)}`, p.pairedMs ? `paired ${when(p.pairedMs)}` : "never paired", ...(p.lastSeenMs && !p.connected ? [`last seen ${when(p.lastSeenMs)}`] : [])].join(" · "));
  let canCode = $derived(mayMakeCode(p, canAdmin));

  async function run(fn: () => Promise<unknown>) {
    busy = true;
    await fn();
    busy = false;
  }
  const newCode = () =>
    run(async () => {
      const ask = newCodeWarning(p);
      if (ask && !(await site.confirm(`A new code for ${p.name}?`, ask, "New code"))) return;
      pairing = (await site.phoneCode(`Making a new code for ${p.name}`, (s) => s.newPhoneCode(p.id))) ?? pairing;
    });
  const archive = () =>
    run(async () => {
      if (await site.act(`Archiving ${p.name}`, (s) => s.archivePhone(p.id), site.loadPhones)) pairing = null;
    });
  const back = () => run(() => site.act(`Bringing ${p.name} back`, (s) => s.reactivatePhone(p.id), site.loadPhones));
  function setDate(input: HTMLInputElement) {
    const expiresMs = expiryOf(input.value);
    if (expiresMs === undefined) return;
    void run(async () => {
      await site.act(`Changing when ${p.name} stops`, (s) => s.patchPhone(p.id, { expiresMs }), site.loadPhones);
      // (The date kept, also when the change failed.)
      input.value = dateValue(p.expiresMs);
    });
  }
  const setExpiry = (onExpiry: PhoneExpiry) => run(() => site.act(`Changing what happens to ${p.name}`, (s) => s.patchPhone(p.id, { onExpiry }), site.loadPhones));
</script>

<div class="part" data-testid="phone-details">
  <div class="line">
    <span class="st-meta">{facts}</span>
    <span class="st-grow"></span>
    {#if canCode && !pairing}<Button size="sm" disabled={busy} onclick={newCode}>New code</Button>{/if}
    {#if canAdmin}
      {#if p.state !== "archived"}<Button size="sm" disabled={busy} title="Off, and kept here: it can be brought back" onclick={archive}>Archive</Button>
      {:else if !comesBackWithCode(p)}<Button size="sm" disabled={busy} title="On again as it was, without a new code" onclick={back}>Bring back</Button>{/if}
    {/if}
  </div>
  <span class="st-meta" data-testid="phone-mixes">{givenText(p)}</span>
  {#if pairing}<PhoneCode {pairing} onclose={() => (pairing = null)} />{/if}
  {#if canAdmin}
    <div class="line expiry" data-testid="phone-expiry">
      <label>Works until <input type="date" value={dateValue(p.expiresMs)} min={dateValue(now)} disabled={busy} onchange={(e) => setDate(e.currentTarget)} /></label>
      {#if p.expiresMs}
        <label
          >then it is <select value={p.onExpiry} disabled={busy} onchange={(e) => void setExpiry(e.currentTarget.value as PhoneExpiry)}>
            {#each PHONE_EXPIRY as x (x.value)}<option value={x.value}>{x.label}</option>{/each}
          </select></label
        >
        <Button
          size="sm"
          disabled={busy}
          onclick={() => void run(() => site.act(`Changing when ${p.name} stops`, (s) => s.patchPhone(p.id, { expiresMs: null }), site.loadPhones))}>No end date</Button
        >
      {:else}<span class="st-meta">No date: it works until someone archives or removes it.</span>{/if}
    </div>
  {:else if p.expiresMs}
    <span class="st-meta">Works until {new Date(p.expiresMs).toLocaleDateString([], { dateStyle: "medium" })}, then it is {PHONE_EXPIRY.find((x) => x.value === p.onExpiry)?.label}.</span>
  {/if}
</div>

<style>
  .part {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .line {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }
  .expiry {
    gap: 6px 12px;
  }
  input[type="date"] {
    width: 130px;
    height: var(--control-h);
    padding: 0 8px;
    border-radius: var(--r);
    border: 1px solid var(--line);
    background: var(--surface-raised);
    color: var(--text);
    color-scheme: dark;
  }
  label {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
</style>
