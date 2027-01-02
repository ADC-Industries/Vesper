// Config ▸ Cameras: the camera form's decisions, pure (unit tested): a camera as the form holds
// it, the defaults per model and VISCA transport, the checks the server makes (so most mistakes
// are shown before saving), the `PutTranseptCamera` body, the server's `error.field` mapped to the
// form's fields, and the words the list shows. Protocol README, "Transept" ▸ cameras.

import type { CameraControl, CameraModel, LiveSource, PutTranseptCamera, TranseptCameraEntry, ViscaTransport } from "$protocol";

/** How the form picks the control (the protocol's `CameraControl.kind`). */
export type ControlKind = CameraControl["kind"];

/** A camera as the form edits it (numbers as typed). */
export interface CameraForm {
  name: string;
  model: CameraModel;
  /** The picture: a network source's name (`HOST (name)`) or `host:port`; "" none. */
  source: string;
  /** Received all the time, not only while a scene uses it. */
  keepConnected: boolean;
  control: ControlKind;
  transport: ViscaTransport;
  address: string;
  /** "" the transport's default. */
  port: string;
  /** "" the server's default (1000 ms). */
  replyTimeoutMs: string;
}

/** The form's fields that can carry an error. */
export type FormField = "name" | "source" | "control" | "transport" | "address" | "port" | "replyTimeoutMs";
export type FormErrors = Partial<Record<FormField, string>>;

export const NAME_MAX = 64;
export const SOURCE_MAX = 256;
export const REPLY_TIMEOUT_MIN_MS = 50;
export const REPLY_TIMEOUT_MAX_MS = 60000;
export const REPLY_TIMEOUT_DEFAULT_MS = 1000;
export const MAX_CAMERAS = 32;

/** Each VISCA transport's default port: Sony's VISCA over IP 52381, plain VISCA over TCP 5678 (PTZOptics) and over UDP 1259. */
export const DEFAULT_PORT: Record<ViscaTransport, number> = { ip: 52381, tcp: 5678, udp: 1259 };

export const MODELS: { value: CameraModel; label: string }[] = [
  { value: "generic", label: "Generic" },
  { value: "ptzOptics", label: "PTZOptics" },
];

export const CONTROLS: { value: ControlKind; label: string; title: string }[] = [
  { value: "none", label: "None", title: "Not moved from Transept (a fixed camera)" },
  { value: "network", label: "Network", title: "Over its own network video connection (an IDN or NDI®-compatible PTZ camera)" },
  { value: "visca", label: "VISCA", title: "VISCA commands over the network" },
];

const TRANSPORT_LABEL: Record<ViscaTransport, string> = { ip: "VISCA over IP (Sony)", tcp: "VISCA over TCP", udp: "VISCA over UDP" };

/** The transports a model takes: PTZOptics cameras take plain VISCA only (no Sony header). */
export function transportsFor(model: CameraModel): { value: ViscaTransport; label: string }[] {
  const all: ViscaTransport[] = model === "ptzOptics" ? ["tcp", "udp"] : ["ip", "tcp", "udp"];
  return all.map((t) => ({ value: t, label: `${TRANSPORT_LABEL[t]}, port ${DEFAULT_PORT[t]}` }));
}

/** A name not taken yet: "Camera N". */
export function nextName(taken: readonly string[]): string {
  const low = new Set(taken.map((n) => n.trim().toLowerCase()));
  for (let i = 1; ; i++) if (!low.has(`camera ${i}`)) return `Camera ${i}`;
}

/** A new camera's form. */
export function newForm(taken: readonly string[] = []): CameraForm {
  return {
    name: nextName(taken),
    model: "generic",
    source: "",
    keepConnected: false,
    control: "none",
    transport: "tcp",
    address: "",
    port: String(DEFAULT_PORT.tcp),
    replyTimeoutMs: String(REPLY_TIMEOUT_DEFAULT_MS),
  };
}

/** A kept camera's form. */
export function formFrom(c: Pick<TranseptCameraEntry, "name" | "model" | "source" | "keepConnected" | "control">): CameraForm {
  const f: CameraForm = { ...newForm(), name: c.name, model: c.model, source: c.source ?? "", keepConnected: c.keepConnected, control: c.control.kind };
  if (c.control.kind === "visca") {
    f.transport = c.control.transport;
    f.address = c.control.address;
    f.port = c.control.port !== undefined ? String(c.control.port) : String(DEFAULT_PORT[c.control.transport]);
    f.replyTimeoutMs = String(c.control.replyTimeoutMs ?? REPLY_TIMEOUT_DEFAULT_MS);
  }
  return f;
}

/** The port as the transport changes: a port left empty or at the old default follows the new default; one typed in stays. */
function portFor(f: CameraForm, transport: ViscaTransport): string {
  const p = f.port.trim();
  return p === "" || p === String(DEFAULT_PORT[f.transport]) ? String(DEFAULT_PORT[transport]) : f.port;
}

/** Another transport (the port follows its default unless one was typed). */
export function withTransport(f: CameraForm, transport: ViscaTransport): CameraForm {
  return { ...f, transport, port: portFor(f, transport) };
}

/** Another model: a PTZOptics camera can't take VISCA over IP, so it moves to TCP. */
export function withModel(f: CameraForm, model: CameraModel): CameraForm {
  const g = { ...f, model };
  return transportsFor(model).some((t) => t.value === f.transport) ? g : withTransport(g, "tcp");
}

