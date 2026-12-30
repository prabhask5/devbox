// Package agents is what devrexd asks of Codex 0.180.0 and OpenCode 1.19.6 before there is a session:
// which models they have, and to sign in. Codex answers on its input and output, OpenCode as a server.
package agents

import (
	"bufio"
	"encoding/json"
	"flag"
	"fmt"
	"net/http"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"time"
)

// Codex is `codex app-server` and `codex login status`.
func Codex(args []string) int {
	home, _ := os.UserHomeDir()
	in := filepath.Join(home, ".codex", "auth.json")
	if strings.Join(args, " ") == "login status" {
		if _, err := os.Stat(in); err != nil {
			return 1
		}
		return 0
	}
	if slices.Contains(args, "--listen") || slices.Contains(args, "--remote") {
		return codexSession(args)
	}
	if len(args) != 1 || args[0] != "app-server" {
		return 2
	}
	say := func(v any) {
		data, _ := json.Marshal(v)
		fmt.Println(string(data))
	}
	lines := bufio.NewScanner(os.Stdin)
	for lines.Scan() {
		var m struct {
			ID     int    `json:"id"`
			Method string `json:"method"`
			Params struct {
				Type string `json:"type"`
				Key  string `json:"apiKey"`
			} `json:"params"`
		}
		_ = json.Unmarshal(lines.Bytes(), &m)
		answer := func(v any) { say(map[string]any{"id": m.ID, "result": v}) }
		switch m.Method {
		case "initialize":
			say(map[string]any{"method": "remoteControl/status/changed", "params": map[string]any{}})
			answer(map[string]any{"userAgent": "fake"})
		case "model/list":
			answer(map[string]any{"data": []map[string]any{
				{"model": "gpt-6.3-astra", "displayName": "GPT-6.3-Astra", "description": "Our strongest model.", "isDefault": true, "defaultReasoningEffort": "medium", "supportedReasoningEfforts": []map[string]string{{"reasoningEffort": "low"}, {"reasoningEffort": "medium"}, {"reasoningEffort": "xhigh"}}},
				{"model": "old", "displayName": "Old", "hidden": true},
			}})
		case "account/login/start":
			if m.Params.Type == "apiKey" {
				if m.Params.Key != "sk-FAKE" {
					say(map[string]any{"id": m.ID, "error": map[string]string{"message": "that key is not one of OpenAI's"}})
					continue
				}
				_ = os.WriteFile(in, []byte("{}"), 0o600)
				answer(map[string]any{"type": "apiKey"})
				continue
			}
			answer(map[string]any{"type": "chatgptDeviceCode", "loginId": "l", "verificationUrl": "https://auth.example.com/codex/device", "userCode": "ABCD-12345"})
			go func() {
				// The user types the code on the page: the test does, by this file.
				for {
					if _, err := os.Stat(filepath.Join(home, "typed-the-code")); err == nil {
						break
					}
					time.Sleep(20 * time.Millisecond)
				}
				_ = os.WriteFile(in, []byte("{}"), 0o600)
				say(map[string]any{"method": "account/login/completed", "params": map[string]any{"loginId": "l", "success": true}})
			}()
		}
	}
	return 0
}

