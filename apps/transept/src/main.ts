import { mount } from "svelte";
import "@vesper/ui/theme.css";
import App from "./App.svelte";
import { APP_FULL_NAME } from "./lib/config";

document.title = APP_FULL_NAME;

const app = mount(App, { target: document.getElementById("app")! });

export default app;
