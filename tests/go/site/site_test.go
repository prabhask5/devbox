package site_test

import (
	"compress/gzip"
	"crypto/sha256"
	"encoding/base64"
	"encoding/json"
	"image/png"
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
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
	for _, want := range []string{"default-src 'none'", "script-src 'self'", "connect-src 'self'", "frame-ancestors 'none'"} {
		if !strings.Contains(policy, want) {
			t.Errorf("the policy lacks %q: %s", want, policy)
		}
	}
	if index.Header().Get("Cache-Control") != "no-cache" {
		t.Error("a browser would keep the page of an older release")
	}
	// One script is in the page itself, for the first frame, and the policy lets in that one by its hash.
	own := regexp.MustCompile(`(?s)<script>(.*?)</script>`).FindAllStringSubmatch(index.Body.String(), -1)
	if len(own) != 1 {
		t.Fatalf("the page has %d scripts of its own", len(own))
	}
	sum := sha256.Sum256([]byte(own[0][1]))
	if want := "script-src 'self' 'sha256-" + base64.StdEncoding.EncodeToString(sum[:]) + "'"; !strings.Contains(policy, want) {
		t.Errorf("the policy lacks %q: %s", want, policy)
	}
	if strings.Contains(index.Body.String(), "https://") {
		t.Errorf("the page asks elsewhere: %s", index.Body)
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
		"/manifest.webmanifest":    "application/manifest+json",
		"/tab-day.png":             "image/png",
		"/tab-night.png":           "image/png",
		"/favicon.ico":             "image/png",
		"/apple-touch-icon.png":    "image/png",
		"/icon-night-maskable.png": "image/png",
		"/sw.js":                   "text/javascript",
		"/files.json":              "application/json",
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

// Where a sign-in stands in front of DevRex, /demo alone is left open: everything the demo loads has
// to be under it.
func TestAllOfTheDemoIsUnderDemo(t *testing.T) {
	for _, path := range []string{"/demo", "/demo/", "/demo/sessions/s1"} {
		page := ask("GET", path).Body.String()
		named := regexp.MustCompile(`(?:src|href)="([^"]+)"`).FindAllStringSubmatch(page, -1)
		if len(named) < 5 {
			t.Fatalf("%s: %s", path, page)
		}
		for _, m := range named {
			if w := ask("GET", m[1]); !strings.HasPrefix(m[1], "/demo/") || w.Code != 200 || strings.HasPrefix(w.Header().Get("Content-Type"), "text/html") {
				t.Errorf("%s loads %s: %d %v", path, m[1], w.Code, w.Header())
			}
		}
	}
	if manifest := ask("GET", "/demo/manifest.webmanifest").Body.String(); strings.Contains(manifest, `: "/"`) || !strings.Contains(manifest, `"start_url": "/demo/"`) || !strings.Contains(manifest, `"/demo/icon-night-512.png"`) {
		t.Errorf("%s", manifest)
	}
	// On a Home Screen the demo is an app of its own.
	if page := ask("GET", "/demo").Body.String(); !strings.Contains(page, "<title>DevRex demo</title>") || !strings.Contains(page, `name="apple-mobile-web-app-title" content="DevRex demo"`) {
		t.Errorf("the demo has the app's name: %s", page)
	}
	if manifest := ask("GET", "/demo/manifest.webmanifest").Body.String(); !strings.Contains(manifest, `"name": "DevRex demo"`) {
		t.Errorf("%s", manifest)
	}
	if w := ask("GET", "/demo/sw.js"); w.Code != 200 || w.Header().Get("Service-Worker-Allowed") != "/demo" {
		t.Errorf("the demo cannot be kept: %d %v", w.Code, w.Header())
	}
	// The scripts and styles name their files beside themselves, never from the root.
	files, err := os.ReadDir("../../../internal/site/app.gen/assets")
	if err != nil {
		t.Fatal(err)
	}
	for _, file := range files {
		if ext := filepath.Ext(file.Name()); ext != ".js" && ext != ".css" {
			continue
		}
		body, err := os.ReadFile(filepath.Join("../../../internal/site/app.gen/assets", file.Name()))
		if err != nil {
			t.Fatal(err)
		}
		if found := regexp.MustCompile("[\"'`(]/assets/").Find(body); found != nil {
			t.Errorf("%s names a file from the root", file.Name())
		}
	}
	if w := ask("GET", "/demo/assets/index-older.js"); w.Code != 404 {
		t.Errorf("%d", w.Code)
	}
	if page := ask("GET", "/demolition").Body.String(); strings.Contains(page, "/demo/assets/") {
		t.Error("another page's files are the demo's")
	}
}

// An iPhone shows a picture between the tap on the icon and the page, and only one of its own size.
func TestTheLaunchPictureHasTheSizeAskedFor(t *testing.T) {
	for _, base := range []string{"", "/demo"} {
		w := ask("GET", base+"/launch/1206x2622.png")
		is, err := png.DecodeConfig(w.Body)
		if err != nil || w.Header().Get("Content-Type") != "image/png" || is.Width != 1206 || is.Height != 2622 {
			t.Errorf("%s: %d %v %+v", base, w.Code, err, is)
		}
	}
	for _, size := range []string{"0x0", "9000x9000", "x", "1206"} {
		if w := ask("GET", "/launch/"+size+".png"); w.Code != 404 {
			t.Errorf("%s: %d", size, w.Code)
		}
	}
}
