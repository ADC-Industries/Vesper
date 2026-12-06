// Shots of Settings ▸ Controllers (see scripts/shots.mjs for `ctx`). The browser build first:
// the note that controllers need the desktop app. Then a second tab of the same browser context
// with a stand-in for the desktop shell (`__TAURI_INTERNALS__`): a made-up Stream Deck MK.2 and
// a Stream Deck Mini plugged in, and a MIDI pad controller; this computer's mappings seeded in
// local storage (next/previous with the next group, a running timer highlighted, a message, a
// prop, a clear, a slide, a coloured key, a page key). Then Learn and a key pressed on the deck
// (the stand-in fires the shell's `streamdeck-key` event): the key is selected; Learn and a MIDI
// pad hit: a new MIDI row. The press flash set to blue and a key pressed over and over: the
// deck and the preview show the blue ring. The stand-in records what the page sends the deck (key faces) and the
// shots check that it did. Made-up serial numbers and names only.

const MK2 = { id: "0080-SYNTHMK2001", model: "Stream Deck MK.2", productId: 0x80, serial: "SYNTHMK2001", cols: 5, rows: 3, buttons: 0, keyPx: 72 };
const MINI = { id: "0063-SYNTHMINI01", model: "Stream Deck Mini", productId: 0x63, serial: "SYNTHMINI01", cols: 3, rows: 2, buttons: 0, keyPx: 80 };
const SNAPSHOT = { decks: [MK2, MINI], midi: [{ name: "Example Pads MIDI 1", feedback: true, listening: true }], deckProblem: null, midiProblem: null };

// Fixture documents (test/stub/fixtures): timers, messages, a prop.
const TIMER = "a58d3d0d-1156-47fb-ae58-4f2045faa7c8";
const MESSAGE = "b839ee0c-15dd-4cbd-8a45-ca3a8943abd0";
const PROP = "55a5fa28-6180-40d0-af62-d4a768903dad";

const CONFIG = {
  version: 1,
  decks: {
    [MK2.id]: {
      model: MK2.model,
      brightness: 80,
      pages: [
        {
          0: { action: { type: "prev" } },
          1: { action: { type: "next" } },
          2: { action: { type: "playlistItem", dir: "next" } },
          4: { action: { type: "clearAll" }, color: "#c0392b" },
          5: { action: { type: "timer", id: TIMER, op: "toggle" } },
          6: { action: { type: "message", id: MESSAGE, op: "toggle" } },
          7: { action: { type: "prop", id: PROP } },
          8: { action: { type: "section", name: "Chorus" }, color: "#3559c7" },
          9: { action: { type: "clearLayer", layer: "slide" } },
          10: { action: { type: "slide", index: 0 } },
          11: { action: { type: "stageMessage", text: "Wrap up", op: "toggle" }, label: "Wrap up" },
          14: { action: { type: "page", op: "next" } },
        },
        { 14: { action: { type: "page", op: "prev" } } },
      ],
    },
  },
  midi: [{ port: "Example Pads MIDI 1", kind: "note", channel: 10, number: 36, binding: { action: { type: "next" } } }],
};

