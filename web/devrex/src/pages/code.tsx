import type { JSX } from "preact";

const PARTS =
  /(\/\/.*$|#(?![[!]).*$|--\s.*$)|("(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.){2,}'|`[^`]*`)|\b(let|fn|pub|use|mut|for|in|const|return|import|from|export|async|await|if|else|match|struct|enum|impl|type|func|package|var|range|go|defer|class|def|while|new|function|interface|self|this)\b|\b([A-Za-z_]\w*)(?=\()|\b(\d[\w.]*)\b/g;

/** One line of code in colour: comments, text, words of the language, calls, numbers. */
export function colour(text: string): (string | JSX.Element)[] {
  const out: (string | JSX.Element)[] = [];
  let at = 0;
  for (const m of text.matchAll(PARTS)) {
    const [all, note, words, key, call] = m;
    if (m.index > at) out.push(text.slice(at, m.index));
    const kind =
      note !== undefined
        ? "k5"
        : words !== undefined
          ? "k2"
          : key !== undefined
            ? "k1"
            : call !== undefined
              ? "k3"
              : "k4";
    out.push(
      <span class={kind} key={m.index}>
        {all}
      </span>,
    );
    at = m.index + all.length;
  }
  if (at < text.length) out.push(text.slice(at));
  return out;
}
