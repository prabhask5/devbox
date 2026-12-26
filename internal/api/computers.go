package api

import (
	"cmp"
	"context"
	_ "embed" // the script a new computer runs
	"encoding/json"
	"io"
	"maps"
	"net/http"
	"slices"
	"strings"
	"time"

	"golang.org/x/crypto/ssh"

	"github.com/prabhask5/devbox/internal/devapi"
	"github.com/prabhask5/devbox/internal/httpx"
)

// The computers that may `ssh devbox`. Settings gives a line to paste on a new one: it fetches a
// script from connect/<key> and runs it, which makes a key, sends its public half back to the same
// address, and writes what ssh needs. The key is the way in; it works once, for ten minutes.
// Computers let in on the server (`devbox ssh keys`) are here too, and can be removed here.

// SSH is the gateway's own SSH server, as the API needs it.
type SSH interface {
	// Way is where a computer reaches devbox: the user, the host's public name, and the host key it
	// pins. ok is false while SSH has no name.
	Way() (user, host, key string, ok bool)
	// Keys are the computers let in on the server, by the fingerprint of their keys.
	Keys() []Computer
	// Used is when a key last logged in, in Unix ms.
	Used(fingerprint string) int64
	// Recheck ends the connections of every computer that is not let in any more, and a Mac's when
	// agents may not use it.
	Recheck()
	// Mac is the connected Mac: its key, and what it says it has ("macOS 26, Xcode 26.6").
	Mac() (fingerprint, about string)
}

// Computer is one that may `ssh devbox`.
type Computer struct {
	Fingerprint string
	Name        string
	Mac         bool // it is a Mac whose Simulator agents were offered
	Agents      bool // and may use now
	About       string
	Out         bool // removed here, though the server's own list has it
}

const connectFor = 10 * time.Minute

//go:embed connect.sh
var connectScript string

//go:embed login.sh
var loginScript string

// readComputers fills what the SSH server asks at every login.
func (a *API) readComputers(ctx context.Context) error {
	rows, err := a.db.QueryContext(ctx, `SELECT fingerprint, name, mac, agents, about, out FROM computers`)
	if err != nil {
		return err
	}
	defer rows.Close() //nolint:errcheck // read to its end
	all := map[string]Computer{}
	for rows.Next() {
		var c Computer
		if err := rows.Scan(&c.Fingerprint, &c.Name, &c.Mac, &c.Agents, &c.About, &c.Out); err != nil {
			return err
		}
		all[c.Fingerprint] = c
	}
	if err := rows.Err(); err != nil {
		return err
	}
	a.mu.Lock()
	a.computers = all
	a.mu.Unlock()
	return nil
}

// Computer is what is known here of the computer with a key. ok is false for one that is not known
// here: the server's own list decides about it.
func (a *API) Computer(fingerprint string) (c Computer, ok bool) {
	a.mu.Lock()
	defer a.mu.Unlock()
	c, ok = a.computers[fingerprint]
	return c, ok
}

// Computers are all that are known here, by name.
func (a *API) Computers() []Computer {
	a.mu.Lock()
	defer a.mu.Unlock()
	all := slices.Collect(maps.Values(a.computers))
	slices.SortFunc(all, func(x, y Computer) int {
		return cmp.Or(strings.Compare(x.Name, y.Name), strings.Compare(x.Fingerprint, y.Fingerprint))
	})
	return all
}

// changed tells everybody that the computers changed, the SSH server first.
func (a *API) computersChanged(ctx context.Context) error {
	if err := a.readComputers(ctx); err != nil {
		return err
	}
	if a.o.SSH != nil {
		a.o.SSH.Recheck()
	}
	a.Say("computer", nil)
	return nil
}

