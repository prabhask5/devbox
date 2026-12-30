// Package claude is Claude Code as devrexd sees it, for tests without the real one: a program on
// a terminal that takes a pasted message, writes the transcript Claude Code 2.1.358 writes, runs
// the hooks it runs, and shows a question the way it is answered. A message is a script, as for
// tests/fakes/model. The same tests run with the real one in tests/container.
package claude

import (
	"bufio"
	"encoding/json"
	"flag"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strconv"
	"strings"
	"syscall"
	"time"
	"unsafe"
)

type program struct {
	script  *os.File
	path    string
	session string
	model   string
	hooks   map[string]string
	n       int
	keys    chan string
	dir     string
	before  bool     // a question is written down before it is answered
	late    bool     // the transcript is behind what it says
	lines   []byte   // what it is behind by
	early   bool     // what it says is behind the transcript
	words   []func() // by how much
}

// Main is its command line.
func Main(args []string) int {
	if len(args) > 1 && args[0] == "auth" && args[1] == "status" {
		home, _ := os.UserHomeDir()
		if _, err := os.Stat(filepath.Join(home, "signed-out")); err == nil {
			fmt.Println(`{"loggedIn":false}`)
			return 1
		}
		fmt.Println(`{"loggedIn":true,"subscriptionType":"max"}`)
		return 0
	}
	if len(args) > 1 && args[0] == "auth" && args[1] == "login" {
		return login()
	}
	if len(args) > 0 && args[0] == "-p" {
		return offers()
	}
	f := flag.NewFlagSet("claude", flag.ContinueOnError)
	_ = f.Bool("dangerously-skip-permissions", false, "")
	settings := f.String("settings", "", "")
	_ = f.String("mcp-config", "", "")
	model, _ := f.String("model", "opus", ""), f.String("effort", "", "")
	id, resume := f.String("session-id", "", ""), f.String("resume", "", "")
	if f.Parse(args) != nil {
		return 2
	}
	dir, _ := os.Getwd()
	home, _ := os.UserHomeDir()
	p := &program{session: *id, model: "claude-" + *model, hooks: map[string]string{}, keys: make(chan string, 64), dir: dir}
	source := "startup"
	if *resume != "" {
		p.session, source = *resume, "resume"
	}
	p.path = filepath.Join(home, ".claude", "projects", regexp.MustCompile(`[^A-Za-z0-9]`).ReplaceAllString(dir, "-"), p.session+".jsonl")
	_ = os.MkdirAll(filepath.Dir(p.path), 0o700)
	var s struct {
		Hooks map[string][]struct {
			Hooks []struct {
				Command string `json:"command"`
			} `json:"hooks"`
		} `json:"hooks"`
	}
	if data, err := os.ReadFile(*settings); err == nil {
		_ = json.Unmarshal(data, &s)
	}
	for name, h := range s.Hooks {
		p.hooks[name] = h[0].Hooks[0].Command
	}
	restore := raw()
	defer restore()
	go p.type1()
	p.prompt()
	p.hook("SessionStart", map[string]any{"source": source})
	if text := strings.Join(f.Args(), " "); text != "" {
		p.turn(text)
	}
	for text := range p.keys {
		if strings.HasPrefix(text, "\x00") {
			continue
		}
		if text == "/exit" {
			break
		}
		if name, ok := strings.CutPrefix(text, "/model "); ok {
			p.model = "claude-" + name
			fmt.Print("\r\nSet model to " + name + "\r\n")
			p.prompt()
			continue
		}
		if strings.HasPrefix(text, "/") {
			p.prompt()
			continue
		}
		p.turn(text)
	}
	p.hook("SessionEnd", map[string]any{"reason": "exit"})
	return 0
}

// login is `claude auth login`: the page's address, and a code from it on the next line.
func login() int {
	fmt.Print("Opening browser to sign in…\nIf the browser didn't open, visit:\nhttps://claude.example.com/oauth/authorize?code=true&FAKE\nPaste code here if prompted > ")
	line, _ := bufio.NewReader(os.Stdin).ReadString('\n')
	if strings.TrimSpace(line) != "FAKE#code" {
		fmt.Println("Couldn't log in: That code wasn't accepted. Sign in again to get a new code.")
		return 1
	}
	home, _ := os.UserHomeDir()
	_ = os.Remove(filepath.Join(home, "signed-out"))
	fmt.Println("Login successful.")
	return 0
}

