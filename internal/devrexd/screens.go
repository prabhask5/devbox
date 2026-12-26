package devrexd

import (
	"cmp"
	"context"
	"encoding/json"
	"fmt"
	"image"
	_ "image/jpeg" // pictures an agent took
	_ "image/png"  // as above
	"net/http"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"strings"

	"github.com/prabhask5/devbox/internal/devapi"
)

// shot is a picture of a screen, as it is kept.
type shot struct {
	ID     string `json:"id"`
	Name   string `json:"name"`
	File   string `json:"file"`
	Phone  bool   `json:"phone"`
	Night  bool   `json:"night"`
	Engine string `json:"engine"`
	Before string `json:"before,omitempty"` // the file of how it was, when it looks different now
	Taken  int64  `json:"taken"`
}

func (s shot) key() string { return fmt.Sprintf("%s|%v|%v|%s", s.Name, s.Phone, s.Night, s.Engine) }

var shotFile = regexp.MustCompile(`^[0-9a-f-]{36}\.(png|jpe?g|webp|gif|webm|mp4)$`)

func (d *Daemon) shotDir(session string) string { return filepath.Join(d.o.Data, "screens", session) }

func shotURL(session, file string) string {
	return devapi.Version + "/shots/" + session + "/" + file
}

// shotsOf are the newest picture of every screen of a session, and when they were taken.
func (d *Daemon) shotsOf(ctx context.Context, session string) (devapi.Shots, error) {
	out := devapi.Shots{List: []devapi.Shot{}}
	rows, err := d.db.QueryContext(ctx, `SELECT body FROM screens WHERE session = ? ORDER BY taken, rowid`, session)
	if err != nil {
		return out, err
	}
	defer rows.Close() //nolint:errcheck // read to its end
	newest, order := map[string]shot{}, []string{}
	for rows.Next() {
		var data string
		var s shot
		if err := rows.Scan(&data); err != nil {
			return out, err
		}
		if !decode(data, &s) {
			continue
		}
		if _, had := newest[s.key()]; !had {
			order = append(order, s.key())
		}
		newest[s.key()] = s
		out.Taken = max(out.Taken, s.Taken)
	}
	if err := rows.Err(); err != nil {
		return out, err
	}
	notes := map[string][]devapi.ShotNote{}
	spots, err := d.db.QueryContext(ctx, `SELECT id, shot, x, y, text, sent FROM spots WHERE session = ? ORDER BY rowid`, session)
	if err != nil {
		return out, err
	}
	defer spots.Close() //nolint:errcheck // as above
	for spots.Next() {
		var n devapi.ShotNote
		var of string
		if err := spots.Scan(&n.ID, &of, &n.X, &n.Y, &n.Text, &n.Sent); err != nil {
			return out, err
		}
		notes[of] = append(notes[of], n)
	}
	for _, k := range order {
		s := newest[k]
		one := devapi.Shot{ID: s.ID, Name: s.Name, Src: shotURL(session, s.File), Phone: s.Phone, Night: s.Night, Engine: s.Engine, Notes: notes[s.ID]}
		if s.Before != "" {
			one.Before = shotURL(session, s.Before)
		}
		if one.Notes == nil {
			one.Notes = []devapi.ShotNote{}
		}
		out.List = append(out.List, one)
	}
	return out, spots.Err()
}

func (d *Daemon) shots(w http.ResponseWriter, r *http.Request) error {
	out, err := d.shotsOf(r.Context(), r.PathValue("id"))
	if err != nil {
		return err
	}
	return ok(w, out)
}

func (d *Daemon) shotPicture(w http.ResponseWriter, r *http.Request) error {
	id, name := r.PathValue("id"), r.PathValue("name")
	if !shotFile.MatchString(name) || filepath.Base(id) != id || strings.HasPrefix(id, ".") {
		return gone("The picture")
	}
	return serveFile(w, r, filepath.Join(d.shotDir(id), name), "The picture")
}

