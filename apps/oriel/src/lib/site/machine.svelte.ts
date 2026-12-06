// A machine's products and services as its Vesper Launcher reports them, and what may be asked
// of them, from either side of the same data-source interface (`MachineSource`):
//
// - the web admin panel's Server machine page: the site server passes the server machine's
//   Launcher through (`GET /server-machine`, `POST /server-machine/actions`; the newer versions
//   from the site's update channel, what can be added from its catalogue): `serverMachineSource`;
// - the Launcher's own window (`launcher.html`): the Launcher's local API on this PC
//   (`GET /launcher/v1/overview`, `POST …/actions`, start, stop, uninstall):
//   `launcherMachineSource` (src/launcher/machineSource.ts).
//
// The state reads the source, works out each product's actions (`productActions`), and sends
// them: `run` asks first (the admin panel's dialog), `send` doesn't (the Launcher window asks in
// the product's card).

import type { CatalogueProduct, LauncherReport, ServerMachineAction, ServerMachineStatus, UpdateOutcome } from "$protocol";
import { ApiRequestError, type RestClient } from "../server/rest";
import { UpdatesClient } from "../server/updates";
import { updateFor } from "../pages/site/updates";
import { errorText } from "../state/errors";
import type { NoticeLevel } from "./host";
import { ServerMachineClient, actionProblem, installActions, productActions, type MachineAction } from "./serverMachine";

/** What a machine's Launcher is asked to do: the admin panel's actions, and the Launcher
 *  window's own (Start, Stop, Go back to the version before). */
export type MachineAct = ServerMachineAction | { type: "start" | "stop" | "rollback"; product: string };

/** The machine as one read of its source: its Launcher's report, and the newer version of each
 *  product its updates come from (product → version). */
export interface MachineSnapshot extends ServerMachineStatus {
  updates: Record<string, string>;
}

/** Where a machine's Launcher is read and asked. */
export interface MachineSource {
  /** The window runs on the machine itself (the server machine's own browser, the Launcher's
   *  window): uninstalling the Vesper server is offered. */
  local(): boolean;
  /** This window may act on the machine (a site admin; always on the machine itself). */
  admin(): boolean;
  snapshot(): Promise<MachineSnapshot>;
  /** What can be added to the machine (`machineId`: its Launcher's). */
  catalogue(machineId: string): Promise<CatalogueProduct[]>;
  /** Asks the machine's Launcher; an update or a rollback answers how it went. */
  act(a: MachineAct): Promise<UpdateOutcome | null>;
}

/** What the state needs of the window it runs in. */
export interface MachineHost {
  confirm(title: string, message: string, confirm?: string, danger?: boolean): Promise<boolean>;
  notice(level: NoticeLevel, text: string, key?: string): void;
  /** Runs an admin action (the admin panel: asks to unlock admin or sign in on a 403); null
   *  when it didn't happen. Without it, `fn` runs as it is. */
  guard?<T>(title: string, fn: () => Promise<T>): Promise<T | null>;
}

export class MachineState {
  /** The machine's Launcher, as it answered last (null: not read yet). */
  status = $state.raw<ServerMachineStatus | null>(null);
  /** The newer version of each product (product → version). */
  updates = $state.raw<Record<string, string>>({});
  catalogue = $state.raw<CatalogueProduct[]>([]);
  problem = $state<string | null>(null);
  /** The action being sent (`type:product`), if any. */
  busy = $state<string | null>(null);

  constructor(
    readonly source: MachineSource,
    private readonly host: MachineHost,
  ) {}

  get admin(): boolean {
    return this.source.admin();
  }

  /** The machine's Launcher's report, when it answered. */
  get launcher(): LauncherReport | null {
    return this.status?.launcher ?? null;
  }

