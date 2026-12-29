package devapi

import (
	"bytes"
	"crypto/sha256"
	"encoding/base64"
	"net/http"
	"strings"
)

// tagMax is the largest answer that gets a tag; a larger one goes out as it comes.
const tagMax = 8 << 20

// Tagged gives every JSON answer to a GET a tag of its own content, and answers 304 to a client
// that has it: reading again what did not change costs nothing.
func Tagged(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Method != http.MethodGet || r.Header.Get("Upgrade") != "" {
			next.ServeHTTP(w, r)
			return
		}
		t := &tagger{ResponseWriter: w, code: http.StatusOK}
		next.ServeHTTP(t, r)
		if t.through {
			return
		}
		if t.code == http.StatusOK {
			sum := sha256.Sum256(t.body.Bytes())
			tag := `"` + base64.RawURLEncoding.EncodeToString(sum[:12]) + `"`
			w.Header().Set("ETag", tag)
			if strings.Contains(r.Header.Get("If-None-Match"), tag) {
				w.Header().Del("Content-Length")
				w.Header().Del("Content-Type")
				w.WriteHeader(http.StatusNotModified)
				return
			}
		}
		w.WriteHeader(t.code)
		_, _ = w.Write(t.body.Bytes())
	})
}

type tagger struct {
	http.ResponseWriter
	code    int
	wrote   bool
	through bool // it is not JSON, or too large: it goes out as it comes
	body    bytes.Buffer
}

func (t *tagger) Unwrap() http.ResponseWriter { return t.ResponseWriter }

// FlushError sends what goes out as it comes; what waits for its tag waits.
func (t *tagger) FlushError() error {
	if !t.through {
		return nil
	}
	return http.NewResponseController(t.ResponseWriter).Flush()
}

func (t *tagger) WriteHeader(code int) {
	if t.wrote {
		return
	}
	t.wrote, t.code = true, code
	if t.Header().Get("ETag") != "" || !strings.HasPrefix(t.Header().Get("Content-Type"), "application/json") {
		t.through = true
		t.ResponseWriter.WriteHeader(code)
	}
}

func (t *tagger) Write(p []byte) (int, error) {
	t.WriteHeader(http.StatusOK)
	if !t.through && t.body.Len()+len(p) > tagMax {
		t.through = true
		t.ResponseWriter.WriteHeader(t.code)
		if _, err := t.ResponseWriter.Write(t.body.Bytes()); err != nil {
			return 0, err
		}
		t.body.Reset()
	}
	if t.through {
		return t.ResponseWriter.Write(p)
	}
	return t.body.Write(p)
}
