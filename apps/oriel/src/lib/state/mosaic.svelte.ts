// Screens ▸ Displays and Channels (Vesper Mosaic, docs/MOSAIC-PLAN.md): the site's display boxes,
// their screens and the channels (`GET /mosaic`, on a server with `mosaic`), read while a tab is
// shown: again on `siteChanged` (`mosaic`) and every few seconds for the thumbnails. Also this
// server's own displays, outputs and screens (again when one changes), and the network's sources
// for the feed picker. Changes go through `sitePage.admin`, so a 403 asks to unlock admin or a
// sign-in.

import type { DisplayInfo, DisplayMode, MosaicFeed, MosaicPowerEvent, MosaicScreenSettings, MosaicState, OutputEntry, PostMosaicTv, PutMosaicPower, PutMosaicWall, ScreenEntry } from "$protocol";
import { changes } from "./events";
import { session } from "./session.svelte";
import { sitePage, siteState } from "./site.svelte";
import { errorText } from "@vesper/client";
import { MosaicClient } from "../server/mosaic";
import { SignageClient } from "../server/signage";
import { setSignageSources, signageSourceNames } from "../pages/signage/signage";
import { pressMerger, tvAskWords, tvVolumeAsk } from "../pages/screens/power";

export const MOSAIC_POLL_MS = 5000;

class MosaicPageState {
  state = $state.raw<MosaicState | null>(null);
  sources = $state.raw<string[]>([]);
  /** This server's own displays and what drives them (`GET /displays`). */
  displays = $state.raw<DisplayInfo[]>([]);
  outputs = $state.raw<OutputEntry[]>([]);
  screens = $state.raw<ScreenEntry[]>([]);
  problem = $state<string | null>(null);
  loaded = $state(false);
  /** Bumped on every read: the thumbnails are fetched again. */
  tick = $state(0);
  /** Screens ("machine/n") whose TV has a Vol − / Vol + ask on its way (the buttons show busy). */
  tvVolumeBusy = $state<Record<string, boolean>>({});
  private tvVolumePresses = new Map<string, (step: 1 | -1) => Promise<void>>();
  private timer: ReturnType<typeof setInterval> | null = null;
  /** This server's own displays were read (or can't be). */
  ownLoaded = $state(false);
  private off: (() => void)[] = [];
  /** The connection the lists were read over. */
  private readFrom: typeof session.conn = null;

  client(): MosaicClient | null {
    return session.conn ? new MosaicClient(session.conn.rest) : null;
  }

  /** The tab opened: load now, on changes and every few seconds. */
  open() {
    this.close();
    if (this.readFrom !== session.conn) this.forget();
    void this.loadOwn();
    this.off.push(changes.on("documentChanged", (e) => {
      if (e.kind === "screen" || e.kind === "outputBinding") void this.loadOwn();
    }));
    if (!siteState.has("mosaic")) return;
    void this.load();
    this.timer = setInterval(() => void this.load(), MOSAIC_POLL_MS);
    this.off.push(changes.on("siteChanged", (e) => {
      if (e.parts.includes("mosaic")) void this.load();
    }));
  }

  /** Another server: nothing of the last one stays on screen. */
  private forget() {
    this.readFrom = session.conn;
    this.state = null;
    this.sources = [];
    this.displays = [];
    this.outputs = [];
    this.screens = [];
    this.problem = null;
    this.loaded = false;
    this.ownLoaded = false;
  }

  close() {
    if (this.timer) clearInterval(this.timer);
    this.timer = null;
    for (const f of this.off) f();
    this.off = [];
  }

  async load() {
    const c = this.client();
    if (!c) return;
    const conn = session.conn;
    try {
      const signage = session.server?.capabilities.includes("signage") ? new SignageClient(conn!.rest).state().catch(() => null) : null;
      const [s, src, sg] = await Promise.all([c.state(), conn!.rest.liveSources().catch(() => null), signage]);
      if (session.conn !== conn) return;
      if (sg) setSignageSources(sg.channels);
      this.state = s;
      // Signage channels' sources are listed even before the network lists them (the Signage page).
      if (src) this.sources = [...new Set([...src.sources.map((x) => x.name), ...signageSourceNames()])];
      this.problem = null;
      this.tick++;
    } catch (e) {
      if (session.conn === conn) this.problem = errorText(e);
    } finally {
      this.loaded = true;
    }
  }

  /** This server's own displays, outputs and screens (set up on the Screens tab). */
  async loadOwn() {
    const conn = session.conn;
    if (!conn) return;
    try {
      const [d, o, s] = await Promise.all([conn.rest.displays(), conn.rest.outputs(), conn.rest.screenEntries()]);
      if (session.conn !== conn) return;
      this.displays = d;
      this.outputs = o;
      this.screens = s;
    } catch {
      /* none are listed */
    } finally {
      if (session.conn === conn) this.ownLoaded = true;
    }
  }

  private async run<T>(what: string, fn: (c: MosaicClient) => Promise<T>): Promise<T | undefined> {
    const c = this.client();
    if (!c) return undefined;
    const r = await sitePage.admin(what, () => fn(c));
    void this.load();
    return r;
  }