/** Another control; choosing VISCA for a PTZOptics camera keeps a transport it takes. */
export function withControl(f: CameraForm, control: ControlKind): CameraForm {
  return { ...f, control };
}

const INT = /^\d+$/;

/** An IP address or host name without a port (an IPv6 address has more than one colon). */
function addressError(a: string): string | undefined {
  if (!a) return "Type the camera's IP address or host name";
  if (/\s/.test(a)) return "An address has no spaces";
  if ((a.match(/:/g) ?? []).length === 1) return "Without the port: the port goes in Port";
  if (a.length > 253) return "That address is too long";
  return undefined;
}

/** The checks the server makes, on the form (empty: none failed). */
export function validate(f: CameraForm, otherNames: readonly string[] = []): FormErrors {
  const e: FormErrors = {};
  const name = f.name.trim();
  if (!name) e.name = "Give the camera a name";
  else if ([...name].length > NAME_MAX) e.name = `A name is at most ${NAME_MAX} characters`;
  else if (otherNames.some((n) => n.trim().toLowerCase() === name.toLowerCase())) e.name = `There is a camera named ${name} already`;
  const source = f.source.trim();
  if ([...source].length > SOURCE_MAX) e.source = `A source name is at most ${SOURCE_MAX} characters`;
  // (control characters can't be typed into a text field)
  if (f.control === "network" && !source) e.control = "Network control moves the camera over its picture's connection: choose its picture first";
  if (f.control === "visca") {
    if (!transportsFor(f.model).some((t) => t.value === f.transport)) e.transport = "PTZOptics cameras take VISCA over TCP or UDP, not Sony's VISCA over IP";
    const a = addressError(f.address.trim());
    if (a) e.address = a;
    const p = f.port.trim();
    if (p && (!INT.test(p) || Number(p) < 1 || Number(p) > 65535)) e.port = "A port is 1–65535";
    const t = f.replyTimeoutMs.trim();
    if (t && (!INT.test(t) || Number(t) < REPLY_TIMEOUT_MIN_MS || Number(t) > REPLY_TIMEOUT_MAX_MS))
      e.replyTimeoutMs = `${REPLY_TIMEOUT_MIN_MS}–${REPLY_TIMEOUT_MAX_MS} ms`;
  }
  return e;
}

/** The request body (`POST` / `PUT /api/v1/transept/cameras`) for a form that passed `validate`; presets are left out (kept). */
export function toPayload(f: CameraForm): PutTranseptCamera {
  const source = f.source.trim();
  let control: CameraControl;
  if (f.control === "visca") {
    const port = f.port.trim();
    const timeout = f.replyTimeoutMs.trim();
    control = {
      kind: "visca",
      transport: f.transport,
      address: f.address.trim(),
      ...(port ? { port: Number(port) } : {}),
      ...(timeout ? { replyTimeoutMs: Number(timeout) } : {}),
    };
  } else control = { kind: f.control };
  // (Without a picture there is nothing to keep.)
  return { name: f.name.trim(), model: f.model, ...(source ? { source } : {}), keepConnected: !!source && f.keepConnected, control };
}

/** The server's `error.field` as the form's field (null: no field of the form; shown above the buttons). */
export function formField(field: string | null | undefined): FormField | null {
  switch (field) {
    case "name":
    case "source":
    case "control":
      return field;
    case "model":
    case "control.transport":
      return "transport";
    case "control.address":
      return "address";
    case "control.port":
      return "port";
    case "control.replyTimeoutMs":
      return "replyTimeoutMs";
    default:
      return null;
  }
}

/** The list's words for a model. */
export function modelText(m: CameraModel): string {
  return MODELS.find((x) => x.value === m)?.label ?? m;
}

/** The list's words for a control: `VISCA over TCP · 192.0.2.12:5678`. */
export function controlText(c: CameraControl): string {
  switch (c.kind) {
    case "none":
      return "Not moved from here";
    case "network":
      return "Over its network source";
    case "visca": {
      const port = c.port ?? DEFAULT_PORT[c.transport];
      const host = c.address.includes(":") ? `[${c.address}]` : c.address;
      return `${TRANSPORT_LABEL[c.transport]} · ${host}:${port}`;
    }
  }
}

/** A discovered source the form offers. */
export interface SourceChoice {
  name: string;
  detail: string;
}

/**
 * The network sources a camera's picture can come from: IDN and NDI®-compatible sources (OMT
 * isn't a camera input of the switcher), those on the network now first, then by name; those
 * matching what is typed (any part of the name or address, ignoring case).
 */
export function sourceChoices(sources: readonly LiveSource[], typed = ""): SourceChoice[] {
  const q = typed.trim().toLowerCase();
  return sources
    .filter((s) => !s.omt && !s.name.startsWith("omt:"))
    .filter((s) => !q || s.name.toLowerCase().includes(q) || (s.address ?? "").toLowerCase().includes(q))
    .sort((a, b) => Number(b.listed) - Number(a.listed) || a.name.localeCompare(b.name))
    .map((s) => ({
      name: s.name,
      detail: [s.address, s.width && s.height ? `${s.width}×${s.height}` : null, s.listed ? null : "not on the network now", s.outside ? "not in the site, not encrypted" : null].filter(Boolean).join(" · "),
    }));
}
