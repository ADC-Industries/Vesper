// The apps open in this person's session, as the tray app tells its pages (the flyout and the
// window): it sets `window.vesperOpenApps` and sends the event `vesper-open-apps` with the
// list while one of them is showing. A browser gets neither: its pages show no Launch / Open.

/** The app names in what the tray app sent (anything else is left out). */
const names = (v: unknown): string[] | null => (Array.isArray(v) ? v.filter((x): x is string => typeof x === "string") : null);

/**
 * Follows the tray app's list: `set` gets it now (when the tray app already sent one) and each
 * time it is sent again. Returns the function that stops following it.
 */
export function followOpenApps(set: (apps: string[]) => void): () => void {
  const now = names((window as { vesperOpenApps?: unknown }).vesperOpenApps);
  if (now) set(now);
  const on = (e: Event) => {
    const v = names((e as CustomEvent).detail);
    if (v) set(v);
  };
  addEventListener("vesper-open-apps", on);
  return () => removeEventListener("vesper-open-apps", on);
}