// offers is what it says to its SDK's first question, before it asks any model.
func offers() int {
	line, _ := bufio.NewReader(os.Stdin).ReadString('\n')
	if !strings.Contains(line, `"subtype":"initialize"`) {
		return 2
	}
	// The real one has its own file in its hands meanwhile, and writes what it read of it.
	home, _ := os.UserHomeDir()
	if _, err := os.Stat(filepath.Join(home, "slow-offers")); err == nil {
		had, _ := os.ReadFile(filepath.Join(home, ".claude.json"))
		_ = os.WriteFile(filepath.Join(home, "slow-offers"), []byte("asked"), 0o600)
		time.Sleep(700 * time.Millisecond)
		_ = os.WriteFile(filepath.Join(home, ".claude.json"), append(had, []byte("{}")[min(len(had), 2):]...), 0o600)
	}
	efforts := []string{"low", "medium", "high", "xhigh", "max"}
	one := func(value, resolved, name, about string, efforts []string) map[string]any {
		return map[string]any{"value": value, "resolvedModel": resolved, "displayName": name, "description": about, "supportedEffortLevels": efforts}
	}
	data, _ := json.Marshal(map[string]any{"type": "control_response", "response": map[string]any{"subtype": "success", "request_id": "1", "response": map[string]any{"models": []any{
		one("default", "claude-opus-5-6", "Default (recommended)", "Use the default model (currently Opus 5.6) · $4/$20 per Mtok", efforts),
		one("opus", "claude-opus-5-6", "Opus", "Opus 5.6 · For complex work and everyday tasks · $4/$20 per Mtok", efforts),
		one("sonnet", "claude-sonnet-5-6", "Sonnet", "Sonnet 5.6 · Most efficient for simpler tasks · $2/$10 per Mtok", efforts),
		one("haiku", "claude-haiku-5-5", "Haiku", "Haiku 5.5 · Fastest for quick answers", nil),
	}}}})
	fmt.Println(string(data))
	return 0
}

func raw() func() {
	var was, now syscall.Termios
	fd := os.Stdin.Fd()
	if _, _, e := syscall.Syscall(syscall.SYS_IOCTL, fd, syscall.TCGETS, uintptr(unsafe.Pointer(&was))); e != 0 {
		return func() {}
	}
	now = was
	now.Lflag &^= syscall.ICANON | syscall.ECHO | syscall.ISIG
	now.Iflag &^= syscall.ICRNL
	_, _, _ = syscall.Syscall(syscall.SYS_IOCTL, fd, syscall.TCSETS, uintptr(unsafe.Pointer(&now)))
	return func() {
		_, _, _ = syscall.Syscall(syscall.SYS_IOCTL, fd, syscall.TCSETS, uintptr(unsafe.Pointer(&was)))
	}
}

// type1 reads the terminal: a line is a message, and a key by itself is a key.
func (p *program) type1() {
	in := bufio.NewReader(os.Stdin)
	line := ""
	for {
		r, _, err := in.ReadRune()
		if err != nil {
			close(p.keys)
			return
		}
		switch {
		case r == 0x1b:
			if in.Buffered() == 0 {
				p.keys <- "\x00esc"
				continue
			}
			seq := ""
			for {
				c, _, _ := in.ReadRune()
				seq += string(c)
				if c >= '@' && c <= '~' && c != '[' {
					break
				}
			}
			switch seq {
			case "[200~":
				text := ""
				for !strings.HasSuffix(text, "\x1b[201~") {
					c, _, _ := in.ReadRune()
					text += string(c)
				}
				line += strings.TrimSuffix(text, "\x1b[201~")
				fmt.Print(strings.ReplaceAll(line, "\n", "\r\n"))
			case "[B":
				p.keys <- "\x00down"
			}
		case r == '\r':
			if line == "" {
				p.keys <- "\x00enter"
				continue
			}
			p.keys <- line
			line = ""
		case r == '\t':
			p.keys <- "\x00tab"
		case r >= '1' && r <= '9' && line == "" && in.Buffered() == 0:
			p.keys <- "\x00" + string(r)
		default:
			text := string(r)
			for in.Buffered() > 0 {
				c, _, _ := in.ReadRune()
				text += string(c)
			}
			p.keys <- "\x00text " + text
		}
	}
}

const rule = "────────────────────────────────────────────────────────────"

func (p *program) prompt() {
	fmt.Print("\r\n" + rule + "\r\n❯ \r\n" + rule + "\r\n  ⏵⏵ bypass permissions on\r\n")
}

func (p *program) hook(name string, v map[string]any) {
	command := p.hooks[name]
	if command == "" {
		return
	}
	v["hook_event_name"], v["session_id"], v["transcript_path"], v["cwd"] = name, p.session, p.path, p.dir
	data, _ := json.Marshal(v)
	cmd := exec.Command("sh", "-c", command)
	cmd.Stdin = strings.NewReader(string(data))
	_ = cmd.Run()
}

func (p *program) uuid() string {
	p.n++
	return fmt.Sprintf("%08x-0000-4000-9000-%012x", time.Now().UnixNano()&0xffffffff, p.n)
}