export default async function ({ page, stub, settle, shot, step, shotOf }) {
  await step("controllers: browser note", async () => {
    await page.keyboard.press("Control+Comma");
    await settle(400);
    await page.getByRole("navigation", { name: "Settings sections" }).getByRole("button", { name: "Controllers", exact: true }).click();
    await settle(300);
    await page.getByTestId("controllers-web").waitFor({ timeout: 5000 });
    await shot("settings-controllers-web");
    await page.getByRole("toolbar", { name: "Settings" }).getByRole("button", { name: "Close" }).click();
    await settle(200);
  });

  const tab = await page.context().newPage();
  await tab.addInitScript(
    ({ snapshot, config }) => {
      localStorage.setItem("oriel.pref.controllers", JSON.stringify(config));
      const callbacks = new Map();
      const listeners = [];
      let next = 1;
      window.__deckCalls = [];
      window.__emit = (event, payload) => {
        for (const l of listeners) if (l.event === event) callbacks.get(l.handler)?.({ event, id: 0, payload });
      };
      window.__TAURI_INTERNALS__ = {
        metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main", windowLabel: "main" } },
        transformCallback: (cb) => {
          const id = next++;
          callbacks.set(id, cb);
          return id;
        },
        invoke: async (cmd, args) => {
          if (cmd === "discover_servers") return [];
          if (cmd === "launch_link") return null;
          if (cmd === "launcher_oriel_key") return null;
          if (cmd === "downloads_list") return [];
          if (cmd === "plugin:event|listen") {
            listeners.push({ event: args.event, handler: args.handler });
            return listeners.length;
          }
          if (cmd === "plugin:event|unlisten") return null;
          if (cmd === "controllers_list") return snapshot;
          if (cmd === "streamdeck_set_keys" || cmd === "streamdeck_brightness" || cmd === "midi_send" || cmd === "midi_listen") {
            window.__deckCalls.push({ cmd, ...args });
            return null;
          }
          throw new Error(`${cmd}: not in the shots`);
        },
      };
    },
    { snapshot: SNAPSHOT, config: CONFIG },
  );
  const settleTab = async (ms) => {
    await tab.waitForLoadState("networkidle").catch(() => {});
    await new Promise((r) => setTimeout(r, ms));
  };
  try {
    await tab.goto(stub.url + "/");
    await tab.locator("#addr").fill(stub.url);
    await tab.getByRole("button", { name: "Connect", exact: true }).click();
    await tab.locator(".oriel .logo").waitFor({ timeout: 15_000 });
    await settleTab(800);
    await step("controllers: the decks", async () => {
      await tab.keyboard.press("Control+Comma");
      await settleTab(400);
      await tab.getByRole("navigation", { name: "Settings sections" }).getByRole("button", { name: "Controllers", exact: true }).click();
      await tab.getByTestId("controllers-deck").first().waitFor({ timeout: 5000 });
      await settleTab(500);
      // The page drew the decks: faces for both, the MK.2's timer key highlighted.
      const calls = await tab.evaluate(() => window.__deckCalls);
      const mk2 = calls.filter((c) => c.cmd === "streamdeck_set_keys" && c.device === "0080-SYNTHMK2001").pop();
      if (!mk2 || mk2.keys.length !== 15) throw new Error("the MK.2's keys were not sent");
      if (mk2.keys[5].highlight !== "active") throw new Error("the running timer's key isn't highlighted");
      if (mk2.keys[1].label !== "Next" || !mk2.keys[1].detail) throw new Error("the Next key has no next group");
      if (!calls.some((c) => c.cmd === "streamdeck_set_keys" && c.device === "0063-SYNTHMINI01" && c.keys.length === 6)) throw new Error("the Mini's keys were not sent");
      if (!calls.some((c) => c.cmd === "streamdeck_brightness" && c.percent === 80)) throw new Error("the brightness was not sent");
      // On this page every MIDI input is listened to.
      if (calls.filter((c) => c.cmd === "midi_listen").pop()?.ports !== null) throw new Error("not every MIDI input is listened to on the page");
      await shotOf(tab, "settings-controllers");
    });
    await step("controllers: press flash", async () => {
      // Blue chosen, and a key pressed on the deck again and again (each press keeps it lit):
      // the deck and the preview show the blue ring.
      await tab.getByRole("radiogroup", { name: "Press flash" }).getByRole("radio", { name: "Blue" }).click();
      await settleTab(200);
      if (JSON.parse(await tab.evaluate(() => localStorage.getItem("oriel.pref.controllers"))).flash !== "blue") throw new Error("the press flash wasn't kept");
      await tab.evaluate(() => {
        const press = () => window.__emit("streamdeck-key", { device: "0080-SYNTHMK2001", key: 9, down: true });
        press();
        window.__presser = setInterval(press, 100);
      });
      await settleTab(300);
      const calls = await tab.evaluate(() => window.__deckCalls);
      const mk2 = calls.filter((c) => c.cmd === "streamdeck_set_keys" && c.device === "0080-SYNTHMK2001").pop();
      if (mk2?.keys[9].highlight !== "flash" || mk2.keys[9].ring !== "#3b8cff") throw new Error("the pressed key has no blue flash on the deck");
      if (!(await tab.getByRole("button", { name: /^Key 10:/ }).evaluate((el) => el.classList.contains("flash")))) throw new Error("the preview doesn't show the flash");
      await shotOf(tab, "settings-controllers-flash");
      await tab.evaluate(() => clearInterval(window.__presser));
      await settleTab(400);
    });
    await step("controllers: a key selected", async () => {
      await tab.getByRole("button", { name: /^Key 6:/ }).click();
      await settleTab(300);
      await tab.getByTestId("controller-action").first().scrollIntoViewIfNeeded();
      await shotOf(tab, "settings-controllers-key");
    });
    await step("controllers: learn from the deck", async () => {
      await tab.getByTestId("controllers-learn").click();
      await tab.evaluate(() => window.__emit("streamdeck-key", { device: "0063-SYNTHMINI01", key: 4, down: true }));
      await tab.evaluate(() => window.__emit("streamdeck-key", { device: "0063-SYNTHMINI01", key: 4, down: false }));
      await settleTab(300);
      const h = tab.getByRole("heading", { name: "Key 5", exact: true });
      if (!(await h.isVisible())) throw new Error("the key pressed on the Mini wasn't selected");
      // Give it an action: Look… none in the stub: a clear group would be empty too; Clear layer.
      await tab.getByTestId("controller-action").locator("#ca-kind").selectOption("clearLayer");
      await settleTab(300);
      await h.scrollIntoViewIfNeeded();
      await shotOf(tab, "settings-controllers-learn-key");
    });
    await step("controllers: learn a MIDI pad", async () => {
      await tab.getByTestId("controllers-learn").click();
      await settleTab(100);
      await shotOf(tab, "settings-controllers-learning");
      await tab.evaluate(() => window.__emit("midi-message", { port: "Example Pads MIDI 1", message: { kind: "noteOn", channel: 10, number: 38, value: 100 } }));
      await settleTab(300);
      const rows = tab.getByTestId("controllers-midi").locator(".mrow");
      if ((await rows.count()) !== 2) throw new Error("the MIDI pad wasn't learned");
      await tab.getByTestId("controllers-midi").scrollIntoViewIfNeeded();
      await shotOf(tab, "settings-controllers-midi");
    });
  } finally {
    await tab.close();
  }
}
