package site_test

import (
	"compress/gzip"
	"encoding/json"
	"io"
	"net/http"
	"net/http/httptest"
	"regexp"
	"strings"
	"testing"

	"github.com/prabhask5/devbox/internal/site"
)

func ask(method, path string, header ...string) *httptest.ResponseRecorder {
	r := httptest.NewRequest(method, path, nil)
	for i := 0; i+1 < len(header); i += 2 {
		r.Header.Set(header[i], header[i+1])
	}
	w := httptest.NewRecorder()
	site.New().ServeHTTP(w, r)
	return w
}

var script = regexp.MustCompile(`src="(/assets/[^"]+\.js)"`)

func TestThePageLoadsItsOwnFilesAndNothingElse(t *testing.T) {
	index := ask("GET", "/sessions/any")
	policy := index.Header().Get("Content-Security-Policy")
	for _, want := range []string{"default-src 'none'", "script-src 'self'", "connect-src 'self'", "frame-src 'self'", "frame-ancestors 'self'"} {
		if !strings.Contains(policy, want) {
			t.Errorf("the policy lacks %q: %s", want, policy)
		}
	}
	if index.Header().Get("Cache-Control") != "no-cache" {
		t.Error("a browser would keep the page of an older release")
	}
	if strings.Contains(index.Body.String(), "https://") || strings.Contains(index.Body.String(), "<script>") {
		t.Errorf("the page asks elsewhere, or has a script of its own: %s", index.Body)
	}
	found := script.FindStringSubmatch(index.Body.String())
	if found == nil {
		t.Fatalf("no script in %s", index.Body)
	}
	file := ask("GET", found[1])
	if file.Code != 200 || !strings.Contains(file.Header().Get("Cache-Control"), "immutable") || !strings.HasPrefix(file.Header().Get("Content-Type"), "text/javascript") {
		t.Errorf("%d %v", file.Code, file.Header())
	}
}

func TestAFileOfAnotherReleaseIsMissingAndNotThePage(t *testing.T) {
	if w := ask("GET", "/assets/index-older.js"); w.Code != 404 {
		t.Errorf("%d", w.Code)
	}
}

func TestTextIsCompressedForWhoTakesIt(t *testing.T) {
	plain := ask("GET", "/")
	small := ask("GET", "/", "Accept-Encoding", "gzip, br")
	if small.Header().Get("Content-Encoding") != "gzip" || small.Header().Get("Vary") != "Accept-Encoding" {
		t.Fatalf("%v", small.Header())
	}
	z, err := gzip.NewReader(small.Body)
	if err != nil {
		t.Fatal(err)
	}
	body, err := io.ReadAll(z)
	if err != nil || string(body) != plain.Body.String() {
		t.Errorf("not the same page: %v", err)
	}
}

func TestOnlyReading(t *testing.T) {
	if w := ask("POST", "/"); w.Code != http.StatusMethodNotAllowed {
		t.Errorf("%d", w.Code)
	}
	if w := ask("GET", "/../../etc/passwd"); !strings.Contains(w.Body.String(), "<title>DevRex</title>") {
		t.Errorf("%d %.60s", w.Code, w.Body)
	}
}

func TestTheAppCanBeInstalled(t *testing.T) {
	index := ask("GET", "/").Body.String()
	// Behind a sign-in of its own, only a manifest asked for with cookies arrives.
	if !strings.Contains(index, `href="/manifest.webmanifest" crossorigin="use-credentials"`) {
		t.Errorf("the page has no manifest: %s", index)
	}
	for path, kind := range map[string]string{
		"/manifest.webmanifest": "application/manifest+json",
		"/icon.svg":             "image/svg+xml",
		"/apple-touch-icon.png": "image/png",
		"/icon-maskable.png":    "image/png",
		"/sw.js":                "text/javascript",
		"/files.json":           "application/json",
	} {
		w := ask("GET", path)
		if w.Code != 200 || !strings.HasPrefix(w.Header().Get("Content-Type"), kind) || w.Header().Get("Cache-Control") != "no-cache" {
			t.Errorf("%s: %d %v", path, w.Code, w.Header())
		}
	}
	// What a browser keeps is there, all of it, and the demo is not part of it.
	var kept struct {
		Files []string `json:"files"`
		Page  string   `json:"page"`
	}
	if err := json.Unmarshal(ask("GET", "/files.json").Body.Bytes(), &kept); err != nil || len(kept.Files) < 5 || kept.Page == "" {
		t.Fatalf("%v %+v", err, kept)
	}
	for _, name := range kept.Files {
		if ask("GET", name).Code != 200 || strings.Contains(name, "Demo") {
			t.Errorf("%s", name)
		}
	}
}
