import { ApiRequestError } from "../server/rest";
import { CommandError } from "../server/socket";
import { siteRunHereText } from "./siteRunHere";

export { siteRunHereText };

/** A failure in plain words, for toasts and dialogs. */
export function errorText(e: unknown): string {
  if (e instanceof ApiRequestError && e.code === "siteRunHere") return siteRunHereText(e.site, e.message);
  if (e instanceof ApiRequestError || e instanceof CommandError) return e.message;
  if (e instanceof Error) return e.message;
  return String(e);
}
