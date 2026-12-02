// This PC's products as the Launcher's window reads them: the shared machine state
// (lib/site/machine.svelte.ts) on the Launcher's local API instead of the site server's
// pass-through. The window is on the machine itself and needs no admin: it may do everything
// (uninstalling the Vesper server too, as the Launcher allows only from this machine).

import type { CatalogueProduct, UpdateOutcome } from "$protocol";
import type { MachineAct, MachineSnapshot, MachineSource } from "../lib/site/machine.svelte";
import { LauncherError, type LauncherApi } from "./api";
import type { Overview } from "./types";

/** The Launcher's local API as a machine source; `onOverview` gets each overview it reads (the
 *  window shows the rest of it: the setup, the site, the run). */
export function launcherMachineSource(api: LauncherApi, onOverview?: (ov: Overview | null) => void): MachineSource {
  return {
    local: () => true,
    admin: () => true,
    async snapshot(): Promise<MachineSnapshot> {
      let ov: Overview;
      try {
        ov = await api.call<Overview>("GET", "/overview");
      } catch (e) {
        onOverview?.(null);
        if (e instanceof LauncherError) throw e;
        return { reachable: false, problem: "The Vesper Launcher service isn't answering.", updates: {} };
      }
      onOverview?.(ov);
      const s = ov.status;
      return {
        reachable: true,
        launcher: { machineId: s.machineId ?? ov.setup.machineId, machineName: s.machineName, launcherVersion: s.launcherVersion, platform: s.platform, roles: s.roles ?? [], products: s.products, health: s.health },
        updates: ov.available ?? {},
      };
    },
    async catalogue(): Promise<CatalogueProduct[]> {
      return (await api.call<{ products: CatalogueProduct[] }>("GET", "/catalogue")).products;
    },
    async act(a: MachineAct): Promise<UpdateOutcome | null> {
      const p = encodeURIComponent(a.product);
      switch (a.type) {
        case "start":
        case "stop":
          await api.call("POST", `/products/${p}/${a.type}`, {});
          return null;
        case "restart":
          await api.call("POST", `/products/${p}/stop`, {});
          await api.call("POST", `/products/${p}/start`, {});
          return null;
        case "uninstall":
          await api.call("POST", `/products/${p}/uninstall`, {});
          return null;
        case "rollback":
          return api.call<UpdateOutcome>("POST", "/actions", { type: "rollback", product: a.product });
        case "update":
        case "install":
          return api.call<UpdateOutcome>("POST", "/actions", { type: a.type, product: a.product, version: a.version });
      }
    },
  };
}
