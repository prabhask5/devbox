# devbox-context

Writes a factual, current description of how somebody works and what they work on, from their repositories, for coding agents to read. Part of [devbox](https://github.com/prabhask5/devbox).

All access to the machine goes through one trait, `devbox_core::system::System`, so a program that embeds it decides everything it does there, and a test needs no machine. [How to embed it](https://github.com/prabhask5/devbox/blob/main/docs/embedding.md), and [how it works](https://github.com/prabhask5/devbox/blob/main/ARCHITECTURE.md).

Licensed under the [MIT license](https://github.com/prabhask5/devbox/blob/main/LICENSE).
