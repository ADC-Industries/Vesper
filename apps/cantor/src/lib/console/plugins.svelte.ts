// The CLAP/VST3 plugins on the server (`GET /api/v1/cantor/plugins`), read once while the
// effects are open and again on a rescan (admins); a plugin's parameters on request.

import { session } from "../session.svelte";
import { readPluginList, readPluginParams } from "../cantorApi";
import { type PluginInfo, type PluginParam, type PluginStrip, paramsQuery, readParams, readPlugins } from "./fx";

class Plugins {
  list = $state<PluginInfo[]>([]);
  /** Read at least once (an empty list then means none on the server). */
  loaded = $state(false);
  busy = $state(false);
  error = $state("");
  private reading: Promise<void> | null = null;

  /** Reads the list unless it was read already (`rescan`: looked for again, admins). */
  load(rescan = false): Promise<void> {
    if (this.reading) return this.reading;
    if (this.loaded && !rescan) return Promise.resolve();
    const conn = session.conn;
    if (!conn) return Promise.resolve();
    this.busy = true;
    this.reading = readPluginList(conn, rescan)
      .then((v) => {
        this.list = readPlugins(v);
        this.loaded = true;
        this.error = "";
      })
      .catch((e: unknown) => {
        this.error = e instanceof Error ? e.message : String(e);
      })
      .finally(() => {
        this.busy = false;
        this.reading = null;
      });
    return this.reading;
  }

  /** Plugin `index`'s parameters on `strip`. */
  async params(strip: PluginStrip, index: number): Promise<PluginParam[]> {
    const conn = session.conn;
    if (!conn) return [];
    return readParams(await readPluginParams(conn, paramsQuery(strip, index)));
  }
}

export const plugins = new Plugins();
