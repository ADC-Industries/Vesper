// The shared Vesper client: the server's REST API and event socket, the show-state store and
// previews, the link to a server (finding it, keys, pairing and sessions), and the PC's sound
// (headphones from a monitor socket, the talkback microphone up). Plain TypeScript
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
export * from "./monitorAudio";
export * from "./monitorClient.svelte";
export * from "./pairing";
export * from "./preview";
export * from "./rest";
export * from "./services";
export * from "./siteKey";
export * from "./siteSession";
export * from "./socket";
export * from "./state";
export * from "./storage";
export * from "./talkbackClient.svelte";
export * from "./tauri";
export * from "./transcripts";
export * from "./transcripts.svelte";
