// The Launcher's local API (`/launcher/v1/...`), called from its own page (same origin: the
// Launcher refuses other origins). Errors carry the Launcher's `{"error": {code, message}}`.

/** A refused call: the Launcher's message, its code and status, and what else it answered. */
export class LauncherError extends Error {
  constructor(
    message: string,
    readonly status: number,
    readonly code?: string,
    readonly data?: unknown,
  ) {
    super(message);
  }
}

export type Fetch = (input: string, init?: RequestInit) => Promise<Response>;

export class LauncherApi {
  constructor(
    /** Where the Launcher answers (`""`: this page's own origin). */
    readonly base = "",
    private readonly fetcher: Fetch = (i, init) => fetch(i, init),
  ) {}

  /** A call; `body` as JSON (or a Blob as it is, with `headers`). */
  async call<T>(method: string, path: string, body?: unknown, headers?: Record<string, string>): Promise<T> {
    const r = await this.raw(method, path, body, headers);
    if (!r.ok) {
      const d = r.data as { error?: { message?: string; code?: string } } | null;
      throw new LauncherError(d?.error?.message ?? `the Launcher answered ${r.status}`, r.status, d?.error?.code, r.data);
    }
    return r.data as T;
  }

  /** A call answered as it is (status and parsed body), refused or not. */
  async raw(method: string, path: string, body?: unknown, headers?: Record<string, string>): Promise<{ ok: boolean; status: number; data: unknown }> {
    const init: RequestInit & { headers: Record<string, string> } = { method, headers: { ...(headers ?? {}) } };
    if (method !== "GET") {
      if (typeof Blob !== "undefined" && body instanceof Blob) init.body = body;
      else {
        init.headers["Content-Type"] = "application/json";
        init.body = JSON.stringify(body ?? {});
      }
    }
    const r = await this.fetcher(this.base + "/launcher/v1" + path, init);
    const text = await r.text();
    let data: unknown = null;
    try {
      data = text ? JSON.parse(text) : null;
    } catch {
      data = text;
    }
    return { ok: r.ok, status: r.status, data };
  }

  /** A text answer (a product's log). */
  async text(path: string): Promise<string> {
    const r = await this.fetcher(this.base + "/launcher/v1" + path);
    return r.text();
  }
}
