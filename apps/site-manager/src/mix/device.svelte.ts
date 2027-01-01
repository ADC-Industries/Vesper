// The mix page's device: its pairing (a code, then a credential kept in this browser), its
// connection (`Line`) and the open pack (`Mixer`), as the page shows them. What this browser
// remembers: the credential, which channel is the musician's own, the pack it had open.

import type { PackAsk, PackMeters, PackMix, PackState, PhoneEnrol, PhoneEnrolled } from "$protocol";
import { defaultComputerName } from "@vesper/client";
import type { Me } from "./levels";
import { Line, type LineState, type Socket } from "./line";
import { type Change, Mixer } from "./mixer";

const API = "/api/v1";
const DEVICE = "vesper.mix.device";
const ME = "vesper.mix.me";
const PACK = "vesper.mix.pack";
/** Changes go out together, this far apart. */
const SEND_MS = 50;
/** How long a refusal stays on the page. */
const SAID_MS = 5000;

// (A browser that keeps nothing still works until the page is closed.)
function kept<T>(key: string): T | null {
  try {
    return JSON.parse(localStorage.getItem(key) ?? "null") as T | null;
  } catch {
    return null;
  }
}
function keep(key: string, value: unknown): void {
  try {
    if (value === null) localStorage.removeItem(key);
    else localStorage.setItem(key, JSON.stringify(value));
  } catch {
    // (Private browsing.)
  }
}

/** Why a code didn't work, in words. */
function codeProblem(status: number): string {
  if (status === 403) return "That code doesn't work. Check it, or ask for a new one.";
  if (status === 429) return "Too many tries. Wait a minute, then try again.";
  if (status === 0) return "No connection to the server. Is this device on the church's network?";
  return "The server can't take the code right now. Try again in a moment.";
}

export class Device {
  /** Paired: it has a credential. */
  paired = $state(false);
  line = $state<LineState>("connecting");
  state = $state.raw<PackState | null>(null);
  mix = $state.raw<PackMix | null>(null);
  meters = $state.raw<PackMeters | null>(null);
  /** The musician's own channel; "none": they said none of them is; null: not asked yet. */
  me = $state.raw<Me | "none" | null>(kept<Me | "none">(ME));
  /** What the page says for a moment: a change that wasn't done. */
  said = $state<string | null>(null);
  joining = $state(false);
  codeError = $state<string | null>(null);

  private credential: string | null = null;
  private readonly mixer = new Mixer();
  private connection: Line | null = null;
  private pack = kept<number>(PACK);
  /** The first state of a connection: the pack open before is opened again. */
  private fresh = false;
  private sending: ReturnType<typeof setTimeout> | undefined;
  private saying: ReturnType<typeof setTimeout> | undefined;

  async start(): Promise<void> {
    this.credential = kept<string>(DEVICE);
    // The QR code's address ends in the code: used once, then gone from the address.
    const code = location.hash.slice(1);
    if (code) {
      history.replaceState(null, "", location.pathname + location.search);
      if (await this.join(code)) return;
      // (One scanned again on a device that is already in.)
      if (this.credential) this.codeError = null;
    }
    if (this.credential) this.dial();
  }

  stop(): void {
    this.connection?.stop();
    clearTimeout(this.sending);
    clearTimeout(this.saying);
  }

  async join(code: string): Promise<boolean> {
    this.joining = true;
    this.codeError = null;
    const body: PhoneEnrol = { code, model: defaultComputerName(navigator.userAgent, false) };
    const headers = { "Content-Type": "application/json" };
    const r = await fetch(`${API}/phones/enrol`, { method: "POST", headers, body: JSON.stringify(body) }).catch(() => null);
    const got = r?.ok ? ((await r.json().catch(() => null)) as PhoneEnrolled | null) : null;
    this.joining = false;
    if (!got) {
      this.codeError = codeProblem(r?.ok ? 500 : (r?.status ?? 0));
      return false;
    }
    this.credential = got.credential;
    keep(DEVICE, got.credential);
    this.dial();
    return true;
  }

  /** Back to typing a code; the credential it had is forgotten. */
  forget(): void {
    this.connection?.stop();
    this.connection = null;
    this.credential = null;
    this.paired = false;
    this.state = this.mix = this.meters = null;
    this.mixer.state = null;
    keep(DEVICE, null);
  }

  private dial(): void {
    this.connection?.stop();
    this.paired = true;
    const url = new URL(`${API}/phones/packs`, location.href);
    url.protocol = url.protocol === "https:" ? "wss:" : "ws:";
    url.searchParams.set("token", this.credential ?? "");
    this.connection = new Line(() => new WebSocket(url) as unknown as Socket, {
      state: (s) => {
        this.line = s;
        // (Meters that stand still would look like sound.)
        if (s !== "on") this.meters = null;
      },
      connected: () => {
        this.fresh = true;
        this.mixer.connected();
      },
      says: (m) => {
        if (m.type === "refused") this.say(m.message);
        else if (m.type === "meters") this.meters = m;
        else this.heard(m);
      },
    });
    this.connection.start();
  }

  /** The page is looked at again, or the device has a network again. */
  wake(): void {
    this.connection?.now();
  }

  private heard(s: PackState): void {
    this.mixer.heard(s);
    this.show();
    if (this.fresh && s.mix) {
      this.fresh = false;
      if (this.pack !== null && this.pack !== s.mix.bus && s.packs.some((p) => p.bus === this.pack)) this.send(this.mixer.open(this.pack));
    }
  }

  private show(): void {
    this.state = this.mixer.state;
    this.mix = this.mixer.view();
    if (this.meters?.bus !== this.mix?.bus) this.meters = null;
  }

  private say(text: string): void {
    this.said = text.charAt(0).toUpperCase() + text.slice(1);
    clearTimeout(this.saying);
    this.saying = setTimeout(() => (this.said = null), SAID_MS);
  }

  private send(ask: PackAsk): void {
    this.connection?.send(ask);
  }

  private flush(): void {
    const ask = this.mixer.take();
    if (ask) this.send(ask);
  }

  // ---- what the musician does ----

  open(bus: number): void {
    this.pack = bus;
    keep(PACK, bus);
    this.flush();
    this.send(this.mixer.open(bus));
  }

  change(c: Change): void {
    if (this.line !== "on") return;
    this.mixer.change(c);
    this.show();
    // (The first at once, the next ones together.)
    if (this.sending) return;
    this.flush();
    const again = () => {
      this.sending = undefined;
      const ask = this.mixer.take();
      if (!ask) return;
      this.send(ask);
      this.sending = setTimeout(again, SEND_MS);
    };
    this.sending = setTimeout(again, SEND_MS);
  }

  hold(control: string): void {
    this.mixer.hold(control);
  }

  letGo(control: string): void {
    this.mixer.letGo(control);
    this.show();
  }

  setMe(me: Me | "none"): void {
    this.me = me;
    keep(ME, me);
  }
}
