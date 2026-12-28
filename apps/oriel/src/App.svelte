<script lang="ts">
  import { onMount } from "svelte";
  import ConnectScreen from "@vesper/ui/ConnectScreen.svelte";
  import Logo from "./lib/components/Logo.svelte";
  import UpdateWaitingPrompt from "./lib/components/UpdateWaitingPrompt.svelte";
  import { APP_FULL_NAME } from "./lib/config";
  import { creds } from "./lib/state/prefs";
  import MainView from "./lib/shell/MainView.svelte";
  import { session } from "./lib/state/session.svelte";
  import { isTauri, launchLink, onLink } from "./lib/tauri";

  let booted = $state(false);

  onMount(() => {
    // The desktop app starts on the connect screen (this PC's server, the linked ones and the
    // ones on the network); a link it was started with connects and opens its page. The browser
    // build is served by a server: it connects to it (or the last one) by itself.
    if (!isTauri()) {
      void session.autoConnect().finally(() => (booted = true));
      return;
    }
    booted = true;
    // The PC's Oriel key from this PC's Vesper Launcher, when it is in a site: the connect
    // screen lists that site as Linked.
    void session.link.fromLauncher();
    let stop = () => {};
    let gone = false;
    void launchLink()
      .then((url) => {
        if (url) void session.followLink(url);
      })
      .catch(() => {});
    void onLink((url) => void session.followLink(url))
      .then((f) => (gone ? f() : (stop = f)))
      .catch(() => {});
    return () => {
      gone = true;
      stop();
    };
  });
</script>

{#if session.view === "main" && session.conn}
  {#key session.conn}
    <MainView conn={session.conn} />
  {/key}
{:else}
  <ConnectScreen {booted} link={session.link} {creds} appName={APP_FULL_NAME} adminApp="Vesper Site Manager">
    {#snippet logo()}<Logo size={40} />{/snippet}
  </ConnectScreen>
{/if}
<!-- Oriel's update waiting until Oriel is closed: asked here, on top of everything. -->
{#if isTauri()}<UpdateWaitingPrompt />{/if}
