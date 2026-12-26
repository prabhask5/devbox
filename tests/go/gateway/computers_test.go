package gateway_test

import (
	"net"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"slices"
	"strings"
	"testing"
	"time"
)

// computer is one of the user's computers with nothing of devbox on it: a home of its own, the real
// OpenSSH, and a curl that reaches the harness for https://dev.example.com. On a Mac's, the programs
// the script asks about the Mac are stand-ins.
type computer struct {
	t    *testing.T
	home string
	env  []string
}

func newComputer(t *testing.T, h *harness, isMac bool) *computer {
	t.Helper()
	for _, tool := range []string{"ssh", "ssh-keygen", "curl"} {
		if _, err := exec.LookPath(tool); err != nil {
			t.Skipf("%s is not installed", tool)
		}
	}
	home, err := os.MkdirTemp("", "dbx")
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = os.RemoveAll(home) })
	ssh, _ := exec.LookPath("ssh")
	curl, _ := exec.LookPath("curl")
	host, port, _ := net.SplitHostPort(h.sshAddr)
	programs := map[string]string{
		// OpenSSH finds ~ in the system's list of users, not in $HOME.
		"ssh": `sed "s|~/|$HOME/|" "$HOME/.ssh/config" >"$HOME/config"
exec ` + ssh + ` -F "$HOME/config" -o HostName=` + host + ` -o Port=` + port + ` -o HostKeyAlias=devbox.example.com "$@"`,
		"curl": `for a; do shift; case $a in https://` + devHost + `/*) set -- "$@" "` + h.base + `/${a#https://*/}" ;; *) set -- "$@" "$a" ;; esac; done
exec ` + curl + ` -H "Host: ` + devHost + `" "$@"`,
		"hostname": "echo laptop.example.com",
	}
	if isMac {
		programs["uname"] = "echo Darwin"
		programs["scutil"] = "echo \"Sam's MacBook Pro\""
		programs["sw_vers"] = "echo 26.1"
		programs["xcodebuild"] = "echo Xcode 26.6; echo Build version 1"
	}
	for name, script := range programs {
		path := filepath.Join(home, "programs", name)
		if err := os.MkdirAll(filepath.Dir(path), 0o700); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(path, []byte("#!/bin/sh\n"+script+"\n"), 0o755); err != nil {
			t.Fatal(err)
		}
	}
	return &computer{t: t, home: home, env: append(os.Environ(), "HOME="+home, "PATH="+filepath.Join(home, "programs")+":"+os.Getenv("PATH"), "SSH_AUTH_SOCK=")}
}

func (c *computer) run(line string, env ...string) (string, error) {
	cmd := exec.Command("bash", "-c", line)
	cmd.Env = slices.Concat(c.env, env)
	out, err := cmd.CombinedOutput()
	return string(out), err
}

func (c *computer) read(name string) string {
	data, _ := os.ReadFile(filepath.Join(c.home, name))
	return string(data)
}

type settingsComputers struct {
	Computers []struct {
		ID, Name string
		Seen     int64
	}
	Mac *struct {
		Name, About       string
		Connected, Agents bool
	}
}

func withDevRex(t *testing.T, h *harness) (in requestOption, computers func() settingsComputers, line func() string) {
	t.Helper()
	h.writeFile(filepath.Join(h.configDir, "ssh-host.json"), readContract(t, "ssh-host.json"), 0o644)
	writeDev(h)
	in = h.signedIn()
	computers = func() (now settingsComputers) {
		h.get(devHost, "/api/v1/computers", in).json(t, &now)
		return now
	}
	line = func() string {
		var made struct{ Line string }
		eventually(t, "SSH to have its name", func() bool { return h.do("POST", devHost, "/api/v1/computers", "", in).code == 200 })
		h.do("POST", devHost, "/api/v1/computers", "", in).json(t, &made)
		if !regexp.MustCompile(`^bash <\(curl -fsS https://dev\.example\.com/api/v1/connect/[\w-]{40,}\)$`).MatchString(made.Line) {
			t.Fatalf("the line to paste: %q", made.Line)
		}
		return made.Line
	}
	return in, computers, line
}