  setFeed = (machine: string, n: number, feed: MosaicFeed) => this.run("Changing the display's feed", (c) => c.setFeed(machine, n, feed));
  setSettings = (machine: string, n: number, s: MosaicScreenSettings) => this.run("Changing the display's settings", (c) => c.setSettings(machine, n, s));
  setMode = (machine: string, n: number, mode: DisplayMode | null) => this.run("Changing the display's mode", (c) => c.setMode(machine, n, mode));
  setSlideshow = (machine: string, n: number, on: boolean) =>
    this.run(on ? "Switching the fallback slideshow on" : "Switching the fallback slideshow off", (c) => c.setSlideshow(machine, n, on));
  /** The "offline" mark the box draws over the slideshow's stills, on or off (O1). */
  setSlideshowMark = (machine: string, n: number, on: boolean, mark: boolean) =>
    this.run(mark ? "Switching the offline mark on" : "Switching the offline mark off", (c) => c.setSlideshow(machine, n, on, mark));
  identify = (machine: string, n: number) => this.run("Identifying the display", (c) => c.identify(machine, n));
  testPattern = (machine: string, n: number, on: boolean) => this.run("The test pattern", (c) => c.testPattern(machine, n, { on }));
  identifyBox = (machine: string) => this.run("Identifying the box's displays", (c) => c.identifyBox(machine));
  testPatternBox = (machine: string, on: boolean) => this.run("The test pattern on the box's displays", (c) => c.testPatternBox(machine, { on }));
  identifyAll = () => this.run("Identifying every display", (c) => c.identifyAll());
  testPatternAll = (on: boolean) => this.run("The test pattern on every display", (c) => c.testPatternAll({ on }));
  createChannel = (name: string, source: string) => this.run("Creating the channel", (c) => c.createChannel({ name, source }));
  renameChannel = (id: string, name: string) => this.run("Renaming the channel", (c) => c.putChannel(id, { name }));
  setChannelSource = (id: string, source: string) => this.run("Changing the channel's source", (c) => c.putChannel(id, { source }));
  deleteChannel = (id: string) => this.run("Deleting the channel", (c) => c.deleteChannel(id));
  createWall = (w: PutMosaicWall) => this.run("Creating the wall", (c) => c.createWall(w));
  putWall = (id: string, w: PutMosaicWall) => this.run("Changing the wall", (c) => c.putWall(id, w));
  setWallFeed = (id: string, feed: MosaicFeed) => this.run("Changing the wall's feed", (c) => c.setWallFeed(id, feed));
  identifyWall = (id: string) => this.run("Identifying the wall", (c) => c.identifyWall(id));
  deleteWall = (id: string) => this.run("Deleting the wall", (c) => c.deleteWall(id));
  /** Display power (D10): a box's or a screen's displays on or off until the next scheduled
   * change; a screen's HDMI-CEC; one weekly schedule for a group of boxes. */
  setBoxPower = (machine: string, on: boolean) => this.run(on ? "Switching the displays on" : "Switching the displays off", (c) => c.setBoxPower(machine, { on }));
  setScreenPower = (machine: string, n: number, body: PutMosaicPower) =>
    this.run(body.cec !== undefined ? "Changing the screen's HDMI-CEC" : body.on ? "Switching the display on" : "Switching the display off", (c) => c.setScreenPower(machine, n, body));
  askTv = (machine: string, n: number, body: PostMosaicTv) => this.run(tvAskWords(body), (c) => c.askTv(machine, n, body));
  /** Vol + (`1`) or Vol − (`-1`) on a screen's TV: one ask at a time; presses made while one is on
   * its way go in one next ask with `steps` (each ask takes the box a moment: it asks the TV after). */
  pressTvVolume = (machine: string, n: number, step: 1 | -1) => {
    const key = `${machine}/${n}`;
    let press = this.tvVolumePresses.get(key);
    if (!press) {
      press = pressMerger(
        async (net) => {
          const body = tvVolumeAsk(net);
          if (body) await this.askTv(machine, n, body);
        },
        (on) => (this.tvVolumeBusy = { ...this.tvVolumeBusy, [key]: on }),
      );
      this.tvVolumePresses.set(key, press);
    }
    return press(step);
  };
  setPowerSchedule = (machines: string[], events: MosaicPowerEvent[]) => this.run("Setting the power schedule", (c) => c.setPowerSchedule({ machines, events }));
  removeLogo = () => this.run("Removing the logo", (c) => c.deleteLogo());
  setLogo = (file: File) =>
    this.run("Setting the site's logo", (c) => c.putLogo(file, { token: () => session.siteKey(), clientId: session.editor?.clientId ?? null }));

  logoUrl(): string | null {
    const h = this.state?.logo?.hash;
    return h ? (this.client()?.logoUrl(h) ?? null) : null;
  }

  /** The newest picture of a source (the wall's preview, cut by its tiles). */
  sourceThumbnail(source: string): string | null {
    return source && session.conn ? session.conn.rest.sourceThumbnailUrl(source, 640, this.tick) : null;
  }

  thumbnail(machine: string, n: number): string | null {
    return this.client()?.thumbnailUrl(machine, n, 320, this.tick) ?? null;
  }
}

export const mosaicPage = new MosaicPageState();
