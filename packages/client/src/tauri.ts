// The desktop shell's (Tauri's) features every Vesper app's shell offers. Everything here degrades to
// "not available" in a plain browser.

import type { AdminLoginOffer } from "$protocol";

export interface DiscoveredServer {
  id: string;
  name: string;
  /** The name of the site the server runs (null: none of its own). */
  site?: string | null;
  version: string;
  protocolVersion: number;
  baseUrl: string | null;
}

export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

/** mDNS discovery through the shell's `discover_servers` command (empty in a browser). */
export async function discoverServers(timeoutMs = 1500): Promise<DiscoveredServer[]> {
  if (!isTauri()) return [];
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<DiscoveredServer[]>("discover_servers", { timeoutMs });
}

/** The client's side of a sign-in with a site's admin password: what it sends (`message`,
 *  `proof`), the proof expected back, and the session's token. */
export interface AdminLoginAnswer {
  message: string;
  proof: string;
  serverProof: string;
  token: string;
}

/** Answers a server's offer with the password typed (Site Manager's shell: the password is
 *  hashed and proved there, and never sent). */
export async function adminLoginAnswer(password: string, serverId: string, offer: AdminLoginOffer): Promise<AdminLoginAnswer> {
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<AdminLoginAnswer>("admin_login_answer", { password, serverId, offer });
}