// takeShots asks the session's agent for new pictures of every screen it changed.
func (d *Daemon) takeShots(w http.ResponseWriter, r *http.Request) error {
	return d.say2(w, r, func(s *session) error {
		return s.tells(r.Context(), message{id: newID(), text: "Take new pictures of every screen you changed.\n\n<devbox>\nUse `qa shots`, as the skill `qa-web` says: phone and computer, day and night, Chromium and WebKit.\n</devbox>"}, nil)
	})
}

// addShots keeps pictures an agent took: a list of files with what each shows.
func (d *Daemon) addShots(w http.ResponseWriter, r *http.Request) error {
	s, err := d.session(r.PathValue("id"))
	if err != nil {
		return err
	}
	var a struct {
		Shots []struct {
			File   string `json:"file"`
			Name   string `json:"name"`
			Phone  *bool  `json:"phone"`
			Night  bool   `json:"night"`
			Engine string `json:"engine"`
		} `json:"shots"`
	}
	if err := body(r, &a); err != nil {
		return err
	}
	id := s.now().ID
	was, err := d.shotsOf(r.Context(), id)
	if err != nil {
		return err
	}
	if err := os.MkdirAll(d.shotDir(id), 0o700); err != nil {
		return err
	}
	changed := 0
	var first []devapi.Shot
	for _, one := range a.Shots {
		ext := strings.ToLower(filepath.Ext(one.File))
		n := shot{ID: newID(), Name: cmp.Or(one.Name, strings.TrimSuffix(filepath.Base(one.File), filepath.Ext(one.File))), Night: one.Night, Engine: one.Engine, Taken: d.now()}
		n.File = n.ID + ext
		if !shotFile.MatchString(n.File) {
			return wrong(filepath.Base(one.File) + " is not a picture or a recording.")
		}
		data, err := os.ReadFile(one.File)
		if err != nil {
			return wrong(filepath.Base(one.File) + " cannot be read.")
		}
		to := filepath.Join(d.shotDir(id), n.File)
		if err := os.WriteFile(to, data, 0o600); err != nil {
			return err
		}
		if one.Phone != nil {
			n.Phone = *one.Phone
		} else {
			n.Phone = narrow(to)
		}
		if i := slices.IndexFunc(was.List, func(o devapi.Shot) bool {
			return (shot{Name: o.Name, Phone: o.Phone, Night: o.Night, Engine: o.Engine}).key() == n.key()
		}); i >= 0 {
			old := filepath.Base(was.List[i].Src)
			if differ(filepath.Join(d.shotDir(id), old), to) {
				n.Before = old
				changed++
			} else {
				// It looks as it did: what it was compared with stays.
				n.Before = filepath.Base(cmp.Or(was.List[i].Before, ""))
				if n.Before == "." {
					n.Before = ""
				}
			}
		} else {
			changed++
		}
		row, _ := json.Marshal(n)
		if _, err := d.db.ExecContext(r.Context(), `INSERT INTO screens (id, session, screen, taken, body) VALUES (?, ?, ?, ?, ?)`, n.ID, id, n.Name, n.Taken, string(row)); err != nil {
			return err
		}
		if len(first) < 4 {
			shown := devapi.Shot{ID: n.ID, Name: n.Name, Src: shotURL(id, n.File), Phone: n.Phone, Night: n.Night, Engine: n.Engine, Notes: []devapi.ShotNote{}}
			if n.Before != "" {
				shown.Before = shotURL(id, n.Before)
			}
			first = append(first, shown)
		}
	}
	if len(a.Shots) == 0 {
		return wrong("There is no picture.")
	}
	s.chat.put(devapi.Item{ID: "shots-" + newID()[:8], K: "shots", Count: len(a.Shots), Changed: changed, First: first})
	d.shotsChanged(r.Context(), s, changed)
	return ok(w, map[string]string{"text": fmt.Sprintf("%d pictures are on Screens, %d of them new or different.\n", len(a.Shots), changed)})
}

func (d *Daemon) shotsChanged(ctx context.Context, s *session, changed int) {
	now, err := d.shotsOf(ctx, s.now().ID)
	if err != nil {
		return
	}
	s.chat.meta(map[string]any{"shots": &devapi.ShotsNow{Count: len(now.List), Changed: changed, First: now.List[:min(4, len(now.List))]}})
	d.say("screens", map[string]any{"id": s.now().ID, "count": len(now.List), "changed": changed})
}

