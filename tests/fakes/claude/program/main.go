// Command program is the stand-in for Claude Code as a file of its own, for a devbox in a container.
package main

import (
	"os"

	"github.com/prabhask5/devbox/tests/fakes/claude"
)

func main() { os.Exit(claude.Main(os.Args[1:])) }
