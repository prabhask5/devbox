package gateway_test

import (
	"io/fs"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// The secrets of a host never leave their files. This drives every
// surface of the gateway that says something — each endpoint with and without a login, the
// boot screen, an SSH session, its log, the
// files it keeps — and looks for each secret in all of it.
func TestNoSecretOfTheHostReachesAnySurfaceOfTheGateway(t *testing.T) {
	h := start(t, stoppedVM(true))
	const sshHost, code = "devbox.example.com", "482913"
	var said strings.Builder
	note := func(what string, resp response) {
		said.WriteString("\n== " + what + "\n")
		for name, values := range resp.header {
			said.WriteString(name + ": " + strings.Join(values, ", ") + "\n")
		}
		said.WriteString(resp.body)
	}
	paths := []string{"/", "/__devbox/health", "/__devbox/status", "/__devbox/history", "/__devbox/nope", "/setup", "/api/v1/me", "/api/v1/settings", "/api/v1/devices", "/api/v1/computers", "/api/v1/push", "/api/v1/auth/passcode", "/api/v1/tokens", "/api/v1/auth/passkeys", "/api/v1/instance", "/api/v1/auth/link/FAKE"}
	ask := func(when string, who ...requestOption) {
		for _, host := range []string{codeHost, devHost, sshHost, "other.example.com"} {
			for _, path := range paths {
				for _, method := range []string{http.MethodGet, http.MethodPost} {
					options := append([]requestOption{page}, who...)
					body := ""
					if method == http.MethodPost {
						options, body = append(options, jsonBody), `{"passcode": "000000", "key": "ssh-ed25519 AAAA", "name": "x"}`
					}
					note(when+" "+method+" "+host+path, h.do(method, host, path, body, options...))
				}
			}
		}
	}
	ask("a stranger, asleep")
	user := h.signIn()
	if resp := h.do("PUT", devHost, "/api/v1/auth/passcode", `{"was":"`+owner+`","passcode":"`+code+`"}`, user.dev, jsonBody); resp.code != 200 {
		t.Fatalf("the passcode: %d %s", resp.code, resp.body)
	}
	h.press("wake")
	h.wakeDone()
	h.awake()
	ask("the user, awake", func(r *http.Request) {
		if r.Host == devHost {
			user.dev(r)
		} else {
			h.in(r)
		}
	})
	ask("a stranger, awake")
	// A computer whose key is in logs in over SSH and runs a command.
	client := h.mustSSH(h.pair())
	session, err := client.NewSession()
	if err != nil {
		t.Fatal(err)
	}
	out, _ := session.CombinedOutput("echo from the devbox")
	said.WriteString("\n== ssh\n" + string(out))
	_ = client.Close()
	h.shutdown()

	said.WriteString("\n== log\n" + h.logs.String())
	// What the gateway keeps, except its two private keys, which are secrets of their own
	// (0600, never read by anything but the gateway) and are looked for like the others.
	private := map[string]string{}
	err = filepath.WalkDir(h.stateDir, func(path string, entry fs.DirEntry, err error) error {
		if err != nil || entry.IsDir() {
			return err
		}
		data, err := os.ReadFile(path)
		if err != nil {
			return err
		}
		name := filepath.Base(path)
		if name == "host_ed25519_key" || name == "upstream_ed25519_key" {
			info, _ := entry.Info()
			if info.Mode().Perm() != 0o600 {
				t.Errorf("%s has mode %04o", name, info.Mode().Perm())
			}
			// The body of the key: the lines between the armour.
			lines := strings.Split(strings.TrimSpace(string(data)), "\n")
			private[name] = lines[1]
			return nil
		}
		if strings.HasPrefix(name, "gateway.db") {
			// It keeps the PIN as a hash, which stays in it, and of cookies and links only that too.
			if info, _ := entry.Info(); info.Mode().Perm()&0o077 != 0 {
				t.Errorf("%s has mode %04o", name, info.Mode().Perm())
			}
			for what, secret := range map[string]string{"the passcode": code, "a cookie": inOf(user.dev)} {
				if strings.Contains(string(data), secret) {
					t.Errorf("%s holds %s", name, what)
				}
			}
			return nil
		}
		said.WriteString("\n== " + path + "\n" + string(data))
		return nil
	})
	if err != nil {
		t.Fatal(err)
	}
	if len(private) != 2 {
		t.Fatalf("the gateway's private keys: %v", private)
	}

	all := said.String()
	if len(all) < 20_000 || !strings.Contains(all, "from the devbox") || !strings.Contains(all, "== the user, awake GET code.example.com/__devbox/status") {
		t.Fatalf("the surfaces were not driven: %d bytes", len(all))
	}
	secrets := map[string]string{
		"the passcode": code, "its hash": "$argon2id$", "the cookie at DevRex's address": inOf(user.dev), "the cookie at the editor's": strings.TrimPrefix(user.key, "devbox_in="),
		"the SSH host key": private["host_ed25519_key"], "the upstream SSH key": private["upstream_ed25519_key"],
	}
	for name, secret := range secrets {
		if secret == "" {
			t.Fatalf("%s is empty", name)
		}
		if at := strings.Index(all, secret); at >= 0 {
			from := strings.LastIndex(all[:at], "\n== ")
			t.Errorf("%s is in what the gateway said: %s …%s…", name, strings.SplitN(all[from+1:], "\n", 2)[0], all[max(0, at-60):min(len(all), at+60)])
		}
	}
}

// inOf is the cookie a request option signs in with.
func inOf(who requestOption) string {
	r, _ := http.NewRequest("GET", "/", http.NoBody)
	who(r)
	c, _ := r.Cookie("devbox_in")
	return c.Value
}
