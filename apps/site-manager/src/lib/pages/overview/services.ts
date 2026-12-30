// Overview's Services card (plain TypeScript, unit tested): what the server does, a line each
// with a light. Green: running; red: it stopped by itself (the server starts it again); amber:
// starting; grey: switched off. From the server's programs (`GET /server/programs`; empty when
// it runs as one process) and what Cantor and Transept say of themselves.

import type { CantorStatus, ProgramRole, ProgramStatus, TranseptStatus } from "$protocol";
import type { Status } from "@vesper/ui";
import { plural } from "../../format";

export interface ServiceFacts {
  programs: ProgramStatus[];
  /** Null: this server doesn't have it. */
  cantor: Pick<CantorStatus, "enabled" | "running" | "problem"> | null;
  transept: Pick<TranseptStatus, "enabled" | "running" | "problem"> | null;
  /** This server has a Codex. */
  codex: boolean;
}

export interface Service {
  name: string;
  status: Status;
  text: string;
  /** What more there is to say: why it stopped, how often. */
  note?: string;
}

/** One of the server's programs; one that isn't listed runs in the server itself. */
function program(name: string, role: ProgramRole, programs: ProgramStatus[]): Service {
  const p = programs.find((x) => x.role === role);
  const often = p?.restarts ? `Stopped by itself ${plural(p.restarts, "time")} since the server started` : undefined;
  switch (p?.state) {
    case "down":
      return { name, status: "error", text: "Crashed, starting again", note: p.ended ? `It ${p.ended.why}` : often };
    case "starting":
      return { name, status: "warn", text: "Starting", note: often };
    case "stopping":
      return { name, status: "off", text: "Stopping" };
    default:
      return { name, status: "ok", text: "Running", note: often };
  }
}

/** A module an admin switches on and off: its program's crash first, then its own word. */
function module(name: string, role: ProgramRole, programs: ProgramStatus[], own: ServiceFacts["cantor"]): Service {
  if (!own?.enabled) return { name, status: "off", text: "Off" };
  const p = program(name, role, programs);
  if (p.status !== "ok" || own.running) return p;
  return own.problem ? { name, status: "error", text: "Not running", note: own.problem } : { name, status: "warn", text: "Starting", note: p.note };
}

export function services(f: ServiceFacts): Service[] {
  return [
    program("Vesper server", "control", f.programs),
    program("Screens and sound", "display", f.programs),
    f.codex ? program("Codex", "control", f.programs) : { name: "Codex", status: "off", text: "Off" },
    module("Cantor | Live", "desk", f.programs, f.cantor),
    module("Transept", "switcher", f.programs, f.transept),
    program("Site network", "node", f.programs),
  ];
}
