package api

import (
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"net/http"
	"regexp"

	"github.com/prabhask5/devbox/internal/devapi"
)

// The settings the gateway keeps, with what they are until somebody changes them. Those of the
// agents and their connections are devrexd's.
var defaults = map[string]string{
	"notify": `{"needs":"now","system":"now","power":"now"}`,
	"start":  `{"agent":"last"}`,
	// What a new session of each agent starts with; "" is what the agent takes by itself.
	"models":  `{"cc":"","cx":"","oc":""}`,
	"efforts": `{"cc":"","cx":"","oc":""}`,
	"keys":    `["esc","tab","ctrl","←","↑","↓","→","/"]`,
	"look":    `"system"`,
	// The user's time zone, as the last page said it: an agent's schedules are in it.
	"zone": `""`,
}

// zoneWas is where the zone was kept with a setting that is gone. It counts until a page says one.
const zoneWas = `SELECT json_quote(json_extract(v, '$.zone')) FROM settings WHERE key = 'quiet' AND json_extract(v, '$.zone') <> ''`

// filled is a setting as it was kept, with the fields it did not have yet as they are until
// somebody changes them.
func filled(key, text string) string {
	var is, kept map[string]json.RawMessage
	if json.Unmarshal([]byte(defaults[key]), &is) != nil || json.Unmarshal([]byte(text), &kept) != nil {
		return text // not one with fields
	}
	for name, v := range is {
		if _, ok := kept[name]; !ok {
			kept[name] = v
		}
	}
	all, err := json.Marshal(kept)
	if err != nil {
		return text
	}
	return string(all)
}

// setting reads one of the settings into v.
func (a *API) setting(ctx context.Context, key string, v any) error {
	text := defaults[key]
	err := a.db.QueryRowContext(ctx, `SELECT v FROM settings WHERE key = ?`, key).Scan(&text)
	if key == "zone" && errors.Is(err, sql.ErrNoRows) {
		err = a.db.QueryRowContext(ctx, zoneWas).Scan(&text)
	}
	if err != nil && !errors.Is(err, sql.ErrNoRows) {
		return err
	}
	return json.Unmarshal([]byte(filled(key, text)), v)
}

func (a *API) getSettings(w http.ResponseWriter, r *http.Request, _ *visitor) {
	all := map[string]json.RawMessage{}
	for key, text := range defaults {
		all[key] = json.RawMessage(text)
	}
	rows, err := a.db.QueryContext(r.Context(), `SELECT key, v FROM settings`)
	if err != nil {
		a.failed(w, r, err)
		return
	}
	defer rows.Close() //nolint:errcheck // read to its end below
	for rows.Next() {
		var key, text string
		if err := rows.Scan(&key, &text); err != nil {
			a.failed(w, r, err)
			return
		}
		if _, ok := defaults[key]; ok {
			all[key] = json.RawMessage(filled(key, text))
		}
	}
	if err := rows.Err(); err != nil {
		a.failed(w, r, err)
		return
	}
	var zone string
	if err := a.setting(r.Context(), "zone", &zone); err != nil {
		a.failed(w, r, err)
		return
	}
	all["zone"], _ = json.Marshal(zone)
	code, err := a.passcode(r.Context())
	if err != nil {
		a.failed(w, r, err)
		return
	}
	all["passcode"], _ = json.Marshal(code.hash != "")
	all["digits"], _ = json.Marshal(code.digits)
	all["version"], _ = json.Marshal(a.o.Version)
	devapi.Write(w, http.StatusOK, all)
}

func (a *API) setSettings(w http.ResponseWriter, r *http.Request, _ *visitor) {
	body, ok := read[map[string]json.RawMessage](w, r)
	if !ok {
		return
	}
	for key, value := range body {
		if !fits(key, value) {
			devapi.Refuse(w, http.StatusBadRequest, devapi.CodeWrong, "There is no such setting.")
			return
		}
	}
	for key, value := range body {
		if _, err := a.db.ExecContext(r.Context(), `INSERT INTO settings (key, v) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET v = ?2`, key, string(value)); err != nil {
			a.failed(w, r, err)
			return
		}
	}
	a.Say("settings", nil)
	devapi.Write(w, http.StatusOK, struct{}{})
}

// words are the ones a setting can be, where it is one of a few.
var words = map[string]*regexp.Regexp{
	"notify": regexp.MustCompile(`^(now|batched|off)$`),
	"start":  regexp.MustCompile(`^(last|cc|cx|oc)$`),
	"look":   regexp.MustCompile(`^(system|night|day)$`),
}

// fits says whether a value is of the same kind as the setting's own: an object with the same
// fields, a list of words, a word.
func fits(key string, value json.RawMessage) bool {
	var is, given any
	if json.Unmarshal([]byte(defaults[key]), &is) != nil || json.Unmarshal(value, &given) != nil {
		return false
	}
	switch is := is.(type) {
	case map[string]any:
		m, ok := given.(map[string]any)
		if !ok || len(m) != len(is) {
			return false
		}
		for k, v := range is {
			switch v.(type) {
			case bool:
				if _, ok := m[k].(bool); !ok {
					return false
				}
			default:
				if s, ok := m[k].(string); !ok || len(s) > 200 || !known(key, s) {
					return false
				}
			}
		}
		return true
	case []any:
		list, ok := given.([]any)
		if !ok || len(list) > 12 {
			return false
		}
		for _, v := range list {
			if s, ok := v.(string); !ok || len(s) > 40 {
				return false
			}
		}
		return true
	default:
		s, ok := given.(string)
		return ok && known(key, s)
	}
}

func known(key, word string) bool {
	if key == "zone" {
		return zoneOf(word) != nil
	}
	re := words[key]
	return re == nil || re.MatchString(word)
}
