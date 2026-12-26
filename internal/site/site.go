// Package site serves the DevRex web app: the files built from web/devrex, embedded in the gateway.
//
// The app is one page for every address, which finds out by itself what to show. Nothing here
// reads or wakes the devbox, and nothing is behind a sign-in: the app holds no data, and what it
// shows of a devbox comes over the API.
package site

import (
	"bytes"
	"compress/gzip"
	"embed"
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
// inline because the app moves things by setting them. The demo shows the phone in a window of its own,
// so the app may stand in a page of its own address and in no other.
const policy = "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; font-src 'self'; " +
	"img-src 'self' data: blob:; connect-src 'self'; manifest-src 'self'; worker-src 'self'; " +
	"base-uri 'none'; form-action 'self'; frame-src 'self'; frame-ancestors 'self'"

// Handler serves the app.
type Handler struct {
	files fs.FS
	mu    sync.Mutex
	small map[string][]byte // the files that compress, compressed when first asked for
}

// New returns the handler of the embedded app.
func New() *Handler {
	files, err := fs.Sub(built, "app.gen")
	if err != nil {
		panic(err) // the directory is embedded above
	}
	return &Handler{files: files, small: map[string][]byte{}}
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
		header.Set("Content-Security-Policy", policy)
		header.Set("Cache-Control", "no-cache")
	case strings.HasPrefix(name, "assets/"):
		header.Set("Cache-Control", "public, max-age=31536000, immutable")
	default:
		header.Set("Cache-Control", "no-cache")
	}
	kind := mime.TypeByExtension(path.Ext(name))
	if path.Ext(name) == ".woff2" {
		kind = "font/woff2"
	}
	header.Set("Content-Type", kind)
	body, err := fs.ReadFile(h.files, name)
	if err != nil {
		http.Error(w, "not readable", http.StatusInternalServerError)
		return
	}
	if compresses(name) {
		header.Set("Vary", "Accept-Encoding")
		if strings.Contains(r.Header.Get("Accept-Encoding"), "gzip") {
			header.Set("Content-Encoding", "gzip")
			body = h.compressed(name, body)
		}
	}
	http.ServeContent(w, r, "", time.Time{}, bytes.NewReader(body))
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
