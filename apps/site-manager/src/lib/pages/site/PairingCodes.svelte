<script lang="ts">
  // Pairing codes (README "Site access and pairing"): the server's rolling code, live (it
  // changes when used, every 10 minutes and after 10 wrong codes; the caller reads it again on
  // `siteChanged pairingCodes` and when `onexpired` says one ran out), the role it gives, and
  // one-time codes made with a role (New pairing code ▸ Operator / Admin) with their countdown
  // and Cancel. Reusable: it gets the codes and says what was asked.
  import type { PcRole, SitePairingCode } from "$protocol";
  import { onDestroy } from "svelte";
  import { Button } from "@vesper/ui";
  import { PC_ROLE_NAME, codesStale, rollingRoleText, secondsLeft } from "./access";
  import { mmss, spacedCode } from "./logic";

  let {
    code,
    minted,
    readAt,
    newCodeId = null,
    problem = null,
    canAdmin,
    onmint,
    oncancel,
    onexpired,
  }: {
    /** The rolling code (null: not readable here). */
    code: SitePairingCode | null;
    /** One-time codes still waiting. */
    minted: SitePairingCode[];
    /** When the codes were read (ms). */
    readAt: number;
    /** The one-time code made last in this window: shown large. */
    newCodeId?: number | null;
    /** Why the codes couldn't be read (not an admin, a relay without one yet). */
    problem?: string | null;
    canAdmin: boolean;
    onmint: (role: PcRole) => void;
    oncancel: (c: SitePairingCode) => void;
    /** A code shown ran out: read them again. */
    onexpired: () => void;
  } = $props();

  let now = $state(Date.now());
  const tick = setInterval(() => (now = Date.now()), 1000);
  onDestroy(() => clearInterval(tick));

  // Asked once per read: a code that ran out is replaced by the server.
  let askedFor = 0;
  $effect(() => {
    if (readAt && askedFor !== readAt && codesStale([code, ...minted], readAt, now)) {
      askedFor = readAt;
      onexpired();
    }
  });
  let fresh = $derived(minted.find((c) => c.id === newCodeId) ?? null);
  let others = $derived(minted.filter((c) => c !== fresh));
</script>

<section class="st-card" aria-labelledby="rolling-h" data-testid="rolling-code">
  <h2 id="rolling-h">Code for the next device</h2>
  {#if code}
    {@const left = secondsLeft(code, readAt, now)}
    <div class="st-row">
      <span class="digits big" aria-label={`Pairing code ${code.code.split("").join(" ")}`}>{spacedCode(code.code)}</span>
      <span class="role {code.role}">{PC_ROLE_NAME[code.role]}</span>
      <span class="st-meta tab-nums">changes in {mmss(left)}, and as soon as a PC uses it</span>
    </div>
    <span class="st-meta">{rollingRoleText(code)}</span>
  {:else if problem}
    <span class="st-meta">{problem}</span>
  {:else}
    <span class="st-empty">Reading…</span>
  {/if}
  <ol class="how">
    <li>Install Vesper Launcher on the new computer or display box and open it.</li>
    <li>Choose to join this site.</li>
    <li>Type this code. Without a code it asks, and shows up under Waiting to be let in.</li>
  </ol>
</section>

<section class="st-card" aria-labelledby="minted-h" data-testid="minted-codes">
  <div class="st-row">
    <h2 id="minted-h" class="st-grow">A code with a role you choose</h2>
    <Button size="sm" disabled={!canAdmin} onclick={() => onmint("operator")}>New Operator code</Button>
    <Button size="sm" disabled={!canAdmin} onclick={() => onmint("admin")}>New Admin code</Button>
  </div>
  <span class="st-meta">An Operator runs the show; an Admin may also change the site. The code works once, for 10 minutes.</span>
  {#if fresh}
    {@const left = secondsLeft(fresh, readAt, now)}
    <div class="fresh" data-testid="minted-code-new">
      <span class="digits big" aria-label={`One-time code ${fresh.code.split("").join(" ")}`}>{spacedCode(fresh.code)}</span>
      <span class="role {fresh.role}">{PC_ROLE_NAME[fresh.role]}</span>
      <span class="st-meta tab-nums">ends in {mmss(left)}</span>
      <span class="st-grow"></span>
      <Button size="sm" onclick={() => oncancel(fresh)}>Cancel code</Button>
    </div>
  {/if}
  {#each others as c (c.id)}
    {@const left = secondsLeft(c, readAt, now)}
    <div class="st-row minted">
      <span class="digits">{spacedCode(c.code)}</span>
      <span class="role {c.role}">{PC_ROLE_NAME[c.role]}</span>
      <span class="st-meta tab-nums">ends in {mmss(left)}{c.madeBy ? ` · made by ${c.madeBy}` : ""}</span>
      <span class="st-grow"></span>
      {#if canAdmin}<Button size="sm" onclick={() => oncancel(c)}>Cancel</Button>{/if}
    </div>
  {/each}
</section>

<style>
  .how {
    margin: 0;
    padding-left: 20px;
    color: var(--text-2);
    line-height: 1.6;
  }
  .digits {
    font-family: var(--mono);
    font-weight: 700;
    letter-spacing: 0.12em;
    font-variant-numeric: tabular-nums;
  }
  .digits.big {
    font-size: 28px;
    line-height: 1.1;
  }
  .tab-nums {
    font-variant-numeric: tabular-nums;
  }
  .role {
    padding: 1px 8px;
    border-radius: 9px;
    background: var(--surface-raised);
    font-size: var(--fs-xs);
    font-weight: 700;
    letter-spacing: 0.04em;
    text-transform: uppercase;
  }
  .role.admin {
    background: var(--accent-sel);
    color: var(--text-strong);
  }
  .fresh {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 12px;
    padding: 10px 12px;
    border-radius: var(--r-card);
    border: 1px solid var(--accent);
    background: var(--surface-app);
  }
  .minted {
    padding-top: 6px;
    border-top: 1px solid var(--line);
  }
</style>
