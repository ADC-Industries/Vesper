// What the site state (siteAdmin.svelte.ts) needs from the app it runs in: the open connection's
// REST client, who the server is, the site key, notices and questions. Oriel's main connection
// gives them (state/site.svelte.ts), and so does Vesper Site Manager's own (shell/app.svelte.ts).

import type { CodexStatus } from "$protocol";
import type { RestClient } from "../rest";
import type { CodexBoxPrompts } from "./codexBox";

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
  /** `list` (Vesper Site Manager): lines under the message, for a question with a lot at stake
   *  (`[]`: no lines); Cancel then has the focus. */
  confirm(title: string, message: string, confirm?: string, danger?: boolean, list?: string[]): Promise<boolean>;
  askText(title: string, value?: string, confirm?: string, label?: string): Promise<string | null>;
  /** The Codex box's questions (Oriel offers to pair or connect there); absent: asked with
   *  `confirm`, the rest told. */
  codexBoxPrompts?(): CodexBoxPrompts;
}
