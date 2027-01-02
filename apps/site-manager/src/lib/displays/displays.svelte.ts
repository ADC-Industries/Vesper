// The site's display machines (Vesper Mosaic) as Devices looks after them: read with the
// devices, their address set by an admin (a 403 asks to unlock admin or sign in).

import type { DiagReport, MosaicBox, MosaicState } from "$protocol";
import { errorText } from "@vesper/client";
import type { SiteAdmin, SiteHost } from "@vesper/client/site";
import { displaysApi } from "./displays";

export class DisplaysState {
  state = $state.raw<MosaicState | null>(null);
  problem = $state<string | null>(null);

  constructor(
    private readonly host: SiteHost,
    private readonly site: SiteAdmin,
  ) {}

  reset() {
    this.state = null;
    this.problem = null;
  }

  /** The display machine that is the device `fingerprint`, or null. */
  of(fingerprint: string): MosaicBox | null {
    return this.state?.boxes.find((b) => b.machine === fingerprint) ?? null;
  }

  /** Reads the display machines (a server without them: none). */
  async load() {
    const rest = this.host.rest();
    if (!rest || !this.host.has("mosaic")) return;
    try {
      const s = await displaysApi.state(rest);
      if (this.host.rest() !== rest) return;
      this.state = s;
      this.problem = null;
    } catch (e) {
      if (this.host.rest() === rest && !this.site.quiet) this.problem = errorText(e);
    }
  }

  /** Sets a machine's address (`""`: the site's own again). True when it was set. */
  async setAddress(machine: string, address: string): Promise<boolean> {
    const rest = this.host.rest();
    if (!rest) return false;
    const s = await this.site.admin("Setting the machine's address", () => displaysApi.putBox(rest, machine, { address: address.trim() }));
    if (s) this.state = s;
    return !!s;
  }

  /** A display driven through the site shows its name: IDN's own "identify" isn't for it. */
  identify(machine: string, name: string, seconds = 10): Promise<boolean> {
    const rest = this.host.rest();
    if (!rest) return Promise.resolve(false);
    return this.site.act(`Identifying ${name}`, () => displaysApi.identify(rest, machine, seconds));
  }

  diagnostics(machine: string): Promise<DiagReport> {
    const rest = this.host.rest();
    if (!rest) return Promise.reject(new Error("Not connected to a server."));
    return displaysApi.diagnostics(rest, machine);
  }
}
