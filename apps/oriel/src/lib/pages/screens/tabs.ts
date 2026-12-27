// The Screens page's tabs (unit tested).

export type ScreensTab = "screens" | "displays" | "channels" | "looks";

const TABS: { value: ScreensTab; label: string; title: string }[] = [
  { value: "screens", label: "Screens", title: "What this server renders and where it sends it; changes go live on Apply" },
  { value: "displays", label: "Displays", title: "Every display: this server's and the display boxes'" },
  { value: "channels", label: "Channels", title: "Named feeds the displays follow" },
  { value: "looks", label: "Looks", title: "Which layers each screen shows" },
];

/** The tabs a server has: Channels only where it runs display boxes (`mosaic`). */
export function screensTabs(mosaic: boolean): typeof TABS {
  return TABS.filter((t) => mosaic || t.value !== "channels");
}

/** The tab to show for the one picked last (another server may not have it). */
export function screensTab(picked: ScreensTab, mosaic: boolean): ScreensTab {
  return screensTabs(mosaic).some((t) => t.value === picked) ? picked : "displays";
}
