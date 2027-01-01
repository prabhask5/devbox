import "./upright.ts";
import { render } from "preact";
import { enterDemo, demoOn, isDemo, twin } from "./demo/on.ts";
import { pressedOnce } from "./once.ts";
import { opens } from "./opening.ts";
import "./styles/fonts.css";
import "./styles/app.css";
import "./styles/real.css";
import "./styles/parts.css";
import { launchImage, paintFirst, roomForKeyboard, wholeScreen } from "./viewport.ts";

const root = document.getElementById("app");
/** From here on there is something else on the page (index.html). */
const begun = (): void => {
  document.querySelector(".first")?.remove();
};
paintFirst();
roomForKeyboard();
wholeScreen();
pressedOnce();
// At the editor's address this page stands in for the editor, and there is no demo.
const api = document.querySelector<HTMLMetaElement>('meta[name="devrex-api"]')?.content ?? "";
const to = api === "" ? twin(location.pathname, demoOn()) : undefined;
if (to !== undefined) location.replace(to + location.search + location.hash);
else if (root !== null && api === "" && isDemo(location.pathname)) {
  enterDemo();
  const open = opens();
  launchImage("/demo");
  void open
    .then(() => import("./demo/Demo.tsx"))
    .then(({ default: start }) => {
      start(root);
      begun();
    });
} else if (root !== null) {
  const open = api === "" ? opens() : undefined;
  if (api === "") launchImage("");
  const front = Promise.resolve(open).then(() => import("./pages/front.tsx"));
  void Promise.all([front, asked()]).then(([{ Front }, at]) => {
    render(<Front api={at} beside={api !== ""} />, root);
    begun();
  });
}

/** Which address is asked. Beside the editor it is DevRex's, so that signing in opens both; where
 * that can't be reached (its name leads nowhere yet), this page's own. */
async function asked(): Promise<string> {
  if (api === "") return "";
  try {
    const r = await fetch(`${api}/api/v1/me`, {
      credentials: "include",
      signal: AbortSignal.timeout(4000),
    });
    return r.headers.get("Content-Type")?.includes("json") === true ? api : "";
  } catch {
    return "";
  }
}
