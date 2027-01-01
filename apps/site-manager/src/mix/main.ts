// The musicians' mix page, `/mix/` on the server (protocol README, "In-ear packs"): a page of its
// own in Vesper Site Manager's build, which the server serves there. It shares nothing with
// the app but the build.
import { mount } from "svelte";
import "@vesper/ui/theme.css";
import MixPage from "./MixPage.svelte";

export default mount(MixPage, { target: document.getElementById("app")! });