func (a *API) getComputers(w http.ResponseWriter, _ *http.Request, _ *visitor) {
	type one struct {
		ID   string `json:"id"`
		Name string `json:"name"`
		Seen int64  `json:"seen"`
	}
	type mac struct {
		Name      string `json:"name"`
		Connected bool   `json:"connected"`
		About     string `json:"about"`
		Agents    bool   `json:"agents"`
	}
	out := struct {
		Computers []one `json:"computers"`
		Mac       *mac  `json:"mac,omitempty"`
	}{Computers: []one{}}
	a.mu.Lock()
	known := make(map[string]Computer, len(a.computers))
	for k, c := range a.computers {
		known[k] = c
	}
	a.mu.Unlock()
	if a.o.SSH != nil {
		for _, c := range a.o.SSH.Keys() {
			if _, had := known[c.Fingerprint]; !had {
				known[c.Fingerprint] = c
			}
		}
		now, about := a.o.SSH.Mac()
		for _, c := range known {
			// Of several Macs, the one that is there.
			if c.Out || !c.Mac && c.Fingerprint != now || out.Mac != nil && c.Fingerprint != now {
				continue
			}
			out.Mac = &mac{Name: c.Name, Connected: c.Fingerprint == now, About: c.About, Agents: c.Agents}
			if out.Mac.Connected && about != "" {
				out.Mac.About = about
			}
		}
		for _, c := range known {
			if !c.Out {
				out.Computers = append(out.Computers, one{ID: c.Fingerprint, Name: c.Name, Seen: a.o.SSH.Used(c.Fingerprint)})
			}
		}
	}
	slices.SortFunc(out.Computers, func(x, y one) int {
		return cmp.Or(cmp.Compare(y.Seen, x.Seen), strings.Compare(x.Name, y.Name), strings.Compare(x.ID, y.ID))
	})
	devapi.Write(w, http.StatusOK, out)
}

// addComputer makes the line to paste.
func (a *API) addComputer(w http.ResponseWriter, r *http.Request, _ *visitor) {
	if a.o.SSH == nil {
		devapi.Refuse(w, http.StatusConflict, devapi.CodeRefused, "SSH is off on this server.")
		return
	}
	if _, _, _, ok := a.o.SSH.Way(); !ok {
		devapi.Refuse(w, http.StatusConflict, devapi.CodeRefused, "SSH has no public name yet. On the server, devbox up asks for it.")
		return
	}
	key := token()
	a.mu.Lock()
	a.connects[digest(key)] = a.now().Add(connectFor)
	a.mu.Unlock()
	devapi.Write(w, http.StatusOK, map[string]string{
		"line": "bash <(curl -fsS https://" + httpx.RequestHost(r) + devapi.Version + "/connect/" + key + ")",
	})
}

// changeMac turns the agents' use of the Mac on or off, or forgets the Mac (it may still
// `ssh devbox`).
func (a *API) changeMac(w http.ResponseWriter, r *http.Request, _ *visitor) {
	body, ok := read[map[string]json.RawMessage](w, r)
	if !ok {
		return
	}
	query, args := `UPDATE computers SET mac = 0, agents = 0 WHERE mac = 1`, []any(nil)
	if raw, agents := body["agents"]; agents {
		var on bool
		if json.Unmarshal(raw, &on) != nil {
			devapi.Refuse(w, http.StatusBadRequest, devapi.CodeWrong, "There is no such setting.")
			return
		}
		query, args = `UPDATE computers SET agents = ? WHERE mac = 1`, []any{on}
	} else if raw, mac := body["mac"]; !mac || string(raw) != "null" {
		devapi.Refuse(w, http.StatusBadRequest, devapi.CodeWrong, "There is no such setting.")
		return
	}
	if _, err := a.db.ExecContext(r.Context(), query, args...); err != nil {
		a.failed(w, r, err)
		return
	}
	if err := a.computersChanged(r.Context()); err != nil {
		a.failed(w, r, err)
		return
	}
	devapi.Write(w, http.StatusOK, struct{}{})
}

// dropComputer lets a computer in no more, and ends what it has open.
func (a *API) dropComputer(w http.ResponseWriter, r *http.Request, _ *visitor) {
	id := r.PathValue("id")
	name := ""
	if c, ok := a.Computer(id); ok {
		name = c.Name
	}
	query := `DELETE FROM computers WHERE fingerprint = ?1`
	if a.o.SSH != nil {
		for _, c := range a.o.SSH.Keys() {
			// The server's own list is root's: that it is out is kept here.
			if c.Fingerprint == id {
				query, name = `INSERT INTO computers (fingerprint, name, made, out) VALUES (?1, ?2, ?3, 1)
					ON CONFLICT (fingerprint) DO UPDATE SET out = 1, mac = 0, agents = 0`, cmp.Or(name, c.Name)
			}
		}
	}
	args := []any{id}
	if strings.HasPrefix(query, "INSERT") {
		args = append(args, name, a.now().UnixMilli())
	}
	if _, err := a.db.ExecContext(r.Context(), query, args...); err != nil {
		a.failed(w, r, err)
		return
	}
	if err := a.computersChanged(r.Context()); err != nil {
		a.failed(w, r, err)
		return
	}
	devapi.Write(w, http.StatusOK, struct{}{})
}

