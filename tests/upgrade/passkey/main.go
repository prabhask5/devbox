// Command passkey makes a passkey as a browser on a Mac would, for tests/upgrade/run.sh: the releases
// before 2.9 let nobody in without one. It takes the page's host, what the passkey is bound to and the
// server's challenge, and prints what the page sends.
package main

import (
	"encoding/json"
	"fmt"
	"os"

	"github.com/prabhask5/devbox/tests/fakes/authenticator"
)

func main() {
	if len(os.Args) != 4 {
		fmt.Fprintln(os.Stderr, "passkey <host> <party> <challenge>")
		os.Exit(2)
	}
	host, party, challenge := os.Args[1], os.Args[2], os.Args[3]
	made := authenticator.New(authenticator.ES256, party, "https://"+host).Create(challenge)
	made["challenge"] = challenge
	if err := json.NewEncoder(os.Stdout).Encode(made); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
