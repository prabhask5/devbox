package gateway

import (
	"crypto/sha256"
	"crypto/subtle"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"errors"
	"html"
	"io"
	"io/fs"
	"net"
	"net/http"
	"net/url"
	"path/filepath"
	"strconv"
	"strings"
	"sync"

	"golang.org/x/crypto/ssh"

	"github.com/prabhask5/devbox/internal/httpx"
)

// Pairing a phone (`devbox ssh keys pair`). The CLI, as root, writes pair.json in the config
// directory: the SHA-256 of a one-time token, the name the key gets, and when it expires. The
// gateway serves /__devbox/pair/<token>, a page where the phone pastes its public key; one key
// that the gateway's SSH server would accept is written to pair-received.json in the state
// directory, and the token is spent. The CLI, waiting, adds the key as `devbox ssh keys add`
// does. The gateway never writes authorized_keys: only root does.
const (
	pairFile         = "pair.json"
	pairReceivedFile = "pair-received.json"
	pairBodyLimit    = 16 << 10
)

// PairRequest is pair.json, as `devbox pair` writes it in the config directory.
type PairRequest struct {
	V           int         `json:"v"`
	TokenSHA256 string      `json:"tokenSha256"` // hex
	Name        string      `json:"name"`
	Expires     int64       `json:"expires"` // Unix ms
	Device      string      `json:"device"`  // "phone" (Rex on a phone or tablet) or "computer"
	Entries     []PairEntry `json:"entries"` // what the device adds once its key is in: the page shows each
}

// PairEntry is one server the paired device adds in the Rex app (or in ~/.ssh/config).
type PairEntry struct {
	Label string `json:"label"` // "The devbox", "This server"
	Host  string `json:"host"`
	Port  int    `json:"port"`
	User  string `json:"user"`
}

// PairReceived is pair-received.json in the state directory: the key a pairing link brought.
type PairReceived struct {
	V           int    `json:"v"`
	TokenSHA256 string `json:"tokenSha256"`
	Key         string `json:"key"` // "type base64", without comment or options
	Fingerprint string `json:"fingerprint"`
	At          int64  `json:"at"` // Unix ms
}

// refusal is what the page says when it refuses: a sentence for the phone's owner.
type refusal string

func (r refusal) Error() string { return string(r) }

// pairing serializes the check and the spending of a token.
var pairing sync.Mutex

// errPairInvalid is one answer for a token that is wrong, spent or expired, and for no
// pairing at all: which of them it is would tell a guesser something.
var errPairInvalid error = refusal("This pairing link is not valid: it is wrong, it was used, or it expired. Run devbox pair on the server for a new one.")

// pairToken checks token against pair.json, and returns the request it opens.
func (g *Gateway) pairToken(token string) (PairRequest, string, error) {
	var request PairRequest
	data, err := g.fs.ReadFile(filepath.Join(g.opt.ConfigDir, pairFile))
	if err != nil || json.Unmarshal(data, &request) != nil {
		return request, "", errPairInvalid
	}
	sum := sha256.Sum256([]byte(token))
	hash := hex.EncodeToString(sum[:])
	if len(token) < 32 || subtle.ConstantTimeCompare([]byte(hash), []byte(request.TokenSHA256)) != 1 {
		return request, "", errPairInvalid
	}
	if g.now().UnixMilli() >= request.Expires {
		return request, "", errPairInvalid
	}
	if data, err := g.fs.ReadFile(filepath.Join(g.opt.StateDir, pairReceivedFile)); err == nil {
		var received PairReceived
		if json.Unmarshal(data, &received) == nil && received.TokenSHA256 == hash {
			return request, "", errPairInvalid
		}
	} else if !errors.Is(err, fs.ErrNotExist) {
		return request, "", errPairInvalid
	}
	return request, hash, nil
}

// pairKey reads one public key line the gateway's SSH server would accept.
func pairKey(line string) (ssh.PublicKey, error) {
	line = strings.TrimSpace(line)
	if line == "" || strings.ContainsAny(line, "\r\n") {
		return nil, refusal("Paste one public key, on one line: the one Rex copies with Copy Public Key.")
	}
	if strings.HasPrefix(line, "SHA256:") || strings.HasPrefix(line, "MD5:") {
		return nil, refusal("That is a key's fingerprint, not the key: paste the public key itself.")
	}
	key, _, options, rest, err := ssh.ParseAuthorizedKey([]byte(line))
	switch {
	case err != nil || len(rest) > 0:
		return nil, refusal("That is not a public key: it starts with ssh-ed25519, ecdsa-sha2-nistp… or ssh-rsa.")
	case len(options) > 0:
		return nil, refusal("Paste the key without options in front of it.")
	case !strongKey(key):
		return nil, refusal("That kind of key is not accepted: ed25519, ECDSA, or RSA of at least 3072 bits.")
	}
	return key, nil
}

