// Command devbox-machine runs in a workflow of GitHub's that devbox started, in the checked out
// repository: it calls devbox, proves which run it is, and does the heavy work of one session until
// it is not needed any more.
//
//	devbox-machine https://dev.example.com <machine>
package main

import (
	"context"
	"errors"
	"fmt"
	"log/slog"
	"net/http"
	"net/url"
	"os"
	"os/signal"
	"syscall"
	"time"

	"github.com/coder/websocket"

	"github.com/prabhask5/devbox/internal/devapi"
	"github.com/prabhask5/devbox/internal/machine"
)

// alone is how long it tries to reach devbox before it gives up: then nobody needs it.
const alone = 10 * time.Minute

func main() {
	if len(os.Args) != 3 {
		fmt.Fprintln(os.Stderr, "usage: devbox-machine <address of DevRex> <machine>")
		os.Exit(2)
	}
	ctx, stop := signal.NotifyContext(context.Background(), syscall.SIGTERM, syscall.SIGINT)
	err := run(ctx, os.Args[1], os.Args[2])
	stop()
	if err != nil {
		fmt.Fprintln(os.Stderr, "devbox-machine:", err)
		os.Exit(1)
	}
}

func run(ctx context.Context, address, id string) error {
	u, err := url.Parse(address)
	if err != nil || u.Scheme != "https" || u.Host == "" {
		return errors.New(address + " is no address of DevRex")
	}
	dir, err := os.Getwd()
	if err != nil {
		return err
	}
	log := slog.New(slog.NewTextHandler(os.Stderr, nil))
	// What proves this run is not for the commands that run here.
	at, key := os.Getenv("ACTIONS_ID_TOKEN_REQUEST_URL"), os.Getenv("ACTIONS_ID_TOKEN_REQUEST_TOKEN")
	for _, name := range []string{"ACTIONS_ID_TOKEN_REQUEST_URL", "ACTIONS_ID_TOKEN_REQUEST_TOKEN", "ACTIONS_RUNTIME_TOKEN", "GITHUB_TOKEN"} {
		_ = os.Unsetenv(name)
	}
	s := &machine.Server{Dir: dir, Log: log}
	last := time.Now()
	for pause := time.Second; ; pause = min(2*pause, 20*time.Second) {
		began := time.Now()
		over, err := call(ctx, s, u, id, at, key)
		switch {
		case over:
			log.Info("devbox let this machine go")
			return nil
		case ctx.Err() != nil:
			return nil
		case errors.Is(err, errUnknown):
			return err
		}
		log.Info("devbox is not there", "error", err)
		if time.Since(began) > time.Minute {
			last, pause = time.Now(), time.Second // it was there until now
		}
		if time.Since(last) > alone {
			return errors.New("devbox was not there for ten minutes")
		}
		select {
		case <-ctx.Done():
		case <-time.After(pause):
		}
	}
}

var errUnknown = errors.New("devbox does not know this machine, or not any more")

func call(ctx context.Context, s *machine.Server, u *url.URL, id, at, key string) (over bool, err error) {
	word, err := machine.Prove(ctx, http.DefaultClient, at, key, u.Host)
	if err != nil {
		return false, err
	}
	c, resp, err := websocket.Dial(ctx, "wss://"+u.Host+devapi.Version+"/machines/"+url.PathEscape(id)+"/line", &websocket.DialOptions{ //nolint:bodyclose // the library's
		HTTPHeader: http.Header{"Authorization": {"Bearer " + word}}, CompressionMode: websocket.CompressionDisabled,
	})
	if err != nil {
		if resp != nil && (resp.StatusCode == http.StatusGone || resp.StatusCode == http.StatusForbidden) {
			return false, errUnknown
		}
		return false, err
	}
	c.SetReadLimit(-1)
	return s.Serve(ctx, websocket.NetConn(ctx, c, websocket.MessageBinary))
}
