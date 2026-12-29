package devrexd

import (
	"bytes"
	"cmp"
	"context"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"log/slog"
	"net"
	"net/http"
	"net/url"
	"os"
	"os/signal"
	"path/filepath"
	"strings"
	"syscall"

	"github.com/prabhask5/devbox/internal/devapi"
)

// Name is what this program is called where it is devrexd: the same file as the gateway, under
// another name, so that the two are always of one release.
const Name = "devrexd"

// Main is devrexd's command line. Without a command it is the daemon; the rest is what runs in
// a session: its first program, its agents' hooks and connections, and their commands.
func Main(version string, args []string) int {
	if len(args) == 0 {
		return serve(version)
	}
	switch args[0] {
	case "--version":
		fmt.Println("devrexd " + strings.TrimPrefix(version, "v"))
		return 0
	case "session":
		return Session(args[1:])
	case "hook":
		return Hook()
	case "relay":
		if len(args) == 2 {
			return Relay(args[1])
		}
	case "mcp":
		if len(args) == 2 {
			return MCP(args[1])
		}
	case "artifact", "doc":
		return docCLI(args[1:])
	case "ask":
		return askCLI(args[1:])
	case "show":
		return showCLI(args[1:])
	case "schedule":
		return scheduleCLI(args[1:])
	case "machine":
		return machineCLI(args[1:])
	case "check":
		if len(args) == 3 {
			return Check(args[1], args[2])
		}
	case "mac":
		return macCLI()
	}
	fmt.Fprintln(os.Stderr, "usage: devrexd [session | hook | relay | mcp | artifact | ask | show | schedule | machine | mac | check]")
	return 2
}

// socketOf is devrexd's own socket: only its user may open it, and only the gateway and what
// runs in its sessions do.
func socketOf(runtime string) string {
	return cmp.Or(os.Getenv("DEVREXD_SOCKET"), filepath.Join(runtime, "devrexd.sock"))
}

func serve(version string) int {
	home, err := os.UserHomeDir()
	if err != nil {
		return complain(err)
	}
	runtime := cmp.Or(os.Getenv("XDG_RUNTIME_DIR"), fmt.Sprintf("/run/user/%d", os.Getuid()))
	self, err := os.Executable()
	if err != nil {
		return complain(err)
	}
	log := slog.New(slog.NewTextHandler(os.Stderr, nil))
	run := System{}
	o := Options{
		Home: home, Data: filepath.Join(home, ".local", "share", "devbox", "devrex"), State: filepath.Join(home, ".local", "state", "devbox"),
		Runtime: runtime, Code: filepath.Join(home, "code"), Work: filepath.Join(home, "work"), Artifacts: filepath.Join(home, "artifacts"),
		Rex: filepath.Join(runtime, "rex", "server.sock"), Socket: socketOf(runtime), Self: self, Docker: "/var/run/docker.sock",
		Run: run, World: Networks{Run: run}, Log: log, Version: version,
	}
	ctx, stop := signal.NotifyContext(context.Background(), syscall.SIGTERM, syscall.SIGINT)
	defer stop()
	d, err := New(ctx, o)
	if err != nil {
		return complain(err)
	}
	defer d.Close()
	_ = os.Remove(o.Socket)
	l, err := net.Listen("unix", o.Socket) //nolint:noctx // for as long as it runs
	if err != nil {
		return complain(err)
	}
	if err := os.Chmod(o.Socket, 0o600); err != nil {
		return complain(err)
	}
	return complain(d.Serve(ctx, l))
}

// asks calls devrexd from a session and gives its answer, or what it refused with.
func asks(path string, v, into any) error {
	runtime := cmp.Or(os.Getenv("XDG_RUNTIME_DIR"), fmt.Sprintf("/run/user/%d", os.Getuid()))
	data, err := json.Marshal(v)
	if err != nil {
		return err
	}
	req, err := http.NewRequest(http.MethodPost, "http://devrexd"+path, bytes.NewReader(data)) //nolint:noctx // a question waits for as long as its user takes
	if err != nil {
		return err
	}
	resp, err := client(socketOf(runtime), 0).Do(req)
	if err != nil {
		return errors.New("DevRex does not run here")
	}
	defer resp.Body.Close() //nolint:errcheck // read below
	data, err = io.ReadAll(resp.Body)
	if err != nil {
		return err
	}
	if resp.StatusCode/100 != 2 {
		var p devapi.Problem
		_ = json.Unmarshal(data, &p)
		return errors.New(cmp.Or(p.Text, resp.Status))
	}
	return json.Unmarshal(data, into)
}

func session1() (string, error) {
	if id := os.Getenv("DEVREX_SESSION"); id != "" {
		return id, nil
	}
	return "", errors.New("this works in a session of DevRex's only")
}

