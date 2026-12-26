// Command cmd serves the scripted model on a port, for working an agent by hand.
package main

import (
	"log"
	"net/http"
	"os"
	"time"

	"github.com/prabhask5/devbox/tests/fakes/model"
)

func main() {
	s := &http.Server{Addr: os.Args[1], Handler: &model.Model{}, ReadHeaderTimeout: 5 * time.Second}
	log.Fatal(s.ListenAndServe())
}
