// What the Site pages' state (site/sitePage.svelte.ts) and their tabs need from the app they
// run in: the open connection's REST client, who the server is, the site key, notices and
// questions. Oriel's main connection gives them (state/site.svelte.ts), and so does the web
// admin panel (admin/), which has no show state. The tabs get the state through Svelte's
// context (`provideSite` / `useSite`), so the same components serve both.

import type { CodexStatus } from "$protocol";
import { getContext, setContext } from "svelte";
import type { RestClient } from "../server/rest";
import type { CodexBoxPrompts } from "../server/codexBox";
import type { SitePageState } from "./sitePage.svelte";
import type { UpdatesState } from "./updatesPage.svelte";

export type NoticeLevel = "info" | "warning" | "error";

export interface SiteHost {
  /** The open connection's REST client (null: none). A new connection is a new client. */
  rest(): RestClient | null;
  /** The server's id and name (`GET /server`). */
  serverId(): string | null;
  serverName(): string | null;
  /** True when the server announces `cap` in its capabilities. */
  has(cap: string): boolean;
  /** The site's Codex as this server has it (`GET /codex`), null when unknown. */
  codex(): CodexStatus | null;
  /** The site key to send (given a Codex box: the one for it), null on the server machine. */
  siteKey(serverId?: string | null): string | null;
  /** Sent as `X-Client-Id` with requests that aren't JSON. */
  clientId(): string | null;
  /** Tells people something (`key`: a later notice with the same key replaces it). */
  notice(level: NoticeLevel, text: string, key?: string): void;
  confirm(title: string, message: string, confirm?: string, danger?: boolean): Promise<boolean>;
  askText(title: string, value?: string, confirm?: string, label?: string): Promise<string | null>;
  /** The Codex box's questions (Oriel offers to pair or connect there); absent: asked with
   *  `confirm`, the rest told. */
  codexBoxPrompts?(): CodexBoxPrompts;
}

/** What the Site tabs read: the page's state and the Updates tab's. */
export interface SiteContext {
  page: SitePageState;
  updates: UpdatesState;
}

const KEY = Symbol("site");

/** Gives the Site tabs below this component their state. */
export function provideSite(c: SiteContext): void {
  setContext(KEY, c);
}

/** The Site state the tabs read (from the nearest `provideSite`). */
export function useSite(): SiteContext {
  const c = getContext<SiteContext | undefined>(KEY);
  if (!c) throw new Error("useSite: no provideSite above this component");
  return c;
}
