import { render } from "preact";
import { enterDemo, demoOn, isDemo, twin } from "./demo/on.ts";
import "./styles/fonts.css";
import "./styles/app.css";
import "./styles/real.css";

const root = document.getElementById("app");
const to = twin(location.pathname, demoOn());
if (to !== undefined) location.replace(to + location.search + location.hash);
else if (root !== null && isDemo(location.pathname)) {
  enterDemo();
  void import("./demo/Demo.tsx").then(({ default: Demo }) => {
    render(<Demo />, root);
  });
} else if (root !== null) {
  void import("./pages/front.tsx").then(({ Front }) => {
    render(<Front />, root);
  });
}
