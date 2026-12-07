// The shared Vesper client: the server's REST API and event socket, the show-state store and
// previews, and the link to a server (finding it, keys, pairing and sessions). Plain TypeScript
// and Svelte stores/runes; no UI. Every Vesper app imports it as `@vesper/client`.
//
// What stays the app's: its name (`ConnectionOptions.clientName`/`appName`) and its storage
// (`new Credentials({ prefix })`, passed to `ServerLink`).

export * from "./address";
export * from "./computerName";
export * from "./config";
export * from "./connectList";
export * from "./connection";
export * from "./errors";
export * from "./launcher";
export * from "./link.svelte";
export * from "./pairing";
export * from "./preview";
export * from "./rest";
export * from "./siteKey";
export * from "./siteSession";
export * from "./socket";
export * from "./state";
export * from "./storage";
export * from "./tauri";
