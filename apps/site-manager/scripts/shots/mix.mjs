// Shots of the mix page (`mix.html`, served at `/mix/`; see scripts/shots.mjs for `ctx`) on the
// synthetic pack of apps/oriel/test/stub/packs.mjs, in pages of its own: a tablet in the job's
// larger size, a phone in the smaller. Joining (by the QR code's address, by typing, a wrong
// code), "Which channel is you?", the mix, a channel's left and right, a mute, the other pack,
// a fader dragged, a change made at the desk, long names, the page turned the other way, no
// connection and back by itself, no pack yet, the desk off, the device turned off.
import { PACK_CODE } from "../../../oriel/test/stub/packs.mjs";

export default async function ({ page: site, w, stub, ctl, shotOf, step, watch }) {
  const tablet = w > 1200;
  const context = await site.context().browser().newContext({
    viewport: tablet ? { width: 1080, height: 720 } : { width: 390, height: 844 },
    hasTouch: true,
    isMobile: !tablet,
  });
  const page = await context.newPage();
  watch(page);
  page.on("pageerror", (e) => console.warn(`shots: [${w}] mix: page error: ${e.message}`));
  const of = tablet ? "tablet" : "phone";
  const shot = async (name) => {
    await page.evaluate(() => document.fonts.ready);
    await page.waitForTimeout(350);
    await shotOf(page, `mix-${of}-${name}`);
  };
  const seen = (l) => l.waitFor({ timeout: 5000 });
  const gone = (l) => l.waitFor({ state: "detached", timeout: 5000 });
  const sheet = page.getByRole("dialog");
  const channel = (n) => page.getByTestId(tablet ? `strip-${n}` : `row-${n}`);
  /** A level says `want`. */
  const level = async (label, want) => {
    const s = page.getByRole("slider", { name: label });
    for (let i = 0; ; i++) {
      const v = await s.first().getAttribute("aria-valuetext");
      if (v === want) return;
      if (i === 50) throw new Error(`${label} is ${v}, not ${want}`);
      await page.waitForTimeout(100);
    }
  };
  try {
    await ctl("packs", { reset: true });
    await step("mix: a wrong code", async () => {
      await page.goto(`${stub.url}/mix/`);
      await seen(page.getByTestId("join"));
      await shot("join");
      await page.getByRole("textbox", { name: "Code" }).fill("AAAAA-AAAAA");
      await page.getByRole("button", { name: "Join" }).click();
      await seen(page.getByRole("alert"));
      await shot("join-wrong");
    });
    await step("mix: joined by the code in the address", async () => {
      await page.goto(`${stub.url}/mix/?again#${PACK_CODE.replace("-", "")}`);
      await seen(page.getByTestId("choose-me"));
      if (page.url().includes("#")) throw new Error("the code stays in the address");
      await shot("who");
      await page.getByTestId("choose-me").getByRole("button", { name: "Bass" }).click();
      await gone(sheet);
    });
    await step("mix: the mix", async () => {
      await seen(channel(4).getByText("Bass (me)").first());
      await shot("mix");
      await page.getByRole("button", { name: "More me" }).click();
      await level("Bass in my mix", "+4.0 dB");
      await page.getByRole("button", { name: "Less everyone else" }).click();
      await level("Kick in my mix", "−5.6 dB");
      await shot("more-me");
    });
    await step("mix: a channel", async () => {
      await channel(5).getByRole("slider").tap();
      await seen(sheet.getByText("Left or right"));
      await shot("channel");
      await sheet.getByRole("button", { name: "Put in the middle" }).click();
      await seen(sheet.getByRole("button", { name: "Put in the middle", disabled: true }));
      await sheet.getByRole("button", { name: "Close" }).click();
      await gone(sheet);
    });
    await step("mix: a fader dragged", async () => {
      const box = await channel(8).getByRole("slider").boundingBox();
      const [x, y] = [box.x + box.width / 2, box.y + box.height / 2];
      const by = tablet ? [0, -box.height / 10] : [box.width / 10, 0];
      await page.mouse.move(x, y);
      await page.mouse.down();
      for (let i = 1; i <= 4; i++) await page.mouse.move(x + (by[0] * i) / 4, y + (by[1] * i) / 4);
      await page.mouse.up();
      await page.waitForTimeout(300);
      if (await sheet.count()) throw new Error("a drag opened the channel");
      const at = parseFloat((await channel(8).getByRole("slider").getAttribute("aria-valuetext")).replace("−", "-"));
      if (!(at > -7 && at < -3)) throw new Error(`dragged from −7.2 up a little: ${at}`);
    });
    await step("mix: a mute, and a change at the desk", async () => {
      await channel(7).getByRole("button", { name: "Turn off Keys" }).click();
      await seen(channel(7).getByRole("button", { name: "Turn on Keys" }));
      await ctl("packs", { desk: { bus: 3, level: -12, channels: [{ n: 1, level: 0 }] } });
      await level("Kick in my mix", "0.0 dB");
      await level("Pack level", "−12.0 dB");
      await shot("changed");
    });
    await step("mix: the other pack", async () => {
      await page.getByRole("button", { name: "In-ear pack 3. Change pack" }).click();
      await shot("packs");
      await sheet.getByRole("button", { name: "Keys pack" }).click();
      await seen(page.getByRole("button", { name: "Keys pack. Change pack" }));
      await page.reload();
      await seen(page.getByRole("button", { name: "Keys pack. Change pack" }));
    });
    await step("mix: this device", async () => {
      await page.getByRole("button", { name: "This device" }).click();
      await shot("device");
      await sheet.getByRole("button", { name: "Type a new code" }).click();
      await shot("new-code");
      await sheet.getByRole("button", { name: "Keep my mix" }).click();
      await gone(sheet);
    });
    await step("mix: long names, and the page turned", async () => {
      await ctl("packs", { names: { pack: "Worship leader's in-ear pack, second set", channels: { 1: "Kick drum inside microphone", 4: "Bass guitar through the amplifier", 10: "Pulpit and lectern microphone" } } });
      await page.getByRole("button", { name: "Keys pack. Change pack" }).click();
      await shot("long-packs");
      await sheet.getByRole("button", { name: "Worship leader's" }).click();
      await seen(page.getByRole("button", { name: /^Worship leader's .*Change pack$/ }));
      await seen(channel(4).getByText("Bass guitar through the amplifier (me)").first());
      await shot("long");
      await ctl("packs", { reset: true });
      await seen(page.getByRole("button", { name: "In-ear pack 3. Change pack" }));
      const { width, height } = page.viewportSize();
      await page.setViewportSize({ width: height, height: width });
      await shot("turned");
      await page.setViewportSize({ width, height });
    });
    await step("mix: no connection, then back by itself", async () => {
      await ctl("packs", { line: "down" });
      await seen(page.getByTestId("lost"));
      await shot("lost");
      await ctl("packs", { line: "on" });
      await page.getByTestId("lost").waitFor({ state: "detached", timeout: 15_000 });
    });
    await step("mix: no pack yet", async () => {
      await ctl("packs", { given: false });
      await seen(page.getByTestId("no-pack"));
      await shot("no-pack");
      await ctl("packs", { given: true });
      await gone(page.getByTestId("no-pack"));
    });
    await step("mix: the desk off", async () => {
      await ctl("packs", { running: false });
      await seen(page.getByTestId("alone"));
      await shot("no-desk");
      await ctl("packs", { running: true });
      await gone(page.getByTestId("alone"));
    });
    await step("mix: turned off", async () => {
      await ctl("packs", { line: "ended" });
      await seen(page.getByText("This device was turned off"));
      await shot("ended");
    });
  } finally {
    await ctl("packs", { reset: true });
    await context.close();
  }
}
