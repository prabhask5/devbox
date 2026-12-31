# devbox-core

The library behind the [devbox](https://github.com/prabhask5/devbox) command: `up`, `down`, `status`, `doctor` and `passcode` as functions that return a report, the configuration files, the Incus client, and the questions, steps and progress a person sees at the terminal.

All access to the machine goes through one trait, `devbox_core::system::System`, so a program that embeds it decides everything it does there, and a test needs no machine. [How to embed it](https://github.com/prabhask5/devbox/blob/main/docs/embedding.md), and [how it works](https://github.com/prabhask5/devbox/blob/main/ARCHITECTURE.md).

Licensed under the [MIT license](https://github.com/prabhask5/devbox/blob/main/LICENSE).
