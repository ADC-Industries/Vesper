<script lang="ts">
  import { onMount } from "svelte";
  import ConnectScreen from "@vesper/ui/ConnectScreen.svelte";
  import { isTauri } from "@vesper/client";
  import Mark from "./lib/Mark.svelte";
  import MainView from "./lib/MainView.svelte";
  import { ADMIN_APP, APP_FULL_NAME } from "./lib/config";
  import { creds } from "./lib/creds";
  import { session } from "./lib/session.svelte";

  let booted = $state(false);

  onMount(() => {
    // The desktop app starts on the connect screen (this PC's server, the linked ones and the
    // ones on the network). A browser (development) connects to the server that served it, or
    // the last one, by itself.
    if (!isTauri()) {
      void session.autoConnect().finally(() => (booted = true));
      return;
    }
    booted = true;
    // The PC's Transept key from this PC's Vesper Launcher, when it is in a site: the connect
    // screen lists that site as Linked, and connecting there needs no pairing.
    void session.link.fromLauncher();
  });
</script>

{#if session.view === "main" && session.conn}
  {#key session.conn}
    <MainView />
  {/key}
{:else}
  <ConnectScreen {booted} link={session.link} {creds} appName={APP_FULL_NAME} adminApp={ADMIN_APP}>
    {#snippet logo()}<Mark size={40} tile />{/snippet}
  </ConnectScreen>
{/if}
