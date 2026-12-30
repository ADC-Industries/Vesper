// Signing in to a site with its admin password from a PC that isn't paired: the desktop app
// (a stand-in for its shell, `__TAURI_INTERNALS__`) finds a server on the network, a wrong
// password, the right one, Security, and Lock, which asks for the password again.
export default async function ({ page, w, h, stub, ctl, settle, shotOf, step }) {
  await step("sign in with the admin password", async () => {
    await ctl("site", { local: false, access: "operatorPcs" });
    stub.setMode("unpaired");
    const context = await page.context().browser().newContext({ viewport: { width: w, height: h } });
    await context.addInitScript((url) => {
      window.__TAURI_INTERNALS__ = {
        transformCallback: () => 1,
        invoke: async (cmd, args) => {
          if (cmd === "discover_servers") return [{ id: "stub-hall", name: "Booth A", site: "Example Church", version: "0.5.25", protocolVersion: 1, baseUrl: url }];
          if (cmd === "admin_login_answer") return { message: "00", proof: args.password === "correct horse" ? "right" : "wrong", serverProof: "server", token: "vlogin1-stub" };
          return null;
        },
      };
    }, stub.url);
    const p = await context.newPage();
    try {
      await p.goto(`${stub.url}/`);
      await p.getByTestId("connect-unlinked").getByRole("button", { name: /Booth A/ }).click();
      const field = p.getByTestId("admin-login-password");
      await field.waitFor({ timeout: 8000 });
      await settle(300);
      await shotOf(p, "login-password");
      await field.fill("wrong one");
      await p.getByRole("button", { name: "Sign in" }).click();
      await p.getByRole("alert").waitFor({ timeout: 5000 });
      await shotOf(p, "login-wrong");
      await p.getByRole("radio", { name: "Pairing code" }).click();
      await settle(200);
      await shotOf(p, "login-pair");
      await p.getByRole("radio", { name: "Admin password" }).click();
      await field.fill("correct horse");
      await p.getByRole("button", { name: "Sign in" }).click();
      await p.getByTestId("nav-security").click();
      await p.getByTestId("site-window").getByText("Signed in with the site's admin password").waitFor({ timeout: 5000 });
      await settle(400);
      await shotOf(p, "login-security");
      await p.getByRole("button", { name: "Lock", exact: true }).first().click();
      await field.waitFor({ timeout: 5000 });
      await settle(200);
      await shotOf(p, "login-locked");
    } finally {
      await context.close();
    }
  });
}