const artifactHelp = `usage:
  devbox artifact list                               names, repositories, last change, open comments
  devbox artifact read <name>                        the markdown, and its version
  devbox artifact new <name> [--plan]                starts one from the markdown on standard input
  devbox artifact edit <name> --old <text> --new <text> [--all]   replaces a passage
  devbox artifact edit <name>                        replaces passages: blocks on standard input, as
                                                <<<<<<< OLD … ======= … >>>>>>> NEW
  devbox artifact comments <name>                    what the user sent, each with its element
  devbox artifact resolve <name> <id> --note <text>  closes one, with a short reply
  devbox artifact image <name> <file>                stores a picture, and prints its markdown
`

// planShape is what a plan starts from. What does not fit is left out.
const planShape = `## Goal

## Approach

## Steps

- [ ] 

## Files touched

## Tests

## Risks

## Open questions
`

func docCLI(args []string) int {
	if len(args) == 0 || args[0] == "help" || args[0] == "--help" {
		fmt.Print(artifactHelp)
		return 0
	}
	do := args[0]
	f := flag.NewFlagSet("devbox artifact", flag.ContinueOnError)
	f.Usage = func() { fmt.Fprint(os.Stderr, artifactHelp) }
	var a artifactAsk
	plan := f.Bool("plan", false, "")
	f.StringVar(&a.Old, "old", "", "")
	f.StringVar(&a.New, "new", "", "")
	f.BoolVar(&a.All, "all", false, "")
	f.StringVar(&a.Note, "note", "", "")
	// Flags may stand after the names.
	var names []string
	for rest := args[1:]; len(rest) > 0; {
		if err := f.Parse(rest); err != nil {
			return 2
		}
		if rest = f.Args(); len(rest) > 0 {
			names = append(names, rest[0])
			rest = rest[1:]
		}
	}
	a.Session = os.Getenv("DEVREX_SESSION")
	if len(names) > 0 {
		a.Name = names[0]
	}
	if do != "list" && a.Name == "" {
		fmt.Fprint(os.Stderr, artifactHelp)
		return 2
	}
	stdin := func() string {
		if info, err := os.Stdin.Stat(); err != nil || info.Mode()&os.ModeCharDevice != 0 {
			return ""
		}
		data, _ := io.ReadAll(io.LimitReader(os.Stdin, 4<<20))
		return string(data)
	}
	switch do {
	case "new":
		a.Name = strings.Join(names, " ")
		a.Text = stdin()
		if *plan && strings.TrimSpace(a.Text) == "" {
			a.Text = planShape
		}
	case "edit":
		if a.Old == "" && a.New == "" {
			edits, err := editBlocks(stdin())
			if err != nil {
				return complain(err)
			}
			a.Edits = edits
		}
	case "resolve":
		if len(names) < 2 {
			fmt.Fprint(os.Stderr, artifactHelp)
			return 2
		}
		a.ID = names[1]
	case "image":
		if len(names) < 2 {
			fmt.Fprint(os.Stderr, artifactHelp)
			return 2
		}
		a.File, _ = filepath.Abs(names[1])
	}
	var got struct {
		Text string `json:"text"`
	}
	if err := asks("/artifact/"+do, a, &got); err != nil {
		return complain(err)
	}
	fmt.Print(got.Text)
	return 0
}

func editBlocks(text string) ([][2]string, error) {
	var out [][2]string
	for {
		_, rest, ok := strings.Cut(text, "<<<<<<< OLD\n")
		if !ok {
			break
		}
		old, rest, ok1 := strings.Cut(rest, "=======\n")
		now, rest, ok2 := strings.Cut(rest, ">>>>>>> NEW")
		if !ok1 || !ok2 {
			return nil, errors.New("a block has no end: <<<<<<< OLD, =======, >>>>>>> NEW, each on a line")
		}
		out = append(out, [2]string{strings.TrimSuffix(old, "\n"), strings.TrimSuffix(now, "\n")})
		text = rest
	}
	if len(out) == 0 {
		return nil, errors.New("there is nothing to replace: give --old and --new, or blocks on standard input")
	}
	return out, nil
}

const askHelp = `usage: devbox ask "<question>" "<answer>" "<answer>"… [--many]
Asks the user on DevRex and prints what they chose, or their own words. The first answer is the
one you recommend. Several questions: --and "<question>" "<answer>"…
`

