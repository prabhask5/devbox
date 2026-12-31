# devbox-sync

Brings every GitHub repository in a folder up to date and never loses local work: each one is either updated with every local change still there, or left exactly as it was and reported. Part of [devbox](https://github.com/prabhask5/devbox).

All access to the machine goes through one trait, `devbox_core::system::System`, so a program that embeds it decides everything it does there, and a test needs no machine. [How to embed it](https://github.com/prabhask5/devbox/blob/main/docs/embedding.md), and [how it works](https://github.com/prabhask5/devbox/blob/main/ARCHITECTURE.md).

Licensed under the [MIT license](https://github.com/prabhask5/devbox/blob/main/LICENSE).