func narrow(file string) bool {
	f, err := os.Open(file) //nolint:gosec // devrexd's own copy
	if err != nil {
		return false
	}
	defer f.Close() //nolint:errcheck // only read
	c, _, err := image.DecodeConfig(f)
	return err == nil && c.Width < c.Height && c.Width <= 1320
}

// differ says whether two pictures look different: more than a trace of their points do.
func differ(a, b string) bool {
	x, errA := picture(a)
	y, errB := picture(b)
	if errA != nil || errB != nil {
		return true
	}
	if x.Bounds().Size() != y.Bounds().Size() {
		return true
	}
	size := x.Bounds().Size()
	off, most := 0, size.X*size.Y/5000
	for j := range size.Y {
		for i := range size.X {
			r1, g1, b1, _ := x.At(x.Bounds().Min.X+i, x.Bounds().Min.Y+j).RGBA()
			r2, g2, b2, _ := y.At(y.Bounds().Min.X+i, y.Bounds().Min.Y+j).RGBA()
			if far(r1, r2) || far(g1, g2) || far(b1, b2) {
				if off++; off > most {
					return true
				}
			}
		}
	}
	return false
}

func far(a, b uint32) bool { return max(a, b)-min(a, b) > 12<<8 }

func picture(file string) (image.Image, error) {
	f, err := os.Open(file) //nolint:gosec // devrexd's own copy
	if err != nil {
		return nil, err
	}
	defer f.Close() //nolint:errcheck // only read
	m, _, err := image.Decode(f)
	return m, err
}

func (d *Daemon) spot(w http.ResponseWriter, r *http.Request) error {
	var a devapi.ShotNote
	if err := body(r, &a); err != nil {
		return err
	}
	if strings.TrimSpace(a.Text) == "" {
		return wrong("The comment is empty.")
	}
	id := r.PathValue("id")
	_, err := d.db.ExecContext(r.Context(), `INSERT INTO spots (id, session, shot, x, y, text) VALUES (?, ?, ?, ?, ?, ?) ON CONFLICT (id) DO NOTHING`,
		cmp.Or(a.ID, newID()), id, r.PathValue("shot"), min(1, max(0, a.X)), min(1, max(0, a.Y)), a.Text)
	if err != nil {
		return err
	}
	d.say("screens", map[string]any{"id": id})
	return ok(w, nil)
}

// sendSpots gives the comments that wait to the session, with the pictures they are on.
func (d *Daemon) sendSpots(w http.ResponseWriter, r *http.Request) error {
	id := r.PathValue("id")
	s, err := d.session(id)
	if err != nil {
		return err
	}
	all, err := d.shotsOf(r.Context(), id)
	if err != nil {
		return err
	}
	var b strings.Builder
	var texts []string
	for _, shot := range all.List {
		for _, n := range shot.Notes {
			if n.Sent {
				continue
			}
			kind := []string{"computer", "phone"}[btoi(shot.Phone)] + ", " + []string{"day", "night"}[btoi(shot.Night)]
			fmt.Fprintf(&b, "- %s (%s), at %d%% from the left and %d%% from the top: %s\n  %s\n", shot.Name, kind, int(n.X*100), int(n.Y*100), n.Text, filepath.Join(d.shotDir(id), filepath.Base(shot.Src)))
			texts = append(texts, n.Text)
		}
	}
	if len(texts) == 0 {
		return wrong("No comment waits to be sent.")
	}
	s.chat.put(devapi.Item{ID: "c-" + newID()[:8], K: "comments", Doc: "your screens", Texts: texts})
	if err := s.bot.send(r.Context(), message{id: newID(), text: "I commented on the pictures of the screens:\n" + b.String() + "\n<devbox>\nLook at each picture, change what the comment asks, and take them again with `qa shots`.\n</devbox>"}); err != nil {
		return err
	}
	if _, err := d.db.ExecContext(r.Context(), `UPDATE spots SET sent = 1 WHERE session = ?`, id); err != nil {
		return err
	}
	d.say("screens", map[string]any{"id": id})
	return ok(w, nil)
}

func btoi(b bool) int {
	if b {
		return 1
	}
	return 0
}