// OpenCode is `opencode serve`.
func OpenCode(args []string) int {
	home, _ := os.UserHomeDir()
	auth := filepath.Join(home, ".local", "share", "opencode", "auth.json")
	if len(args) == 0 || args[0] != "serve" {
		return 2
	}
	f := flag.NewFlagSet("serve", flag.ContinueOnError)
	port, host := f.Int("port", 0, ""), f.String("hostname", "", "")
	if f.Parse(args[1:]) != nil {
		return 2
	}
	keep := func(id string, v any) {
		_ = os.MkdirAll(filepath.Dir(auth), 0o700)
		data, _ := json.Marshal(map[string]any{id: v})
		_ = os.WriteFile(auth, data, 0o600)
	}
	m := http.NewServeMux()
	say := func(v any) http.HandlerFunc {
		return func(w http.ResponseWriter, _ *http.Request) { _ = json.NewEncoder(w).Encode(v) }
	}
	m.HandleFunc("GET /global/health", say(map[string]bool{"healthy": true}))
	m.HandleFunc("GET /config", say(map[string]string{"model": "acme/big-2"}))
	m.HandleFunc("GET /config/providers", say(map[string]any{"providers": []map[string]any{{"id": "acme", "name": "Acme", "models": map[string]any{
		"small-1": map[string]any{"name": "Small 1"}, "big-2": map[string]any{"name": "Big 2", "variants": map[string]any{"high": map[string]any{}, "max": map[string]any{}}},
	}}}}))
	m.HandleFunc("GET /provider", say(map[string]any{"connected": []string{"acme"}, "all": []map[string]string{
		{"id": "zeta", "name": "Zeta"}, {"id": "acme", "name": "Acme"}, {"id": "anthropic", "name": "Anthropic"}, {"id": "github-copilot", "name": "GitHub Copilot"},
	}}))
	m.HandleFunc("GET /provider/auth", say(map[string]any{
		"acme": []map[string]any{{"type": "oauth", "label": "Acme (browser)"}, {"type": "oauth", "label": "Acme (headless)"}, {"type": "api", "label": "API key"}},
		"github-copilot": []map[string]any{{"type": "oauth", "label": "Login with GitHub Copilot", "prompts": []map[string]any{
			{"type": "select", "key": "deploymentType", "message": "Which GitHub?", "options": []map[string]string{{"label": "GitHub.com", "value": "github.com"}, {"label": "Enterprise", "value": "enterprise"}}},
			{"type": "text", "key": "enterpriseUrl", "message": "Its address", "when": map[string]string{"key": "deploymentType", "op": "eq", "value": "enterprise"}},
		}}},
	}))
	m.HandleFunc("PUT /auth/{id}", func(w http.ResponseWriter, r *http.Request) {
		var v map[string]any
		_ = json.NewDecoder(r.Body).Decode(&v)
		keep(r.PathValue("id"), v)
		fmt.Fprint(w, "true")
	})
	m.HandleFunc("POST /provider/{id}/oauth/authorize", func(w http.ResponseWriter, r *http.Request) {
		var v struct {
			Method int               `json:"method"`
			Inputs map[string]string `json:"inputs"`
		}
		_ = json.NewDecoder(r.Body).Decode(&v)
		if r.PathValue("id") == "acme" && v.Method == 1 {
			_ = json.NewEncoder(w).Encode(map[string]string{"url": "https://acme.example.com/oauth", "method": "code", "instructions": "Paste the code here"})
			return
		}
		_ = json.NewEncoder(w).Encode(map[string]string{"url": "https://" + v.Inputs["deploymentType"] + "/login/device", "method": "auto", "instructions": "Enter code: WXYZ-9876"})
	})
	m.HandleFunc("POST /provider/{id}/oauth/callback", func(w http.ResponseWriter, r *http.Request) {
		var v struct{ Code string }
		_ = json.NewDecoder(r.Body).Decode(&v)
		if r.PathValue("id") == "acme" && v.Code != "good" {
			http.Error(w, "that code is not right", http.StatusBadRequest)
			return
		}
		time.Sleep(100 * time.Millisecond)
		keep(r.PathValue("id"), map[string]string{"type": "oauth"})
		fmt.Fprint(w, "true")
	})
	want := os.Getenv("OPENCODE_SERVER_PASSWORD")
	server := &http.Server{Addr: fmt.Sprintf("%s:%d", *host, *port), ReadHeaderTimeout: time.Second, Handler: http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if _, given, _ := r.BasicAuth(); given != want || want == "" {
			http.Error(w, "who?", http.StatusUnauthorized)
			return
		}
		m.ServeHTTP(w, r)
	})}
	_ = server.ListenAndServe()
	return 1
}