func (p *program) write(v map[string]any) {
	if p.script == nil {
		p.script, _ = os.OpenFile(p.path, os.O_CREATE|os.O_APPEND|os.O_WRONLY, 0o600)
	}
	v["uuid"], v["timestamp"], v["sessionId"], v["isSidechain"] = p.uuid(), time.Now().UTC().Format("2006-01-02T15:04:05.000Z"), p.session, false
	data, _ := json.Marshal(v)
	p.lines = append(append(p.lines, data...), '\n')
	if !p.late {
		p.flush()
	}
}

func (p *program) flush() {
	_, _ = p.script.Write(p.lines)
	p.lines = nil
}

func (p *program) assistant(part map[string]any) {
	p.write(map[string]any{"type": "assistant", "message": map[string]any{"role": "assistant", "model": p.model, "content": []any{part}, "usage": map[string]int{"input_tokens": 100, "output_tokens": 10}}})
}

func (p *program) result(id, text string, bad bool, extra any) {
	p.write(map[string]any{"type": "user", "message": map[string]any{"role": "user", "content": []any{map[string]any{"type": "tool_result", "tool_use_id": id, "content": text, "is_error": bad}}}, "toolUseResult": extra})
}

// stopped reports whether Esc was pressed within d.
func (p *program) stopped(d time.Duration, held *[]string) bool {
	end := time.After(d)
	for {
		select {
		case k := <-p.keys:
			if k == "\x00esc" {
				return true
			}
			if !strings.HasPrefix(k, "\x00") {
				*held = append(*held, k)
			}
		case <-end:
			return false
		}
	}
}

func (p *program) turn(text string) {
	shown := text
	if strings.Contains(text, "\n") {
		shown = "\n\n<pasted_content id=\"1a2b\">\n" + text + "\n</pasted_content id=\"1a2b\">\n"
	}
	p.write(map[string]any{"type": "user", "message": map[string]any{"role": "user", "content": shown}, "origin": map[string]string{"kind": "human"}})
	p.hook("UserPromptSubmit", map[string]any{"prompt": text})
	slow := time.Duration(0)
	var held []string
	halt := func() {
		p.write(map[string]any{"type": "user", "message": map[string]any{"role": "user", "content": []any{map[string]string{"type": "text", "text": "[Request interrupted by user]"}}}})
		p.hook("Interrupt", map[string]any{})
		p.prompt()
	}
	last := ""
	for line := range strings.Lines(text) {
		do, with, _ := strings.Cut(strings.TrimSpace(line), " ")
		p.n++
		id := "toolu_" + strconv.Itoa(p.n) + strconv.FormatInt(time.Now().UnixNano()%1e6, 10)
		use := func(name string, input map[string]any) {
			p.assistant(map[string]any{"type": "tool_use", "id": id, "name": name, "input": input})
		}
		switch do {
		case "before":
			p.before = true
		case "late":
			p.late = true
		case "early":
			p.early = true
		case "slow":
			ms, _ := strconv.Atoi(with)
			slow = time.Duration(ms) * time.Millisecond
		case "say":
			message := p.uuid()
			said := ""
			for _, w := range strings.SplitAfter(with, " ") {
				if slow > 0 && p.stopped(slow, &held) {
					halt()
					return
				}
				said += w
				show := func(final bool) func() {
					return func() {
						p.hook("MessageDisplay", map[string]any{"message_id": message, "delta": w, "final": final})
					}
				}(said == with)
				if p.early {
					p.words = append(p.words, show)
				} else if slow > 0 || p.late {
					show()
				}
			}
			p.assistant(map[string]any{"type": "text", "text": with})
			fmt.Print("\r\n● " + with + "\r\n")
			last = with
		case "run":
			use("Bash", map[string]any{"command": with, "description": "Run it"})
			fmt.Print("\r\n● Bash(" + with + ")\r\n")
			cmd := exec.Command("bash", "-c", with)
			cmd.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
			var out strings.Builder
			cmd.Stdout, cmd.Stderr = &out, &out
			_ = cmd.Start()
			done := make(chan error, 1)
			go func() { done <- cmd.Wait() }()
			var err error
			for over := false; !over; {
				select {
				case err = <-done:
					over = true
				case k := <-p.keys:
					if k == "\x00esc" {
						_ = syscall.Kill(-cmd.Process.Pid, syscall.SIGKILL)
						p.result(id, "The user doesn't want to proceed with this tool use.", true, "Error: rejected")
						halt()
						return
					}
					if !strings.HasPrefix(k, "\x00") {
						held = append(held, k)
					}
				}
			}
			p.result(id, out.String(), err != nil, map[string]any{"stdout": strings.TrimRight(out.String(), "\n"), "stderr": "", "interrupted": false})
			p.hook("PostToolUse", map[string]any{"tool_name": "Bash"})
		case "write":
			path, body, _ := strings.Cut(with, " ")
			if !filepath.IsAbs(path) {
				path = filepath.Join(p.dir, path)
			}
			use("Write", map[string]any{"file_path": path, "content": body + "\n"})
			_ = os.MkdirAll(filepath.Dir(path), 0o700)
			_ = os.WriteFile(path, []byte(body+"\n"), 0o600)
			p.result(id, "File created", false, map[string]any{"type": "create", "filePath": path, "structuredPatch": []any{}})
		case "edit":
			w := strings.SplitN(with, " ", 3)
			path := filepath.Join(p.dir, w[0])
			use("Edit", map[string]any{"file_path": path, "old_string": w[1], "new_string": w[2]})
			data, _ := os.ReadFile(path)
			_ = os.WriteFile(path, []byte(strings.Replace(string(data), w[1], w[2], 1)), 0o600)
			p.result(id, "Updated", false, map[string]any{"filePath": path, "structuredPatch": []any{map[string]any{"lines": []string{"-" + w[1], "+" + w[2]}}}})
		case "ask":
			answers, ok := p.ask(id, with, use)
			if !ok {
				halt()
				return
			}
			p.result(id, "Your questions have been answered", false, map[string]any{"answers": answers})
		case "fail", "limit":
			said, kind := "API Error: 400 the model failed", "unknown"
			if do == "limit" {
				said, kind = "You've hit your session limit · resets 3pm", "rate_limit"
			}
			p.write(map[string]any{"type": "assistant", "isApiErrorMessage": true, "message": map[string]any{"role": "assistant", "model": "<synthetic>", "content": []any{map[string]string{"type": "text", "text": said}}}})
			p.hook("StopFailure", map[string]any{"error": kind, "last_assistant_message": said})
			p.prompt()
			return
		}
	}
	if p.late {
		p.late = false
		p.flush()
	}
	for _, show := range p.words {
		show()
	}
	p.early, p.words = false, nil
	p.hook("Stop", map[string]any{"last_assistant_message": last, "background_tasks": []any{}})
	p.prompt()
	for _, h := range held {
		p.turn(h)
	}
}