  /** Reads the machine again (`catalogue`: and what can be added). */
  async load(catalogue = true): Promise<void> {
    const src = this.source;
    try {
      const s = await src.snapshot();
      if (this.source !== src) return;
      this.status = { reachable: s.reachable, ...(s.problem ? { problem: s.problem } : {}), ...(s.launcher ? { launcher: s.launcher } : {}) };
      this.updates = s.updates;
      this.problem = null;
      const id = s.launcher?.machineId;
      if (catalogue && id) this.catalogue = await src.catalogue(id).catch(() => this.catalogue);
    } catch (e) {
      this.problem = errorText(e);
    }
  }

  /** What may be asked of each product, and what can be installed. */
  actions(): { products: { product: string; actions: MachineAction[] }[]; installs: MachineAction[] } {
    const l = this.launcher;
    if (!l) return { products: [], installs: [] };
    const who = { admin: this.admin, local: this.source.local() };
    return {
      products: l.products.map((p) => ({ product: p.product, actions: productActions(p, who, this.updates[p.product] ?? null, l.machineName) })),
      installs: installActions(this.catalogue, l.products, who, l.machineName),
    };
  }

  /** Confirms and sends `a`. True when the machine's Launcher took it. */
  async run(a: MachineAction): Promise<boolean> {
    if (a.disabled) return false;
    if (!(await this.host.confirm(a.confirm.title, a.confirm.text, a.confirm.ok, a.danger))) return false;
    const title = a.confirm.title.replace(/\?$/, "");
    const go = () => this.send(a.action).then(() => true);
    try {
      const done = this.host.guard ? await this.host.guard(title, go) : await go();
      if (done) this.host.notice("info", `${a.confirm.ok}: asked. The list shows how it goes.`, `machine:${a.action.product}`);
      return !!done;
    } catch (e) {
      this.host.notice("error", `${title}: ${errorText(e)}`, `machine:${a.action.product}`);
      return false;
    }
  }

  /** Sends `a` as it is (asked already); reads the machine again after. Throws when refused. */
  async send(a: MachineAct): Promise<UpdateOutcome | null> {
    this.busy = `${a.type}:${a.product}`;
    try {
      return await this.source.act(a);
    } finally {
      this.busy = null;
      void this.load(false);
    }
  }
}

/** What the server pass-through needs of the admin panel. */
export interface ServerMachineHost {
  rest(): RestClient | null;
  has(cap: string): boolean;
  local(): boolean;
  admin(): boolean;
}

/** The server machine's Launcher through the site's server (the web admin panel). */
export function serverMachineSource(h: ServerMachineHost): MachineSource {
  const rest = () => {
    const r = h.rest();
    if (!r) throw new Error("Not connected to the server.");
    return r;
  };
  return {
    local: () => h.local(),
    admin: () => h.admin() || h.local(),
    async snapshot() {
      const r = rest();
      let st: ServerMachineStatus;
      try {
        st = await new ServerMachineClient(r).status();
      } catch (e) {
        if (e instanceof ApiRequestError && e.status === 403) throw new Error("Only a site admin sees the server machine. Unlock admin or sign in as an admin in Security.");
        throw e;
      }
      const updates: Record<string, string> = {};
      const id = st.launcher?.machineId;
      if (id && h.has("updates")) {
        const entry = (await new UpdatesClient(r).launchers().catch(() => [])).find((e) => e.report.machineId === id);
        for (const p of st.launcher?.products ?? []) {
          const v = entry ? updateFor(entry, p.product) : null;
          if (v) updates[p.product] = v;
        }
      }
      return { ...st, updates };
    },
    async catalogue(machineId) {
      if (!h.has("updates")) return [];
      return (await new UpdatesClient(rest()).catalogue(machineId))?.products ?? [];
    },
    async act(a) {
      if (a.type === "start" || a.type === "stop" || a.type === "rollback") throw new Error(`The server machine's page has no ${a.type}.`);
      try {
        await new ServerMachineClient(rest()).act(a as ServerMachineAction);
      } catch (e) {
        // (A 403 for a role is the guard's to ask about; one for the server's uninstall says why.)
        if (e instanceof ApiRequestError && e.status !== 403) throw new Error(actionProblem(e.status, e.message));
        throw e;
      }
      return null;
    },
  };
}