func TestALineConnectsANewComputer(t *testing.T) {
	h := start(t)
	in, computers, line := withDevRex(t, h)
	c := newComputer(t, h, false)
	// What the user had written themselves stays, below devbox's entry.
	if err := os.MkdirAll(filepath.Join(c.home, ".ssh"), 0o700); err != nil {
		t.Fatal(err)
	}
	own := "Host github.com\n  User git\n"
	if err := os.WriteFile(filepath.Join(c.home, ".ssh/config"), []byte("# >>> devbox pair\nHost devbox\n  Port 2222\nMatch all\n# <<< devbox pair\n"+own), 0o600); err != nil {
		t.Fatal(err)
	}
	paste := line()
	out, err := c.run(paste)
	if err != nil || !strings.HasSuffix(out, "This computer can use it now: ssh devbox\n") {
		t.Fatalf("%v\n%s", err, out)
	}
	if config := c.read(".ssh/config"); !strings.HasSuffix(config, "\n# <<< devbox\n"+own) || strings.Count(config, "Host devbox") != 1 || strings.Contains(config, "2222") {
		t.Errorf("its ~/.ssh/config:\n%s", config)
	}
	if out, err := c.run("ssh devbox echo there"); out != "there\n" {
		t.Errorf("ssh devbox: %v %q", err, out)
	}
	now := computers()
	if len(now.Computers) == 0 || now.Computers[0].Name != "laptop.example.com" || now.Computers[0].Seen == 0 || now.Mac != nil {
		t.Fatalf("Settings: %+v", now)
	}

	// The line worked once.
	if out, err := c.run(paste); err == nil || !strings.Contains(out, "This line was used") {
		t.Errorf("a second time: %v\n%s", err, out)
	}
	// Another one on the same computer replaces the entry, and is the same computer.
	if out, err := c.run(line()); err != nil {
		t.Fatalf("again: %v\n%s", err, out)
	}
	if n := len(computers().Computers); strings.Count(c.read(".ssh/config"), "Host devbox") != 1 || n != len(now.Computers) {
		t.Errorf("connected twice: %d computers, and\n%s", n, c.read(".ssh/config"))
	}

	// Removed, it is out, with what it had open.
	held := exec.Command(filepath.Join(c.home, "programs/ssh"), "devbox", "sleep 60")
	held.Env = c.env
	if err := held.Start(); err != nil {
		t.Fatal(err)
	}
	ended := make(chan struct{})
	go func() { _ = held.Wait(); close(ended) }()
	time.Sleep(300 * time.Millisecond)
	h.do("DELETE", devHost, "/api/v1/computers/"+strings.ReplaceAll(now.Computers[0].ID, "/", "%2F"), "", in)
	select {
	case <-ended:
	case <-time.After(5 * time.Second):
		_ = held.Process.Kill()
		t.Error("what it had open goes on")
	}
	if out, err := c.run("ssh -o BatchMode=yes devbox true"); err == nil || !strings.Contains(out, "Permission denied") {
		t.Errorf("a removed computer: %v %s", err, out)
	}
	if n := len(computers().Computers); n != len(now.Computers)-1 {
		t.Errorf("%d computers are left", n)
	}
}