func askCLI(args []string) int {
	var qs []devapi.Question
	fresh := true
	for i := 0; i < len(args); i++ {
		switch a := args[i]; {
		case a == "--help":
			fmt.Print(askHelp)
			return 0
		case a == "--and":
			fresh = true
		case a == "--many" && len(qs) > 0:
			qs[len(qs)-1].Many = true
		case fresh:
			qs = append(qs, devapi.Question{Text: a, Options: []devapi.Option{}})
			fresh = false
		default:
			label, note, _ := strings.Cut(a, " :: ")
			qs[len(qs)-1].Options = append(qs[len(qs)-1].Options, devapi.Option{Label: label, Note: note})
		}
	}
	if len(qs) == 0 {
		fmt.Fprint(os.Stderr, askHelp)
		return 2
	}
	id, err := session1()
	if err != nil {
		return complain(err)
	}
	var got struct {
		Answers [][]string `json:"answers"`
	}
	if err := asks("/sessions/"+id+"/ask", map[string]any{"questions": qs}, &got); err != nil {
		return complain(err)
	}
	for _, a := range got.Answers {
		fmt.Println(strings.Join(a, ", "))
	}
	return 0
}

func showCLI(args []string) int {
	id, err := session1()
	if err != nil {
		return complain(err)
	}
	if len(args) == 0 {
		fmt.Fprintln(os.Stderr, "usage: devbox show <picture or recording>…")
		return 2
	}
	var shots []map[string]any
	if args[0] == "--sweep" && len(args) == 2 { // what `qa shots` photographed, with what each is of
		if shots, err = swept(args[1]); err != nil {
			return complain(err)
		}
		args = nil
	}
	for _, a := range args {
		path, err := filepath.Abs(a)
		if err != nil {
			return complain(err)
		}
		shots = append(shots, map[string]any{"file": path})
	}
	var got struct {
		Text string `json:"text"`
	}
	if err := asks("/sessions/"+id+"/shots", map[string]any{"shots": shots}, &got); err != nil {
		return complain(err)
	}
	fmt.Print(got.Text)
	return 0
}

// swept are the pictures of a sweep's report.
func swept(report string) ([]map[string]any, error) {
	data, err := os.ReadFile(report)
	if err != nil {
		return nil, err
	}
	var all []struct {
		URL    string `json:"url"`
		Screen string `json:"screen"`
		Scheme string `json:"scheme"`
		Engine string `json:"engine"`
		Shot   string `json:"shot"`
	}
	if err := json.Unmarshal(data, &all); err != nil {
		return nil, err
	}
	var shots []map[string]any
	for _, one := range all {
		if one.Shot == "" {
			continue
		}
		u, err := url.Parse(one.URL)
		if err != nil {
			return nil, err
		}
		shots = append(shots, map[string]any{"file": one.Shot, "name": u.RequestURI(), "phone": one.Screen == "phone", "night": one.Scheme == "dark", "engine": one.Engine})
	}
	return shots, nil
}

const scheduleHelp = `usage:
  devbox schedule add "<what to do>" --at <HH:MM> [--repeat once|daily|weekdays|weekly] [--day <0-6, 0 is Sunday>] [--title <title>] [--repo <name>] [--agent cc|cx|oc]
  devbox schedule list
  devbox schedule remove <id>
Each run is a session of its own, on a new branch. It wakes devbox when it is asleep.
`

func scheduleCLI(args []string) int {
	if len(args) == 0 || args[0] == "--help" {
		fmt.Print(scheduleHelp)
		return 0
	}
	f := flag.NewFlagSet("devbox schedule", flag.ContinueOnError)
	f.Usage = func() { fmt.Fprint(os.Stderr, scheduleHelp) }
	at, repeat, day := f.String("at", "", ""), f.String("repeat", "once", ""), f.Int("day", -1, "")
	name, repo, agent := f.String("title", "", ""), f.String("repo", "", ""), f.String("agent", "", "")
	var words []string
	for rest := args[1:]; len(rest) > 0; {
		if err := f.Parse(rest); err != nil {
			return 2
		}
		if rest = f.Args(); len(rest) > 0 {
			words = append(words, rest[0])
			rest = rest[1:]
		}
	}
	v := map[string]any{"session": os.Getenv("DEVREX_SESSION")}
	switch args[0] {
	case "add":
		if len(words) == 0 || *at == "" {
			fmt.Fprint(os.Stderr, scheduleHelp)
			return 2
		}
		v["text"], v["at"], v["repeat"], v["title"], v["repo"], v["agent"] = strings.Join(words, " "), *at, *repeat, *name, *repo, *agent
		if *day >= 0 {
			v["day"] = *day
		}
	case "remove":
		if len(words) != 1 {
			fmt.Fprint(os.Stderr, scheduleHelp)
			return 2
		}
		v["id"] = words[0]
	case "list":
	default:
		fmt.Fprint(os.Stderr, scheduleHelp)
		return 2
	}
	var got struct {
		Text string `json:"text"`
	}
	if err := asks("/schedule/"+args[0], v, &got); err != nil {
		return complain(err)
	}
	fmt.Print(got.Text)
	return 0
}
