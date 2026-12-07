// The Vesper Launcher's window and its tray flyout: a third entry of Oriel's build
// (`launcher.html`), served by the Launcher's local API on this PC (`GET /` the window,
// `GET /tray` the flyout) from the folder its package installs. Only the page asked for is
// loaded.
import { mount } from "svelte";
import "@vesper/ui/theme.css";

const target = document.getElementById("app")!;
if (location.pathname.replace(/\/+$/, "") === "/tray") {
  document.title = "Vesper Launcher (tray)";
  const { default: TrayFlyout } = await import("./TrayFlyout.svelte");
  mount(TrayFlyout, { target });
} else {
  const { default: LauncherApp } = await import("./LauncherApp.svelte");
  mount(LauncherApp, { target });
}