// servePair answers /__devbox/pair/<token>: the page on GET, the key on POST.
func (g *Gateway) servePair(w http.ResponseWriter, r *http.Request, token string) {
	asJSON := httpx.IsJSON(r)
	from := httpx.ClientAddress(r)
	// The token is in the address: no other site gets it as a referrer, and nothing keeps it.
	// (same-origin, not no-referrer: under no-referrer a browser sends the form with an Origin
	// of "null", which the same-origin check below cannot tell from another site's.)
	w.Header().Set("Cache-Control", "no-store")
	w.Header().Set("Referrer-Policy", "same-origin")
	w.Header().Set("X-Frame-Options", "DENY")
	w.Header().Set("Content-Security-Policy", "default-src 'none'; style-src 'unsafe-inline'; img-src data:; script-src '"+pairScriptHash+"'; form-action 'self'; frame-ancestors 'none'")
	answer := func(code int, page pairPage) {
		if asJSON {
			if page.Error != "" {
				writeJSON(w, code, map[string]string{"error": page.Error})
			} else {
				writeJSON(w, code, map[string]any{"ok": page.Done, "name": page.Name, "fingerprint": page.Fingerprint, "entries": page.Entries})
			}
			return
		}
		w.Header().Set("Content-Type", "text/html; charset=utf-8")
		w.WriteHeader(code)
		_, _ = io.WriteString(w, page.render())
	}
	if r.Method != http.MethodGet && r.Method != http.MethodPost {
		w.Header().Set("Allow", "GET, POST")
		answer(http.StatusMethodNotAllowed, pairPage{Error: "Open this link in a browser."})
		return
	}
	if !g.pairLimit.Allow(from, g.now()) {
		g.log.Warn("pair: too many attempts", "from", from)
		answer(http.StatusTooManyRequests, pairPage{Error: "Too many attempts, wait a minute."})
		return
	}
	pairing.Lock()
	defer pairing.Unlock()
	request, hash, err := g.pairToken(token)
	if err != nil {
		g.pairLimit.Failed(g.now())
		g.log.Warn("pair: refused a link that is not valid", "from", from, "method", r.Method)
		answer(http.StatusNotFound, pairPage{Error: strings.Replace(err.Error(), "Run devbox pair", "Run "+g.command()+" pair", 1)})
		return
	}
	page := pairPage{Name: request.Name, Device: request.Device, Entries: request.Entries}
	if r.Method == http.MethodGet {
		g.log.Info("pair: page opened", "name", request.Name, "from", from)
		answer(http.StatusOK, page)
		return
	}
	if !asJSON && !httpx.SameOrigin(r) {
		page.Error = "This form was sent from another site."
		answer(http.StatusForbidden, page)
		return
	}
	body, err := io.ReadAll(http.MaxBytesReader(w, r.Body, pairBodyLimit))
	if err != nil {
		page.Error = "That is too long for a public key."
		answer(http.StatusRequestEntityTooLarge, page)
		return
	}
	var form struct {
		Key string `json:"key"`
	}
	if asJSON {
		_ = json.Unmarshal(body, &form)
	} else {
		values, _ := url.ParseQuery(string(body))
		form.Key = values.Get("key")
	}
	key, err := pairKey(form.Key)
	if err != nil {
		g.pairLimit.Failed(g.now())
		g.log.Warn("pair: refused what was sent, which is not a key it accepts", "name", request.Name, "from", from)
		page.Error, page.Key = err.Error(), form.Key
		answer(http.StatusBadRequest, page)
		return
	}
	received := PairReceived{
		V: 1, TokenSHA256: hash, Key: strings.TrimSpace(string(ssh.MarshalAuthorizedKey(key))),
		Fingerprint: ssh.FingerprintSHA256(key), At: g.now().UnixMilli(),
	}
	data, _ := json.Marshal(received) //nolint:errchkjson // strings and numbers
	if err := g.fs.WriteFile(filepath.Join(g.opt.StateDir, pairReceivedFile), append(data, '\n'), 0o600); err != nil {
		g.log.Error("pair: the key could not be kept", "error", err)
		page.Error = "The key could not be kept on the server; see the gateway's log."
		answer(http.StatusInternalServerError, page)
		return
	}
	g.log.Info("pair: key received", "name", request.Name, "fingerprint", received.Fingerprint, "from", from)
	page.Done, page.Fingerprint = true, received.Fingerprint
	answer(http.StatusOK, page)
}

// pairPage is the page a device sees.
type pairPage struct {
	Name        string
	Device      string // "phone", "computer"
	Entries     []PairEntry
	Key         string // what was sent, shown again with its error
	Error       string
	Done        bool
	Fingerprint string
}

