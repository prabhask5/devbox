import { render } from "preact";
import { enterDemo, demoOn, isDemo, twin } from "./demo/on.ts";
import "./styles/fonts.css";
import "./styles/app.css";
import "./styles/real.css";

const root = document.getElementById("app");
// At the editor's address this page stands in for the editor, and there is no demo.
const api = document.querySelector<HTMLMetaElement>('meta[name="devrex-api"]')?.content ?? "";
const to = api === "" ? twin(location.pathname, demoOn()) : undefined;
if (to !== undefined) location.replace(to + location.search + location.hash);
else if (root !== null && api === "" && isDemo(location.pathname)) {
  enterDemo();
  void import("./demo/Demo.tsx").then(({ default: Demo }) => {
    render(<Demo />, root);
  });
} else if (root !== null) {
  void import("./pages/front.tsx").then(({ Front }) => {
    render(<Front api={api} />, root);
  });
}
