// Typed REST client for Vesper Mosaic on the site's server (crates/protocol/README.md "Mosaic"):
// the site's display boxes, their screens' feeds and settings, identify and test pattern, and
// the site-wide channels, and the video walls.

import type {
  DiagReport,
  DisplayMode,
  MosaicChannel,
  MosaicFeed,
  MosaicSoundDevices,
  MosaicIdentify,
  MosaicScreenSettings,
  MosaicState,
  MosaicTestPattern,
  MosaicWall,
  PostMosaicTv,
  PutMosaicBox,
  PutMosaicChannel,
  PutMosaicPower,
  PutMosaicPowerSchedule,
  PutMosaicWall,
} from "$protocol";
import type { RestClient } from "@vesper/client";
import { raw, type RawAuth } from "./codexBackups";

const enc = encodeURIComponent;

export class MosaicClient {
  constructor(readonly rest: RestClient) {}

  private screen(machine: string, n: number, what: string): string {
    return `/mosaic/boxes/${enc(machine)}/screens/${n}/${what}`;
  }

  state = () => this.rest.get<MosaicState>("/mosaic");
  putBox = (machine: string, body: PutMosaicBox) => this.rest.request<MosaicState>("PUT", `/mosaic/boxes/${enc(machine)}`, body);
  forgetBox = (machine: string) => this.rest.request<void>("DELETE", `/mosaic/boxes/${enc(machine)}`);
  setFeed = (machine: string, n: number, feed: MosaicFeed) => this.rest.request<MosaicState>("PUT", this.screen(machine, n, "feed"), feed);
  setSettings = (machine: string, n: number, s: MosaicScreenSettings) => this.rest.request<MosaicState>("PUT", this.screen(machine, n, "settings"), s);
  /** A Vesper Mosaic Display screen's display mode (`null`: the display's preferred one). */
  setMode = (machine: string, n: number, mode: DisplayMode | null) => this.rest.request<MosaicState>("PUT", this.screen(machine, n, "mode"), { mode });
  /** A Vesper Mosaic Display screen's fallback slideshow on or off, and the "offline" mark over
   * its stills (`mark` absent: as it was; admins). */
  setSlideshow = (machine: string, n: number, on: boolean, mark?: boolean) =>
    this.rest.request<MosaicState>("PUT", this.screen(machine, n, "slideshow"), mark === undefined ? { on } : { on, mark });
  identify = (machine: string, n: number, body: MosaicIdentify = {}) => this.rest.request<void>("POST", this.screen(machine, n, "identify"), body);
  testPattern = (machine: string, n: number, body: MosaicTestPattern) => this.rest.request<void>("POST", this.screen(machine, n, "test-pattern"), body);
  /** Every screen of one box. */
  identifyBox = (machine: string, body: MosaicIdentify = {}) => this.rest.request<void>("POST", `/mosaic/boxes/${enc(machine)}/identify`, body);
  /** Every screen of one box. */
  testPatternBox = (machine: string, body: MosaicTestPattern) => this.rest.request<void>("POST", `/mosaic/boxes/${enc(machine)}/test-pattern`, body);
  identifyAll = (body: MosaicIdentify = {}) => this.rest.request<void>("POST", "/mosaic/identify", body);
  testPatternAll = (body: MosaicTestPattern) => this.rest.request<void>("POST", "/mosaic/test-pattern", body);
  createChannel = (body: PutMosaicChannel) => this.rest.request<MosaicChannel>("POST", "/mosaic/channels", body);
  putChannel = (id: string, body: PutMosaicChannel) => this.rest.request<MosaicState>("PUT", `/mosaic/channels/${enc(id)}`, body);
  deleteChannel = (id: string) => this.rest.request<void>("DELETE", `/mosaic/channels/${enc(id)}`);
  createWall = (body: PutMosaicWall) => this.rest.request<MosaicWall>("POST", "/mosaic/walls", body);
  putWall = (id: string, body: PutMosaicWall) => this.rest.request<MosaicState>("PUT", `/mosaic/walls/${enc(id)}`, body);
  setWallFeed = (id: string, feed: MosaicFeed) => this.rest.request<MosaicState>("PUT", `/mosaic/walls/${enc(id)}/feed`, feed);
  identifyWall = (id: string, body: MosaicIdentify = {}) => this.rest.request<void>("POST", `/mosaic/walls/${enc(id)}/identify`, body);
  deleteWall = (id: string) => this.rest.request<void>("DELETE", `/mosaic/walls/${enc(id)}`);
  /** Display power: the box's or a screen's displays on or off (operators), a screen's
   * HDMI-CEC (admins), one weekly schedule for a group of boxes (admins). */
  setBoxPower = (machine: string, body: PutMosaicPower) => this.rest.request<MosaicState>("POST", `/mosaic/boxes/${enc(machine)}/power`, body);
  setScreenPower = (machine: string, n: number, body: PutMosaicPower) => this.rest.request<MosaicState>("POST", this.screen(machine, n, "power"), body);
  /** Asks a screen's TV over HDMI-CEC (operators): on, standby, or on and to this input. */
  askTv = (machine: string, n: number, body: PostMosaicTv) => this.rest.request<MosaicState>("POST", this.screen(machine, n, "tv"), body);
  setPowerSchedule = (body: PutMosaicPowerSchedule) => this.rest.request<MosaicState>("PUT", "/mosaic/power-schedule", body);
  deleteLogo = () => this.rest.request<void>("DELETE", "/mosaic/logo");
  /** A Vesper Mosaic Display box's diagnostics, fetched from the box now (operators):
   * its "Display box" section and IDN's network checks on it (`idnPending`: ask again soon). */
  boxDiagnostics = (machine: string) =>
    this.rest.request<DiagReport>("GET", `/mosaic/boxes/${enc(machine)}/diagnostics`, undefined, undefined, { timeoutMs: 20_000 });
  /** A Vesper Mosaic Display box's sound cards, fetched from the box now (operators; `409`:
   * the box can't play sound), for a screen's sound. */
  soundDevices = (machine: string) => this.rest.request<MosaicSoundDevices>("GET", `/mosaic/boxes/${enc(machine)}/sound/devices`);

  /** The site's logo for the boxes' fallback (a PNG or JPEG; admins). */
  async putLogo(file: Blob, auth: RawAuth): Promise<MosaicState> {
    const res = await raw(this.rest, auth, "PUT", "/mosaic/logo", file, file.type || "application/octet-stream");
    return (await res.json()) as MosaicState;
  }

  /** The kept logo (`hash` changes with it). */
  logoUrl(hash: string): string {
    return this.rest.url("/mosaic/logo", { v: hash }, true);
  }

  /** The thumbnail of what a screen shows (`v` changes it so the browser fetches it again). */
  thumbnailUrl(machine: string, n: number, w: number, v: number): string {
    return this.rest.url(this.screen(machine, n, "thumbnail"), { w, v }, true);
  }
}
