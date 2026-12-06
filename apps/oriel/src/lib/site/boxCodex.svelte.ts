// The per-box Codex picker's state (Site ▸ Devices): the site's Vesper boxes and the Codex
// each shows (`GET /codex/box-codex` on the site's server), set one by one by the site's admin
// to any Codex of the site (`GET /codex/site`).
// One per Site page state (the pickers of every row share it).

import type { BoxCodex, SiteCodex } from "$protocol";
import { CodexClient } from "../server/codex";
import type { SitePageState } from "./sitePage.svelte";

export class BoxCodexState {
  boxes = $state.raw<BoxCodex[]>([]);
  /** The site's Codexes (the choices). */
  codexes = $state.raw<SiteCodex[]>([]);
  /** The box being set. */
  busy = $state<string | null>(null);
  private loadedFor: unknown = null;

  constructor(private readonly page: SitePageState) {}

  /** Reads the list once per connection (`force`: again). Not the site's server (a show box
   *  answers `409`): no pickers. */
  async load(force = false) {
    const rest = this.page.host.rest();
    if (!rest || (!force && this.loadedFor === rest)) return;
    this.loadedFor = rest;
    const client = new CodexClient(rest);
    try {
      this.boxes = await client.boxCodexes();
    } catch {
      this.boxes = [];
      return;
    }
    try {
      this.codexes = (await client.siteCodexes()).codexes;
    } catch {
      this.codexes = [];
    }
  }

  of(fingerprint: string): BoxCodex | null {
    return this.boxes.find((b) => b.fingerprint === fingerprint) ?? null;
  }

  async set(b: BoxCodex, codex: string) {
    const rest = this.page.host.rest();
    if (!rest || this.busy) return;
    this.busy = b.fingerprint;
    try {
      const r = await this.page.admin(`Setting ${b.name}'s Codex`, () => new CodexClient(rest).setBoxCodex(b.fingerprint, codex));
      if (r) this.boxes = r;
    } finally {
      this.busy = null;
    }
  }
}

const states = new WeakMap<SitePageState, BoxCodexState>();

/** The picker state of a Site page state. */
export function boxCodexOf(page: SitePageState): BoxCodexState {
  let s = states.get(page);
  if (!s) {
    s = new BoxCodexState(page);
    states.set(page, s);
  }
  return s;
}
