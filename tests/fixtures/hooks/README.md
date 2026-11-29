# Hook fixtures

What the agents send through their hooks and show when they ask, so that the hub is tested against
what they really do.

- `payloads/<agent>.<Event>.json`: the hook payloads the fake agents (`tests/fakes/agents`) send
  through the real relay, with `__SESSION__`, `__CWD__` and `__PROMPT__` filled in.
  - **Claude Code**: recorded from the running agent, version 2.1.332. `StopFailure` cannot be
    provoked; it has the recorded common fields and its own as documented.
  - **Codex**: written from the schemas Codex generates for its hooks
    (`codex-rs/hooks/schema/generated` at `rust-v0.172.0`). Not recorded from a running Codex.
  - **opencode**: what devbox's own plugin sends (`internal/hooks/opencode-plugin.js`), which
    `tests/web/opencode-plugin.test.ts` runs with opencode's event shapes (`v1.19.6`).
- `screens/claude.*.txt`: Claude Code's permission prompts for a shell command and for an edit,
  captured with `tmux capture-pane -p`. `TestClaudesAnswerKeysAreWhatItsRecordedPromptsTake` holds
  the answer keys of `internal/hub/adapters` to them.
- `settings/`: inputs and expected outputs of the hook installers (`internal/hooks`).

## Recording again

When an agent changes its hooks or its prompts (Claude Code here; the others the same way with
their own hook files):

1. In a scratch directory, write a settings file whose hook for every event appends its standard
   input to a file: `"command": "cat >> rec/claude.<Event>.jsonl"`.
2. Start the agent in tmux: `claude --settings rec.json --permission-mode default`.
3. Ask it for a shell command and for an edit. At each prompt, `tmux capture-pane -p` into
   `screens/`. Answer one with `1` and one with Escape. Quit.
4. Take one line per event into `payloads/`, with the session id, the directory and the prompt
   replaced by `__SESSION__`, `__CWD__` and `__PROMPT__`.
5. Update the version here and in section 5 of `CLAUDE.md`.