func (p *program) ask(id, with string, use func(string, map[string]any)) (map[string]string, bool) {
	type question struct {
		text    string
		options []string
		many    bool
	}
	var all []question
	var input []any
	for _, one := range strings.Split(with, " ;; ") {
		one, many := strings.CutPrefix(one, "many ")
		parts := strings.Split(one, " | ")
		all = append(all, question{parts[0], parts[1:], many})
		var options []any
		for _, o := range parts[1:] {
			options = append(options, map[string]string{"label": o, "description": "About " + o})
		}
		input = append(input, map[string]any{"question": parts[0], "header": "Choice", "options": options, "multiSelect": many})
	}
	// Its hook says what it asks. It is written down only when it was answered, as the real one does
	// (2.1.358), or at once, as those before it did.
	asks := map[string]any{"questions": input}
	p.hook("PreToolUse", map[string]any{"tool_name": "AskUserQuestion", "tool_use_id": id, "tool_input": asks})
	if p.before {
		use("AskUserQuestion", asks)
	} else {
		defer use("AskUserQuestion", asks)
	}
	answers := map[string]string{}
	next := func() (string, bool) {
		k, open := <-p.keys
		return strings.TrimPrefix(k, "\x00"), open && k != "\x00esc"
	}
	for _, q := range all {
		fmt.Print("\x1b[2J\r\n" + rule + "\r\n  Ask\r\n\r\n  " + q.text + "\r\n")
		for i, o := range append(q.options, "Type something else") {
			fmt.Printf("  %d. %s\r\n", i+1, o)
		}
		fmt.Print("  enter to select · esc to cancel\r\n")
		var chosen []string
		own, down, typing := "", 0, false
		for over := false; !over; {
			k, ok := next()
			if !ok {
				return nil, false
			}
			n, err := strconv.Atoi(k)
			switch {
			case err == nil && !typing && n <= len(q.options):
				chosen = append(chosen, q.options[n-1])
				over = !q.many
			case err == nil && !typing:
				typing = true
			case strings.HasPrefix(k, "text "):
				own = strings.TrimPrefix(k, "text ")
			case k == "down":
				down++
			case k == "tab":
				down = len(q.options) + 1
			case k == "enter" && (!q.many || down == len(q.options)+1):
				over = true
			}
		}
		if own != "" {
			chosen = append(chosen, own)
		}
		answers[q.text] = strings.Join(chosen, ", ")
	}
	if len(all) > 1 {
		fmt.Print("\x1b[2J\r\n" + rule + "\r\n  ❯ 1. Submit answers\r\n    2. Cancel\r\n  esc to cancel\r\n")
		if k, ok := next(); !ok || k != "enter" {
			return nil, false
		}
	}
	return answers, true
}