// favicon is the tab icon of devbox's own pages (the boot screen has the same in web/gateway-ui/index.html):
// a prompt on the boot screen's background, inline, so a sleeping VM is not asked for it.
const favicon = `<link rel="icon" type="image/svg+xml" href="data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 32 32'%3E%3Crect width='32' height='32' rx='7' fill='%230b0d10'/%3E%3Cpath d='M9 11l5 5-5 5M16 22h7' fill='none' stroke='%237cc4ff' stroke-width='2.6' stroke-linecap='round' stroke-linejoin='round'/%3E%3C/svg%3E">`

// pairScript makes each copy button copy its value. The page's Content-Security-Policy lets this
// script run, by its hash, and no other.
const pairScript = `document.querySelectorAll("button[data-copy]").forEach(function(b){b.addEventListener("click",function(){navigator.clipboard.writeText(b.getAttribute("data-copy")).then(function(){b.textContent="Copied"})})})`

var pairScriptHash = func() string {
	sum := sha256.Sum256([]byte(pairScript))
	return "sha256-" + base64.StdEncoding.EncodeToString(sum[:])
}()

func (p pairPage) render() string {
	var b strings.Builder
	b.WriteString(`<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><meta name="referrer" content="same-origin"><title>devbox: pair</title>` + favicon + `<style>` +
		`body{font:16px/1.5 -apple-system,system-ui,sans-serif;margin:0;padding:24px;background:#0b0d10;color:#e6e8eb}main{max-width:32rem;margin:0 auto}` +
		`h1{font-size:1.25rem;margin:0 0 12px}h2{font-size:1rem;margin:20px 0 6px}textarea{box-sizing:border-box;width:100%;min-height:8rem;font:14px ui-monospace,monospace;padding:8px;border-radius:8px;border:1px solid #3a3f46;background:#14171b;color:inherit}` +
		`button{margin-top:12px;font:inherit;padding:10px 16px;border:0;border-radius:8px;background:#e6e8eb;color:#0b0d10}.error{color:#ff8a80}code{word-break:break-all}` +
		`dl{display:grid;grid-template-columns:1fr auto;gap:6px 12px;align-items:center;margin:0}dt{color:#9aa0a6}dd{margin:0;font:15px ui-monospace,monospace;word-break:break-all}dl button{margin:0;padding:4px 10px;font-size:14px}` +
		`</style></head><body><main>`)
	switch {
	case p.Done:
		b.WriteString(`<h1>Key received</h1><p>The server lets it in as <b>` + html.EscapeString(p.Name) + `</b> (<code>` + html.EscapeString(p.Fingerprint) + `</code>).</p>`)
		if len(p.Entries) > 0 {
			b.WriteString(`<p>A host Rex has already needs nothing added. Otherwise, in Rex, add a host for each of these, with this key: paste the line as its <b>Server Address</b>.</p>`)
			for _, entry := range p.Entries {
				// What Rex's one field takes: without ssh:// it speaks its own protocol to the port.
				address := html.EscapeString("ssh://" + entry.User + "@" + net.JoinHostPort(entry.Host, strconv.Itoa(entry.Port)))
				b.WriteString(`<h2>` + html.EscapeString(entry.Label) + `</h2><dl><dd>` + address + `</dd><dd><button type="button" data-copy="` + address + `">Copy</button></dd></dl>`)
			}
			b.WriteString(`<script>` + pairScript + `</script>`)
		} else {
			b.WriteString(`<p>You can close this page and connect from Rex.</p>`)
		}
	case p.Name == "":
		b.WriteString(`<h1>Pairing</h1><p class="error">` + html.EscapeString(p.Error) + `</p>`)
	default:
		if p.Device == "computer" {
			b.WriteString(`<h1>Let this computer in</h1><p>Paste the computer's public key: a line of <code>ssh-add -L</code>, or <code>~/.ssh/id_ed25519.pub</code>. It is let in as <b>` + html.EscapeString(p.Name) + `</b>. This link works once.</p>`)
		} else {
			b.WriteString(`<h1>Let this device in</h1><p>In Rex: <b>Settings</b> → <b>Keys</b> → the key → <b>Copy Public Key</b>. Paste it here and send. It is let in as <b>` + html.EscapeString(p.Name) + `</b>. This link works once.</p>`)
		}
		if p.Error != "" {
			b.WriteString(`<p class="error">` + html.EscapeString(p.Error) + `</p>`)
		}
		b.WriteString(`<form method="post"><textarea name="key" autocapitalize="off" autocomplete="off" autocorrect="off" spellcheck="false" placeholder="ssh-ed25519 AAAA…" required>` + html.EscapeString(p.Key) + `</textarea><button type="submit">Send</button></form>`)
	}
	b.WriteString(`</main></body></html>` + "\n")
	return b.String()
}
