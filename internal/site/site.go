// Package site serves the DevRex web app: the files built from web/devrex, embedded in the gateway.
//
// The app is one page for every address, which finds out by itself what to show. Nothing here
// reads or wakes the devbox, and nothing is behind a sign-in: the app holds no data, and what it
// shows of a devbox comes over the API.
package site

import (
	"bytes"
	"compress/gzip"
	"crypto/sha256"
	"embed"
	"encoding/base64"
	"fmt"
	"html"
	"image"
	"image/color"
	"image/png"
	"io/fs"
	"mime"
	"net/http"
	"path"
	"strings"
	"sync"
	"time"
)

//go:embed all:app.gen
var built embed.FS

// policy lets the page load only its own files and talk only to its own address. Styles may be
// inline because the app moves things by setting them. The one inline script, which paints the first
// frame, is let in by its hash ({first}). It stands in no other page.
const policy = "default-src 'none'; script-src 'self' {first}; style-src 'self' 'unsafe-inline'; font-src 'self'; " +
	"img-src 'self' data: blob:; connect-src 'self'; manifest-src 'self'; worker-src 'self'; " +
	"base-uri 'none'; form-action 'self'; frame-ancestors 'none'"

// Handler serves the app.
type Handler struct {
	files  fs.FS
	policy string
	mu     sync.Mutex
	small  map[string][]byte // the files that compress, compressed when first asked for
}

// New returns the handler of the embedded app.
func New() *Handler {
	files, err := fs.Sub(built, "app.gen")
	if err != nil {
		panic(err) // the directory is embedded above
	}
	page, err := fs.ReadFile(files, "index.html")
	if err != nil {
		panic(err) // as above
	}
	return &Handler{files: files, policy: strings.Replace(policy, "{first}", first(page), 1), small: map[string][]byte{}}
}

func (h *Handler) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	header := w.Header()
	header.Set("X-Content-Type-Options", "nosniff")
	header.Set("Referrer-Policy", "same-origin")
	if r.Method != http.MethodGet && r.Method != http.MethodHead {
		header.Set("Allow", "GET, HEAD")
		http.Error(w, "method not allowed", http.StatusMethodNotAllowed)
		return
	}
	name := strings.TrimPrefix(path.Clean("/"+r.URL.Path), "/")
	base := "/"
	if rest, ok := strings.CutPrefix(name, "demo"); ok && (rest == "" || rest[0] == '/') {
		base, name = "/demo/", strings.TrimPrefix(rest, "/")
	}
	if name == "favicon.ico" {
		name = "tab-day.png" // what a browser asks for by itself, on a page that names no icon
	}
	if size, ok := strings.CutPrefix(name, "launch/"); ok {
		launch(w, size)
		return
	}
	if info, err := fs.Stat(h.files, name); err != nil || info.IsDir() || name == "index.html" {
		if strings.HasPrefix(name, "assets/") {
			// A file of another release: the page that asks for it is older than this gateway.
			http.NotFound(w, r)
			return
		}
		name = "index.html"
	}
	switch {
	case name == "index.html":
		header.Set("Content-Security-Policy", h.policy)
		header.Set("Cache-Control", "no-cache")
	case strings.HasPrefix(name, "assets/"):
		header.Set("Cache-Control", "public, max-age=31536000, immutable")
	default:
		header.Set("Cache-Control", "no-cache")
	}
	kind := mime.TypeByExtension(path.Ext(name))
	switch path.Ext(name) { // which not every system's own list has
	case ".woff2":
		kind = "font/woff2"
	case ".webmanifest":
		kind = "application/manifest+json"
	}
	header.Set("Content-Type", kind)
	body, err := fs.ReadFile(h.files, name)
	if err != nil {
		http.Error(w, "not readable", http.StatusInternalServerError)
		return
	}
	switch name {
	case "index.html":
		body = at(base, body)
		if base != "/" {
			body = demo(body)
		}
	case "manifest.webmanifest":
		body = bytes.ReplaceAll(body, []byte(`: "/`), []byte(`: "`+base))
		if base != "/" {
			body = demo(body)
		}
	case "sw.js":
		// The demo's worker lives under /demo/, and its first page is /demo.
		if base != "/" {
			header.Set("Service-Worker-Allowed", "/demo")
		}
	}
	if compresses(name) {
		header.Set("Vary", "Accept-Encoding")
		if strings.Contains(r.Header.Get("Accept-Encoding"), "gzip") {
			header.Set("Content-Encoding", "gzip")
			body = h.compressed(base+name, body)
		}
	}
	http.ServeContent(w, r, "", time.Time{}, bytes.NewReader(body))
}

