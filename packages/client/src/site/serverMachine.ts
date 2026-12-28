// The site server's own machine (README "Site access and pairing", "The server machine's
// Launcher"): its products and services as its Vesper Launcher reports them
// (`GET /server-machine`), and what an admin may ask of them (`POST /server-machine/actions`):
// Restart, Install, Update, Uninstall. The server passes them on to the Launcher over loopback.
// Uninstalling the Vesper server itself is only for the server machine (a trusted local
// request): elsewhere it is shown, disabled, with why. Plain TypeScript, unit tested.

import type { CatalogueProduct, LauncherProduct, ServerMachineAction, ServerMachineStatus } from "$protocol";
import type { RestClient } from "../rest";
import { addVersion, productName } from "./updateWords";

export class ServerMachineClient {
  constructor(readonly rest: RestClient) {}
  /** The machine's Launcher and its products (admins). */
  status = () => this.rest.get<ServerMachineStatus>("/server-machine");
  /** Asks the machine's Launcher to do `action` (admins): `202` with the status it had. */
  act = (action: ServerMachineAction) => this.rest.request<ServerMachineStatus>("POST", "/server-machine/actions", action);
}

/** The products the Launcher uninstalls (others are its own parts or not its to remove). */
export const UNINSTALLABLE = ["vesper", "vesper-oriel", "vesper-site-manager", "vesper-mosaic-display"];

/** The Vesper server itself: uninstalled only from its own machine. */
export const SERVER_PRODUCT = "vesper";

/** Why uninstalling the server is off in a browser elsewhere. */
export const SERVER_UNINSTALL_LOCAL = "Only on the server machine: open this page in a browser there, or use its Vesper Launcher.";

/** One thing an admin may ask of the machine, for a button and its confirmation. */
export interface MachineAction {
  action: ServerMachineAction;
  label: string;
  /** Why it can't be asked now (the button is disabled, this is its tooltip), or null. */
  disabled: string | null;
  danger: boolean;
  confirm: { title: string; text: string; ok: string };
}

/** Who asks: an admin (effective role), and whether this browser is the server machine. */
export interface Asker {
  admin: boolean;
  /** A trusted local request: the browser runs on the server machine itself. */
  local: boolean;
}

const BUSY = new Set(["updating", "rollingBack", "starting"]);

/**
 * What may be asked of an installed product: Restart (a service the Launcher runs), Update (to
 * `update`, the newer version the site's channel has for this machine) and Uninstall (only the
 * products the Launcher uninstalls; the Vesper server only from the server machine).
 */
export function productActions(p: LauncherProduct, who: Asker, update: string | null, machine: string): MachineAction[] {
  const name = p.name || productName(p.product);
  const notAdmin = who.admin ? null : "Only a site admin can do this. Unlock admin or sign in as an admin.";
  const busy = BUSY.has(p.state) ? `${name} is ${p.state === "rollingBack" ? "rolling back" : p.state} right now.` : null;
  const out: MachineAction[] = [];
  out.push({
    action: { type: "restart", product: p.product },
    label: "Restart",
    disabled: notAdmin ?? (p.state === "installed" ? `${name} isn't a service the Launcher runs.` : busy),
    danger: false,
    confirm: {
      title: `Restart ${name}?`,
      text:
        p.product === SERVER_PRODUCT
          ? `The Vesper server on ${machine} stops and starts again. Shows on its screens go dark for a few seconds, and this page reconnects.`
          : `${name} on ${machine} stops and starts again.`,
      ok: "Restart",
    },
  });
  if (update) {
    out.push({
      action: { type: "update", product: p.product, version: update },
      label: `Update to ${update}`,
      disabled: notAdmin ?? busy,
      danger: false,
      confirm: {
        title: `Update ${name} to ${update}?`,
        text: `${machine}'s Launcher installs ${name} ${update} and restarts it${p.product === SERVER_PRODUCT ? ": shows on its screens stop for a moment" : ""}. If it doesn't start, it goes back to ${p.version ?? "the version before"}.`,
        ok: "Update",
      },
    });
  }
  if (UNINSTALLABLE.includes(p.product)) {
    const server = p.product === SERVER_PRODUCT;
    out.push({
      action: { type: "uninstall", product: p.product },
      label: "Uninstall",
      disabled: notAdmin ?? (server && !who.local ? SERVER_UNINSTALL_LOCAL : busy),
      danger: true,
      confirm: {
        title: `Uninstall ${name}?`,
        text: server
          ? `The Vesper server is removed from ${machine}: its screens, its site and this page stop. Its data stays on the disk. Install it again from the Vesper Launcher.`
          : `${name} is removed from ${machine}, and its Launcher stops managing it.`,
        ok: "Uninstall",
      },
    });
  }
  return out;
}

/** "Install" for what the site's channel has for this machine and it doesn't have yet. */
export function installActions(catalogue: CatalogueProduct[], installed: LauncherProduct[], who: Asker, machine: string): MachineAction[] {
  const have = new Set(installed.map((p) => p.product));
  const out: MachineAction[] = [];
  for (const c of catalogue) {
    const version = addVersion(c);
    if (have.has(c.product) || !version) continue;
    out.push({
      action: { type: "install", product: c.product, version },
      label: `Install ${c.name} ${version}`,
      disabled: who.admin ? null : "Only a site admin can do this. Unlock admin or sign in as an admin.",
      danger: false,
      confirm: { title: `Install ${c.name}?`, text: `${machine}'s Launcher installs ${c.name} ${version}. It takes a few minutes; the list shows how it went.`, ok: "Install" },
    });
  }
  return out;
}

/** What a refused action means, in words (`403`, `404`, `409`, `503` from the server). */
export function actionProblem(status: number, message: string): string {
  if (status === 403) return message || SERVER_UNINSTALL_LOCAL;
  if (status === 503) return "The server machine's Launcher doesn't answer. Is the Vesper Launcher running there?";
  return message;
}
