---
name: docs
description: Write a plan, a design, a spec, notes or a report as a doc the user reads, edits and comments on beside the chat, and work through their comments. Use when the user asks for a plan, a doc, a design or a write-up, says "write it down", or comments on a doc. Not for answers, and not for a plan nobody asked for.
---

# Docs

A doc is markdown that you and the user both change, on DevRex and on their phone. It outlives the session. Make one only when the user asks for one: a plan, a design, a spec, notes, a report. Everything else is an answer in the chat, and what belongs to a repository goes in its `docs/`.

```bash
devbox doc list
printf '%s' "$text" | devbox doc new "Feed: offline reading" --plan    # --plan: a plan of this repository's
devbox doc read "Feed: offline reading"
devbox doc edit "Feed: offline reading" --old "two weeks" --new "one week"
devbox doc image "Feed: offline reading" .qa/feed.png                  # prints the markdown that shows it
```

## Writing one

- **Short, and the answer first.** What is decided, then why, then how. A table for what is compared, a picture for what has a shape. Leave out what the reader knows.
- **A flow is drawn as code:** a fenced block with ```` ```mermaid ```` and `flowchart` lines (`a[App] --> b[API]`), which DevRex draws by day and by night. Anything else is a picture: `devbox doc image`.
- **A plan** says the goal, the approach, the steps as `- [ ]`, the files touched, the tests, the risks and the open questions: only the parts that say something. Put what you are not sure of under open questions, each with what you would do.
- **Change a passage, never the whole.** The user may be typing in it: `devbox doc edit` replaces the text you name and leaves the rest as they have it.

## Comments

The user comments on a passage and presses Send; it comes to you as one message.

```bash
devbox doc comments "Feed: offline reading"       # each with its id and the text it is about
devbox doc resolve "Feed: offline reading" c3 --note "One week, as you said."
```

Do what each asks, in the doc, then resolve it with a short note. Disagree in the note, with the reason, and leave the comment open. Nothing is built before the user says so: "build it" is the word, or the button that says it. Then work through the steps and tick each one in the doc as it is done.