// at gives the page its files' addresses under base. The build leaves them relative ("./assets/…"),
// and the scripts and styles find each other beside themselves. So all the demo loads is under /demo,
// and that one path can be left open where a sign-in stands in front of the rest.
func at(base string, page []byte) []byte {
	return bytes.ReplaceAll(page, []byte(`="./`), []byte(`="`+base))
}

// demo names the page and the app it can be kept as, so that the two are told apart on a Home Screen.
func demo(page []byte) []byte {
	for _, name := range [][2]string{
		{"<title>DevRex</title>", "<title>DevRex demo</title>"},
		{`content="DevRex"`, `content="DevRex demo"`},
		{`name": "DevRex"`, `name": "DevRex demo"`},
	} {
		page = bytes.ReplaceAll(page, []byte(name[0]), []byte(name[1]))
	}
	return page
}

// launch draws what an iPhone shows from the tap on the icon until the page is there: the ground the
// opening begins on, in the size the page asked for ("1206x2622.png").
func launch(w http.ResponseWriter, size string) {
	var wide, high int
	if _, err := fmt.Sscanf(size, "%dx%d.png", &wide, &high); err != nil || wide < 1 || high < 1 || wide > 4096 || high > 4096 {
		http.Error(w, "no such size", http.StatusNotFound)
		return
	}
	ground := color.Palette{color.RGBA{R: 0x8f, G: 0xe8, B: 0xcf, A: 0xff}}
	w.Header().Set("Content-Type", "image/png")
	w.Header().Set("Cache-Control", "public, max-age=31536000, immutable")
	_ = png.Encode(w, image.NewPaletted(image.Rect(0, 0, wide, high), ground))
}

// slot is where the page learns which address its API is at, when that is not its own.
const slot = `<meta name="devrex-api" content=""`

// first names the page's inline script by its hash.
func first(page []byte) string {
	_, rest, _ := bytes.Cut(page, []byte("<script>"))
	script, _, _ := bytes.Cut(rest, []byte("</script>"))
	sum := sha256.Sum256(script)
	return "'sha256-" + base64.StdEncoding.EncodeToString(sum[:]) + "'"
}

// ServeAt answers a page load at another address (the editor's, while the editor can't show) with
// the app, which asks everything of the API at api ("https://dev.example.com").
func (h *Handler) ServeAt(w http.ResponseWriter, api string) {
	body, err := fs.ReadFile(h.files, "index.html")
	if err != nil {
		http.Error(w, "not readable", http.StatusInternalServerError)
		return
	}
	socket := "wss" + strings.TrimPrefix(api, "https")
	header := w.Header()
	header.Set("X-Content-Type-Options", "nosniff")
	header.Set("Referrer-Policy", "same-origin")
	header.Set("Content-Security-Policy", strings.Replace(h.policy, "connect-src 'self'", "connect-src 'self' "+api+" "+socket, 1))
	header.Set("Cache-Control", "no-store")
	header.Set("Content-Type", "text/html; charset=utf-8")
	_, _ = w.Write(bytes.Replace(at("/", body), []byte(slot), []byte(slot[:len(slot)-1]+html.EscapeString(api)+`"`), 1))
}

// Has says whether a path is a file the app's page needs where ServeAt puts it: one of the built
// files, which have names of their own content, or an icon, which the browser asks for at that address.
func (h *Handler) Has(name string) bool {
	name = strings.TrimPrefix(name, "/")
	if !strings.HasPrefix(name, "assets/") && path.Ext(name) != ".png" && path.Ext(name) != ".svg" {
		return false
	}
	info, err := fs.Stat(h.files, name)
	return err == nil && !info.IsDir()
}

// Script is the app's part in the editor's pages (web/devrex/src/editor.ts).
func (h *Handler) Script() []byte {
	body, _ := fs.ReadFile(h.files, "editor.js")
	return body
}

func compresses(name string) bool {
	switch path.Ext(name) {
	case ".html", ".js", ".css", ".svg", ".json", ".webmanifest":
		return true
	}
	return false
}

func (h *Handler) compressed(name string, body []byte) []byte {
	h.mu.Lock()
	defer h.mu.Unlock()
	if done, ok := h.small[name]; ok {
		return done
	}
	var out bytes.Buffer
	z, _ := gzip.NewWriterLevel(&out, gzip.BestCompression)
	_, _ = z.Write(body)
	_ = z.Close()
	h.small[name] = out.Bytes()
	return out.Bytes()
}