// A computer let in on the server is in the list, and can be removed from the page: the server's own
// list stays root's.
func TestAComputerLetInOnTheServerIsRemovedFromThePage(t *testing.T) {
	h := start(t)
	in, computers, _ := withDevRex(t, h)
	o := newOpenSSH(t, h)
	at := -1
	now := computers()
	for i, c := range now.Computers {
		if c.Name == "laptop" {
			at = i
		}
	}
	if at < 0 {
		t.Fatalf("Settings: %+v", now)
	}
	h.do("DELETE", devHost, "/api/v1/computers/"+strings.ReplaceAll(now.Computers[at].ID, "/", "%2F"), "", in)
	// The server's own commands see whose word is the last; nobody else does.
	if known := h.status().SSH.Computers; len(known) != 1 || known[0].Name != "laptop" || !known[0].Out {
		t.Errorf("this server is told: %+v", known)
	}
	if body := h.do("GET", codeHost, "/__devbox/status", "", in, func(r *http.Request) { r.Header.Set("X-Forwarded-For", "203.0.113.9") }).body; strings.Contains(body, "laptop") {
		t.Errorf("anyone is told: %s", body)
	}
	if _, stderr, code := o.run("", "ssh", "-o", "BatchMode=yes", "devbox", "true"); code == 0 || !strings.Contains(stderr, "Permission denied") {
		t.Errorf("it is still let in: %d %s", code, stderr)
	}
	if n := len(computers().Computers); n != len(now.Computers)-1 {
		t.Errorf("%d computers are left", n)
	}
}

func TestAMacIsOfferedToTheAgentsAndTakenBack(t *testing.T) {
	home, _ := services(t)
	// The devbox's own `mac bridge` prints what runs on the Mac.
	if err := os.WriteFile(filepath.Join(home, "bin/mac"), []byte("#!/bin/sh\necho 'echo \"bridge $1, $DEVBOX_MAC_YES\"'\n"), 0o755); err != nil {
		t.Fatal(err)
	}
	h := start(t)
	in, computers, line := withDevRex(t, h)
	c := newComputer(t, h, true)
	out, err := c.run(line(), "DEVBOX_ANSWER=yes")
	if err != nil || !strings.Contains(out, "bridge install, 1\n") {
		t.Fatalf("%v\n%s", err, out)
	}
	if mac := computers().Mac; mac == nil || mac.Name != "Sam's MacBook Pro" || mac.About != "macOS 26.1, Xcode 26.6" || !mac.Agents || mac.Connected {
		t.Fatalf("before its bridge runs: %+v", mac)
	}

	// As the bridge calls: a forward of the port the devbox looks for a Mac at.
	bridge := func() (over chan struct{}) {
		cmd := exec.Command(filepath.Join(c.home, "programs/ssh"), "-T", "-o", "BatchMode=yes", "-o", "ExitOnForwardFailure=yes", "-o", `SetEnv=DEVBOX_MAC="macOS 26.2, Xcode 26.7"`,
			"-R", "127.0.0.1:2299:127.0.0.1:9", "devbox", "sleep 60")
		cmd.Env = c.env
		if err := cmd.Start(); err != nil {
			t.Fatal(err)
		}
		over = make(chan struct{})
		go func() { _ = cmd.Wait(); close(over) }()
		t.Cleanup(func() { _ = cmd.Process.Kill(); <-over })
		return over
	}
	first := bridge()
	eventually(t, "the Mac to be connected", func() bool { mac := computers().Mac; return mac != nil && mac.Connected })
	eventually(t, "what the Mac has now", func() bool { return computers().Mac.About == "macOS 26.2, Xcode 26.7" })

	h.do("PATCH", devHost, "/api/v1/computers", `{"agents":false}`, in, jsonBody)
	select {
	case <-first:
	case <-time.After(5 * time.Second):
		t.Fatal("agents may not use it any more, and it is still there")
	}
	select {
	case <-bridge():
	case <-time.After(5 * time.Second):
		t.Fatal("it came back")
	}
	if mac := computers().Mac; mac == nil || mac.Agents || mac.Connected {
		t.Errorf("turned off: %+v", mac)
	}
	if out, err := c.run("ssh devbox echo there"); out != "there\n" {
		t.Errorf("the user's own ssh: %v %q", err, out)
	}
	h.do("PATCH", devHost, "/api/v1/computers", `{"agents":true}`, in, jsonBody)
	bridge()
	eventually(t, "the Mac again", func() bool { mac := computers().Mac; return mac != nil && mac.Connected })
	h.do("PATCH", devHost, "/api/v1/computers", `{"mac":null}`, in, jsonBody)
	eventually(t, "the Mac to be gone", func() bool { return computers().Mac == nil })
}
