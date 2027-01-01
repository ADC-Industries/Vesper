<script lang="ts">
  // Add a device ▸ A phone, or a browser for an in-ear mix: its name, then its pairing code
  // (`PhoneCode`). Operators may add one too, as in Cantor | Live; it is then the site's, for
  // every program.
  import type { PhoneKind, PhonePairing } from "$protocol";
  import { Button } from "@vesper/ui";
  import { useSite } from "../../site/host";
  import PhoneCode from "./PhoneCode.svelte";
  import { PHONE_NAME_MAX } from "./phones";

  let { kind }: { kind: PhoneKind } = $props();
  const WORDS = {
    phone: {
      title: "A phone",
      what: "A musician's phone, for in-ear mixes and talkback. It pairs once with this site and can do nothing else in it.",
      name: "The phone's name",
      such: "Name, such as Drums",
    },
    browser: {
      title: "A browser for an in-ear mix",
      what: "A tablet or phone where a musician sets the mix of their own in-ear pack. It needs no app and plays no sound itself.",
      name: "The browser's name",
      such: "Name, such as Bass tablet",
    },
  } as const;
  let words = $derived(WORDS[kind]);
  const { page: site } = useSite();
  let name = $state("");
  let busy = $state(false);
  let pairing = $state.raw<PhonePairing | null>(null);

  async function add(e: SubmitEvent) {
    e.preventDefault();
    busy = true;
    const made = await site.phoneCode(`Adding the ${kind}`, (s) => s.addPhone(name, kind));
    busy = false;
    if (!made) return;
    pairing = made;
    name = "";
  }
</script>

<section class="st-card" aria-labelledby={`add-${kind}-h`} data-testid={`add-${kind}`}>
  <h2 id={`add-${kind}-h`}>{words.title}</h2>
  <span class="st-meta">{words.what}</span>
  {#if pairing}
    <PhoneCode {pairing} onclose={() => (pairing = null)} />
  {:else}
    <form class="st-row" onsubmit={add}>
      <input type="text" aria-label={words.name} placeholder={words.such} maxlength={PHONE_NAME_MAX} bind:value={name} />
      <Button size="sm" type="submit" disabled={busy}>Show its code</Button>
    </form>
  {/if}
</section>

<style>
  input {
    width: 260px;
  }
</style>
