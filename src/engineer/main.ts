// Entry point of the engineer page (engineer.html), the view-only dashboard the
// app serves to a friend while sharing. See src-tauri/src/engineer/.
import { mount } from "svelte";
import "../app.css";
import { installBridge } from "./bridge";
import Engineer from "./Engineer.svelte";
import { tokenFrom } from "./merge";

const token = tokenFrom(location.hash, location.search);
if (token) installBridge(token);
// A new link pasted into an open tab only changes the part after #, which
// doesn't reload the page by itself; start over with its token.
addEventListener("hashchange", () => location.reload());
document.body.classList.add("companion", "engineer");

export default mount(Engineer, {
  target: document.getElementById("app")!,
  props: { token },
});
