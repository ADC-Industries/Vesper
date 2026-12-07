// The web admin panel (`http://<server>:5555/admin`): a second entry of Oriel's build that
// loads only the site administration and the server's maintenance pages, none of the show.
import { mount } from "svelte";
import "@vesper/ui/theme.css";
import AdminApp from "./AdminApp.svelte";
import { FAMILY_NAME } from "../lib/config";

document.title = `${FAMILY_NAME} admin`;

const app = mount(AdminApp, { target: document.getElementById("app")! });

export default app;