// connectable says whether a line's key still holds, and takes it when it is to be used up.
func (a *API) connectable(key string, use bool) bool {
	hash := digest(key)
	a.mu.Lock()
	defer a.mu.Unlock()
	until, ok := a.connects[hash]
	if !ok || a.now().After(until) {
		delete(a.connects, hash)
		return false
	}
	if use {
		delete(a.connects, hash)
	}
	return true
}

const connectOver = "This line was used, or is older than ten minutes. Settings, Your Mac in DevRex has a new one."

// connect gives a new computer its script.
func (a *API) connect(w http.ResponseWriter, r *http.Request) {
	key := r.PathValue("key")
	page := "https://" + httpx.RequestHost(r)
	w.Header().Set("Content-Type", "text/plain; charset=utf-8")
	w.Header().Set("Cache-Control", "no-store")
	if !a.connectable(key, false) {
		// It is run, whatever it is: so it says why, and changes nothing.
		_, _ = io.WriteString(w, "echo '"+connectOver+"' >&2; exit 1\n")
		return
	}
	_, _ = strings.NewReplacer(
		"@AT@", page+devapi.Version+"/connect/"+key, "@PAGE@", page, "@LOGIN@", loginScript,
	).WriteString(w, connectScript)
}

// letIn takes a new computer's key.
func (a *API) letIn(w http.ResponseWriter, r *http.Request) {
	say := func(status int, text string) {
		w.Header().Set("Content-Type", "text/plain; charset=utf-8")
		w.WriteHeader(status)
		_, _ = io.WriteString(w, text)
	}
	r.Body = http.MaxBytesReader(w, r.Body, 16<<10)
	if r.ParseForm() != nil {
		say(http.StatusBadRequest, "devbox did not understand that.")
		return
	}
	public, _, _, rest, err := ssh.ParseAuthorizedKey([]byte(r.PostForm.Get("key")))
	if err != nil || len(rest) > 0 || public.Type() != ssh.KeyAlgoED25519 {
		say(http.StatusBadRequest, "That is not a key devbox takes.")
		return
	}
	var user, host, hostKey string
	if ok := a.o.SSH != nil; ok {
		user, host, hostKey, ok = a.o.SSH.Way()
		if !ok {
			say(http.StatusConflict, "SSH has no public name yet. On the server, devbox up asks for it.")
			return
		}
	}
	if !a.connectable(r.PathValue("key"), true) {
		say(http.StatusGone, connectOver)
		return
	}
	name := line(r.PostForm.Get("name"), 60)
	if name == "" {
		name = "A computer"
	}
	mac := r.PostForm.Get("mac") == "yes" && r.PostForm.Get("agents") == "yes"
	if _, err := a.db.ExecContext(r.Context(), `INSERT INTO computers (fingerprint, name, mac, agents, about, made) VALUES (?1, ?2, ?3, ?3, ?4, ?5)
		ON CONFLICT (fingerprint) DO UPDATE SET name = ?2, mac = ?3, agents = ?3, about = ?4, out = 0`,
		ssh.FingerprintSHA256(public), name, mac, line(r.PostForm.Get("about"), 80), a.now().UnixMilli()); err != nil {
		a.log.Error("a computer was not let in", "error", err)
		say(http.StatusInternalServerError, "Something went wrong on the server. Its log says what.")
		return
	}
	if err := a.computersChanged(r.Context()); err != nil {
		a.log.Error("the computers were not read", "error", err)
	}
	a.log.Info("a computer may ssh devbox", "name", name)
	a.Notify(Notice{Kind: NoticeSystem, Title: name + " was connected", Body: "It may ssh devbox now. If that was not you, remove it in Settings.", Path: "/settings/mac", Tag: "computer"})
	say(http.StatusOK, "user "+user+"\nhost "+host+"\nkey "+hostKey+"\n")
}

// line is a text of somebody else's as one line of so many characters.
func line(s string, most int) string {
	s = strings.Join(strings.FieldsFunc(s, func(r rune) bool { return r < ' ' || r == 0x7f }), " ")
	s = strings.TrimSpace(s)
	if runes := []rune(s); len(runes) > most {
		s = string(runes[:most])
	}
	return s
}
