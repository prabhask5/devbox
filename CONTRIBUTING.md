# Contributing

Changes are welcome: a bug, a doc that is wrong, a small feature. For something larger, open an issue first so we can agree on what it should do.

1. [docs/development.md](docs/development.md) says how to set up, build and test. [CLAUDE.md](CLAUDE.md) holds the rules of the code and the reasons behind them, and [ARCHITECTURE.md](ARCHITECTURE.md) how each part works.
2. Write the test first, in `tests/`, against the fakes. Tests never touch the machine they run on.
3. Update the docs for what changed, in the same pull request.
4. Open a pull request. CI runs every stage on it; `ci / required` must pass.

devbox is released under the [MIT license](LICENSE), and what you contribute is released under it too.
