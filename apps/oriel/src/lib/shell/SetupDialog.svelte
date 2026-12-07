<script lang="ts">
  // Oriel's setup wizard (pages/site/SetupWizard.svelte) in a dialog: shown on connecting to a
  // site that isn't set up while this window holds its setup (`SiteStatus.setup.youHold`).
  // "Finish later" closes it for this connection; Site ▸ Security offers it again.
  import { Dialog } from "@vesper/ui";
  import SetupWizard from "../pages/site/SetupWizard.svelte";
  import { siteState, sitePage } from "../state/site.svelte";
  import { session } from "../state/session.svelte";
  import type { ImportProPresenter } from "../site/setup.svelte";
  import { importProPresenter as openPpImport } from "../state/ppImport.svelte";
  import { isTauri } from "../tauri";

  // The ProPresenter importer (File ▸ Import) offered in step 1: desktop Oriel only (it reads
  // the library on this computer).
  const importProPresenter: ImportProPresenter | undefined = isTauri() ? openPpImport : undefined;

  $effect(() => {
    // The password's state and the users, for step 2.
    void sitePage.loadSettings();
    void sitePage.loadSecurity();
  });

  const later = () => (siteState.setupLater = true);
</script>

{#if sitePage.status}
  <Dialog title="Set up the site" onclose={later} width={760} escape>
    <SetupWizard
      setup={sitePage.status.setup}
      you={sitePage.status.you}
      users={sitePage.users}
      adminPasswordSet={sitePage.settings ? sitePage.settings.adminPasswordSet : null}
      siteName={sitePage.status.nameSet ? sitePage.status.name : (session.server?.name ?? "")}
      collectionName={siteState.codex?.collectionName ?? ""}
      actions={sitePage.setupActions()}
      {importProPresenter}
      ontakeover={() => void sitePage.takeOverSetup()}
      onlater={later}
      ondone={() => session.conn?.pushNotice("info", "The site is set up. Its access can be changed later in Site ▸ Security.", "site:setup")}
    />
  </Dialog>
{/if}
