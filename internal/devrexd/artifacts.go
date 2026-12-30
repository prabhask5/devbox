package devrexd

import (
	"cmp"
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"net/http"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"strings"
	"sync"
	"time"

	"github.com/prabhask5/devbox/internal/devapi"
)

// An artifact is a markdown file in ~/artifacts, a git repository of the user's own. Beside each lies
// a small file with what markdown has no place for: its comments, its versions, which elements
// are which. The files are the truth; devrexd holds them open and writes every change through.

const (
	binDays   = 30 * 24 * time.Hour
	yours     = 20 * time.Second // an element is its writer's for this long after their last key
	glow      = 4 * time.Second  // how long an artifact says that it is read or written
	pushAfter = 5 * time.Second
	sameEdit  = 5 * time.Minute // what the user types within this is one version
)

type artifactComment struct {
	ID      string `json:"id"`
	Block   string `json:"block"`
	Words   string `json:"words,omitempty"`
	Text    string `json:"text"`
	State   string `json:"state"` // draft, sent or done
	Answer  string `json:"answer,omitempty"`
	Reply   string `json:"reply,omitempty"`
	Session string `json:"session,omitempty"` // it was sent to
}

type artifactVersion struct {
	N    int    `json:"n"`
	By   string `json:"by"`
	Note string `json:"note"`
	At   int64  `json:"at"`
	Blob string `json:"blob"` // the name of its text in .versions
}

type artifactSession struct {
	ID    string `json:"id"`
	Title string `json:"title"`
	Agent string `json:"agent"`
	At    int64  `json:"at"`
}

// artifactMeta is the file beside an artifact.
type artifactMeta struct {
	ID       string            `json:"id"`
	Title    string            `json:"title"`
	Repo     string            `json:"repo"`
	By       string            `json:"by"`
	Changed  int64             `json:"changed"`
	Pinned   bool              `json:"pinned,omitempty"`
	Deleted  int64             `json:"deleted,omitempty"`
	Comments []artifactComment `json:"comments,omitempty"`
	Versions []artifactVersion `json:"versions"`
	Sessions []artifactSession `json:"sessions,omitempty"`
	Blocks   [][2]string       `json:"blocks"` // id and the hash of its text, in order
}

type artifact struct {
	artifactMeta
	head   int
	blocks []block
	stamp  string // of the file as it was read or written last

	typed   map[string]time.Time // when the user last wrote in an element
	mine    map[string]bool      // where the user kept their words over the agent's
	writing string
	reading bool
	calm    *time.Timer
}

type artifacts struct {
	d  *Daemon
	mu sync.Mutex
	m  map[string]*artifact

	repo    string // on GitHub: owner/name
	waiting int
	problem string // why GitHub does not have the last changes
	since   time.Time
	dirty   chan struct{}
	commits sync.Mutex
}

func openArtifacts(d *Daemon) (*artifacts, error) {
	s := &artifacts{d: d, m: map[string]*artifact{}, dirty: make(chan struct{}, 1)}
	if d.o.Artifacts == "" {
		return s, nil
	}
	if err := os.MkdirAll(filepath.Join(d.o.Artifacts, "images"), 0o700); err != nil {
		return nil, err
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	s.look()
	return s, nil
}

func (s *artifacts) file(m *artifact) string { return filepath.Join(s.d.o.Artifacts, m.ID+".md") }
func (s *artifacts) side(m *artifact) string { return filepath.Join(s.d.o.Artifacts, "."+m.ID+".json") }

func hash(text string) string {
	sum := sha256.Sum256([]byte(text))
	return hex.EncodeToString(sum[:6])
}

// look reads what is in the directory: at the start, and whatever changed without devrexd. The
// caller holds mu.
func (s *artifacts) look() (changed []string) {
	files, _ := filepath.Glob(filepath.Join(s.d.o.Artifacts, "*.md"))
	there := map[string]bool{}
	for _, file := range files {
		id := strings.TrimSuffix(filepath.Base(file), ".md")
		if id == "README" {
			continue
		}
		there[id] = true
		info, err := os.Stat(file)
		if err != nil {
			continue
		}
		stamp := fmt.Sprintf("%d:%d", info.Size(), info.ModTime().UnixNano())
		m := s.m[id]
		if m != nil && m.stamp == stamp {
			continue
		}
		data, err := os.ReadFile(file)
		if err != nil {
			continue
		}
		if m == nil {
			m = &artifact{typed: map[string]time.Time{}, mine: map[string]bool{}}
			if side, err := os.ReadFile(filepath.Join(s.d.o.Artifacts, "."+id+".json")); err == nil {
				_ = json.Unmarshal(side, &m.artifactMeta)
			}
			m.ID = id
			for _, b := range m.Blocks {
				m.blocks = append(m.blocks, block{ID: b[0], Raw: b[1]})
			}
			head, blocks := parse(string(data))
			// Only the hashes are known of how it was: they stand for the texts here.
			was, now := m.blocks, slices.Clone(blocks)
			for i := range now {
				now[i].Raw = hash(now[i].Raw)
			}
			keepIDs(was, now, s.blockID)
			for i := range blocks {
				blocks[i].ID = now[i].ID
			}
			m.head, m.blocks, m.stamp = head, blocks, stamp
			if m.Title == "" {
				m.Title = cmp.Or(firstHeading(blocks), id)
			}
			s.m[id] = m
			if n := len(m.Versions); n == 0 || m.Versions[n-1].Blob != hash(string(data)) {
				s.version(m, cmp.Or(m.By, "you"), map[bool]string{true: "First draft", false: "Changed outside DevRex"}[n == 0], string(data), info.ModTime().UnixMilli())
				_ = s.write(m)
			}
			s.room(m)
			changed = append(changed, id)
			continue
		}
		s.becomes(m, string(data), "you", "Changed outside DevRex")
		m.stamp = stamp
		_ = s.write(m)
		changed = append(changed, id)
	}
	for id := range s.m {
		if !there[id] {
			delete(s.m, id)
			changed = append(changed, id)
		}
	}
	return changed
}

func (s *artifacts) blockID() string { return "b" + newID()[:7] }

func firstHeading(blocks []block) string {
	for _, b := range blocks {
		if b.Kind == "h1" {
			return b.MD
		}
	}
	return ""
}

// version adds one, or goes on with the last when the user still types.
func (s *artifacts) version(m *artifact, by, note, text string, at int64) {
	name := hash(text)
	path := s.past(m, name)
	if err := os.MkdirAll(filepath.Dir(path), 0o700); err == nil {
		err = os.WriteFile(path, []byte(text), 0o600)
		if err != nil {
			s.d.log.Warn("a version of an artifact was not kept", "artifact", m.ID, "error", err)
		}
	}
	if n := len(m.Versions); n > 0 {
		last := &m.Versions[n-1]
		if last.Blob == name {
			return
		}
		if by == "you" && last.By == "you" && n > 1 && at-last.At < sameEdit.Milliseconds() && last.Note == note {
			if !slices.ContainsFunc(m.Versions[:n-1], func(v artifactVersion) bool { return v.Blob == last.Blob }) {
				_ = os.Remove(s.past(m, last.Blob))
			}
			last.Blob, last.At = name, at
			m.Changed = at
			return
		}
	}
	n := 1
	if l := len(m.Versions); l > 0 {
		n = m.Versions[l-1].N + 1
	}
	m.Versions = append(m.Versions, artifactVersion{N: n, By: by, Note: note, At: at, Blob: name})
	m.Changed = at
}

// becomes is an artifact's new text. The caller holds mu.
func (s *artifacts) becomes(m *artifact, text, by, note string) {
	head, blocks := parse(text)
	keepIDs(m.blocks, blocks, s.blockID)
	was := m.blocks
	m.head, m.blocks = head, blocks
	if len(blocks) > 0 && blocks[0].Kind == "h1" && blocks[0].MD != "" && (len(was) == 0 || was[0].Raw != blocks[0].Raw) {
		m.Title = s.free(blocks[0].MD, m)
	}
	s.version(m, by, note, text, s.d.now())
}

// write puts an artifact in its files. The caller holds mu.
func (s *artifacts) write(m *artifact) error {
	m.Blocks = nil
	for _, b := range m.blocks {
		m.Blocks = append(m.Blocks, [2]string{b.ID, hash(b.Raw)})
	}
	text := join(m.head, m.blocks)
	path := s.file(m)
	if err := os.WriteFile(path+".new", []byte(text), 0o600); err != nil {
		return err
	}
	if err := os.Rename(path+".new", path); err != nil {
		return err
	}
	if info, err := os.Stat(path); err == nil {
		m.stamp = fmt.Sprintf("%d:%d", info.Size(), info.ModTime().UnixNano())
	}
	data, err := json.MarshalIndent(m.artifactMeta, "", " ")
	if err != nil {
		return err
	}
	if err := os.WriteFile(s.side(m)+".new", data, 0o600); err != nil {
		return err
	}
	select {
	case s.dirty <- struct{}{}:
	default:
	}
	return os.Rename(s.side(m)+".new", s.side(m))
}

// free is a title nobody has: every name is used once.
func (s *artifacts) free(title string, but *artifact) string {
	title = short(title, 80)
	name := title
	for i := 2; ; i++ {
		taken := false
		for _, m := range s.m {
			taken = taken || m != but && m.Deleted == 0 && strings.EqualFold(m.Title, name)
		}
		if !taken {
			return name
		}
		name = fmt.Sprintf("%s %d", title, i)
	}
}

func (m *artifact) info() map[string]any {
	top := []any{}
	for _, b := range m.blocks[:min(len(m.blocks), 6)] {
		top = append(top, b.shapeOf())
	}
	open := 0
	for _, c := range m.Comments {
		if c.State != "done" {
			open++
		}
	}
	out := map[string]any{"id": m.ID, "title": m.Title, "repo": m.Repo, "by": cmp.Or(m.By, "you"), "changed": m.Changed, "comments": open, "pinned": m.Pinned, "top": top}
	if m.Deleted != 0 {
		out["deleted"] = m.Deleted
	}
	return out
}

func (s *artifacts) whole(m *artifact) map[string]any {
	out := m.info()
	blocks := []any{}
	for _, b := range m.blocks {
		blocks = append(blocks, b.shapeOf())
	}
	comments := m.Comments
	if comments == nil {
		comments = []artifactComment{}
	}
	sessions := []any{}
	for _, x := range m.Sessions {
		about := "Worked on it"
		if o, err := s.d.session(x.ID); err == nil {
			k := o.now()
			x.Title, about = k.Title, "Open, "+strings.ToLower(k.Status[:1])+k.Status[1:]
		}
		sessions = append(sessions, map[string]string{"id": x.ID, "title": x.Title, "agent": x.Agent, "about": about})
	}
	kept := []string{}
	for id := range m.mine {
		kept = append(kept, id)
	}
	out["blocks"], out["markdown"], out["comments_"], out["versions"], out["sessions"], out["reading"], out["kept"] =
		blocks, join(m.head, m.blocks), comments, m.Versions, sessions, m.reading, kept
	if m.writing != "" {
		out["writing"] = m.writing
	}
	return out
}

// all are the artifacts that are not deleted, the newest first.
func (s *artifacts) all() []artifactMeta {
	s.mu.Lock()
	defer s.mu.Unlock()
	out := []artifactMeta{}
	for _, m := range s.m {
		if m.Deleted == 0 {
			out = append(out, m.artifactMeta)
		}
	}
	slices.SortFunc(out, func(a, b artifactMeta) int { return cmp.Compare(b.Changed, a.Changed) })
	return out
}

func (s *artifacts) list(w http.ResponseWriter, _ *http.Request) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	all := []*artifact{}
	for _, m := range s.m {
		all = append(all, m)
	}
	slices.SortFunc(all, func(a, b *artifact) int {
		return cmp.Or(cmp.Compare(b.Changed, a.Changed), strings.Compare(a.ID, b.ID))
	})
	out := map[string]any{"list": []any{}, "bin": []any{}}
	for _, m := range all {
		k := "list"
		if m.Deleted != 0 {
			k = "bin"
		}
		out[k] = append(out[k].([]any), m.info()) //nolint:forcetypeassert // made above
	}
	if s.waiting > 0 && s.problem != "" {
		out["waiting"] = s.waiting
	}
	return ok(w, out)
}

// on works on one artifact, writes it, and tells who looks.
func (s *artifacts) on(id string, f func(m *artifact) error) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	m := s.m[id]
	if m == nil {
		return gone("The artifact")
	}
	if err := f(m); err != nil {
		return err
	}
	if err := s.write(m); err != nil {
		return err
	}
	s.told(m)
	return nil
}

func (s *artifacts) told(m *artifact) {
	n := 0
	if l := len(m.Versions); l > 0 {
		n = m.Versions[l-1].N
	}
	s.d.say("artifact", map[string]any{"id": m.ID, "version": n})
}

func (s *artifacts) one(w http.ResponseWriter, r *http.Request) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	m := s.m[r.PathValue("id")]
	if m == nil {
		return gone("The artifact")
	}
	return ok(w, s.whole(m))
}

func (s *artifacts) make(title, repo, by, text string) (*artifact, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	id := slug(title)
	for i := 2; s.m[id] != nil; i++ {
		id = fmt.Sprintf("%s-%d", slug(title), i)
	}
	m := &artifact{artifactMeta: artifactMeta{ID: id, Title: title, Repo: repo, By: by}, typed: map[string]time.Time{}, mine: map[string]bool{}}
	head, blocks := parse(text)
	keepIDs(nil, blocks, s.blockID)
	m.head, m.blocks = head, blocks
	s.version(m, by, "First draft", text, s.d.now())
	s.m[id] = m
	if err := s.write(m); err != nil {
		delete(s.m, id)
		return nil, err
	}
	s.told(m)
	return m, nil
}

// room gives an artifact of the user's that is a name and nothing else a line to write in: only what
// is there can be pressed. Its file has none of it until something is written. The caller holds mu.
func (s *artifacts) room(m *artifact) {
	if m.By == "you" && len(m.blocks) == 1 && m.blocks[0].Kind == "h1" {
		m.blocks = append(m.blocks, block{ID: s.blockID(), Kind: "p"})
	}
}

// fresh starts one, by the name it is given if it is given one.
func (s *artifacts) fresh(w http.ResponseWriter, r *http.Request) error {
	var a struct {
		Title string `json:"title"`
	}
	if r.ContentLength != 0 {
		if err := body(r, &a); err != nil {
			return err
		}
	}
	s.mu.Lock()
	title := s.free(cmp.Or(strings.TrimSpace(a.Title), "Untitled"), nil)
	s.mu.Unlock()
	m, err := s.make(title, "", "you", "# "+title+"\n\n\n")
	if err != nil {
		return err
	}
	s.mu.Lock()
	s.room(m)
	s.mu.Unlock()
	return ok(w, map[string]string{"id": m.ID})
}

func (s *artifacts) patch(w http.ResponseWriter, r *http.Request) error {
	var a struct {
		Title  *string `json:"title"`
		Pinned *bool   `json:"pinned"`
	}
	if err := body(r, &a); err != nil {
		return err
	}
	err := s.on(r.PathValue("id"), func(m *artifact) error {
		if a.Pinned != nil {
			m.Pinned = *a.Pinned
		}
		if a.Title != nil && strings.TrimSpace(*a.Title) != "" {
			title := s.free(*a.Title, m)
			if len(m.blocks) > 0 && m.blocks[0].Kind == "h1" {
				m.blocks[0].Raw, m.blocks[0].MD = "# "+title, title
				s.version(m, "you", "You renamed it", join(m.head, m.blocks), s.d.now())
			}
			m.Title = title
		}
		return nil
	})
	if err != nil {
		return err
	}
	return ok(w, nil)
}

// edit is the user writing in one element.
func (s *artifacts) edit(w http.ResponseWriter, r *http.Request) error {
	var a struct {
		Markdown *string `json:"markdown"`
		Done     *bool   `json:"done"`
	}
	if err := body(r, &a); err != nil {
		return err
	}
	err := s.on(r.PathValue("id"), func(m *artifact) error {
		id := r.PathValue("block")
		i := slices.IndexFunc(m.blocks, func(b block) bool { return b.ID == id })
		if i < 0 {
			return gone("That part of the artifact")
		}
		b := m.blocks[i]
		note := "You edited " + section(m.blocks, i)
		if a.Done != nil {
			if b.Kind != "task" {
				return wrong("That is not a checklist's.")
			}
			at := strings.IndexByte(b.Raw, '[')
			mark := map[bool]string{true: "x", false: " "}[*a.Done]
			b.Raw, b.Done = b.Raw[:at+1]+mark+b.Raw[at+2:], *a.Done
			m.blocks[i] = b
			s.version(m, "you", note, join(m.head, m.blocks), s.d.now())
			return nil
		}
		if a.Markdown == nil {
			return wrong("There is nothing to write.")
		}
		m.typed[id] = s.d.o.Now()
		text := strings.TrimRight(*a.Markdown, "\n")
		if text == "" {
			// An empty element is a line somebody may still write in: it goes when they left it.
			b.Raw, b.MD, b.Kind = "", "", "p"
			m.blocks[i] = b
			s.version(m, "you", note, join(m.head, m.blocks), s.d.now())
			return nil
		}
		if indent := mdItem.FindStringSubmatch(b.Raw); indent != nil && indent[1] != "" && mdItem.MatchString(text) {
			text = indent[1] + text // a nested item stays where it is
		}
		_, now := parse(text)
		if len(now) == 0 {
			return nil
		}
		now[0].ID, now[len(now)-1].Gap = id, b.Gap
		if now[0].Kind != b.Kind && len(now) == 1 && b.Gap == 0 && b.Kind != "p" {
			now[0].Gap = 0
		}
		for j := 1; j < len(now); j++ {
			now[j].ID = s.blockID()
		}
		m.blocks = slices.Replace(m.blocks, i, i+1, now...)
		if i == 0 && now[0].Kind == "h1" && now[0].MD != "" {
			m.Title = s.free(now[0].MD, m)
		}
		s.version(m, "you", note, join(m.head, m.blocks), s.d.now())
		return nil
	})
	if err != nil {
		return err
	}
	return ok(w, nil)
}

// hold says that the user is in an element, or left it.
func (s *artifacts) hold(w http.ResponseWriter, r *http.Request) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	m := s.m[r.PathValue("id")]
	if m == nil {
		return gone("The artifact")
	}
	if r.Method == http.MethodDelete {
		delete(m.typed, r.PathValue("block"))
	} else {
		m.typed[r.PathValue("block")] = s.d.o.Now()
	}
	return ok(w, nil)
}

// section is the heading an element stands under.
func section(blocks []block, i int) string {
	for ; i >= 0; i-- {
		if b := blocks[i]; strings.HasPrefix(b.Kind, "h") && b.Kind != "html" && b.MD != "" {
			return b.MD
		}
	}
	return "it"
}

func (s *artifacts) bin(w http.ResponseWriter, r *http.Request) error {
	at := s.d.now()
	if r.Method == http.MethodPost {
		at = 0
	}
	err := s.on(r.PathValue("id"), func(m *artifact) error {
		if m.Deleted = at; at == 0 {
			m.Title = s.free(m.Title, m)
		}
		return nil
	})
	if err != nil {
		return err
	}
	return ok(w, nil)
}

// past is where the text of a version lies: beside the artifacts, in git and on GitHub with them.
func (s *artifacts) past(m *artifact, name string) string {
	return filepath.Join(s.d.o.Artifacts, ".versions", m.ID, name+".md")
}

func (s *artifacts) textOf(m *artifact, n int) (string, error) {
	i := slices.IndexFunc(m.Versions, func(v artifactVersion) bool { return v.N == n })
	if i < 0 {
		return "", gone("That version")
	}
	data, err := os.ReadFile(s.past(m, m.Versions[i].Blob))
	if err != nil {
		return "", gone("That version")
	}
	return string(data), nil
}

func versionOf(r *http.Request) int {
	n := 0
	_, _ = fmt.Sscan(r.PathValue("n"), &n)
	return n
}

// old is an artifact as it was at one of its versions.
func (s *artifacts) old(w http.ResponseWriter, r *http.Request) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	m := s.m[r.PathValue("id")]
	if m == nil {
		return gone("The artifact")
	}
	text, err := s.textOf(m, versionOf(r))
	if err != nil {
		return err
	}
	then := &artifact{artifactMeta: m.artifactMeta, mine: map[string]bool{}}
	then.Comments = nil
	then.head, then.blocks = parse(text)
	keepIDs(m.blocks, then.blocks, s.blockID)
	return ok(w, s.whole(then))
}

func (s *artifacts) restore(w http.ResponseWriter, r *http.Request) error {
	err := s.on(r.PathValue("id"), func(m *artifact) error {
		text, err := s.textOf(m, versionOf(r))
		if err != nil {
			return err
		}
		s.becomes(m, text, "you", fmt.Sprintf("Version %d again", versionOf(r)))
		return nil
	})
	if err != nil {
		return err
	}
	return ok(w, nil)
}

// Comments

func (s *artifacts) comment(w http.ResponseWriter, r *http.Request) error {
	var a artifactComment
	if err := body(r, &a); err != nil {
		return err
	}
	if strings.TrimSpace(a.Text) == "" {
		return wrong("The comment is empty.")
	}
	err := s.on(r.PathValue("id"), func(m *artifact) error {
		if slices.ContainsFunc(m.Comments, func(c artifactComment) bool { return c.ID == a.ID }) {
			return nil
		}
		m.Comments = append(m.Comments, artifactComment{ID: cmp.Or(a.ID, newID()), Block: a.Block, Words: a.Words, Text: a.Text, State: "draft"})
		return nil
	})
	if err != nil {
		return err
	}
	return ok(w, nil)
}

func (s *artifacts) uncomment(w http.ResponseWriter, r *http.Request) error {
	err := s.on(r.PathValue("id"), func(m *artifact) error {
		m.Comments = slices.DeleteFunc(m.Comments, func(c artifactComment) bool { return c.ID == r.PathValue("comment") })
		return nil
	})
	if err != nil {
		return err
	}
	return ok(w, nil)
}

// reply opens a comment that was done again, with what is still wrong. It waits to be sent.
func (s *artifacts) reply(w http.ResponseWriter, r *http.Request) error {
	var a struct {
		Text string `json:"text"`
	}
	if err := body(r, &a); err != nil {
		return err
	}
	err := s.on(r.PathValue("id"), func(m *artifact) error {
		for i := range m.Comments {
			if c := &m.Comments[i]; c.ID == r.PathValue("comment") {
				c.Reply, c.State = a.Text, "draft"
				return nil
			}
		}
		return gone("The comment")
	})
	if err != nil {
		return err
	}
	return ok(w, nil)
}

// sendComments gives every waiting comment to a session, as one message.
func (s *artifacts) sendComments(w http.ResponseWriter, r *http.Request) error {
	var a struct {
		To string `json:"to"`
	}
	if err := body(r, &a); err != nil {
		return err
	}
	id := r.PathValue("id")
	s.mu.Lock()
	m := s.m[id]
	if m == nil {
		s.mu.Unlock()
		return gone("The artifact")
	}
	var texts []string
	var b strings.Builder
	for _, c := range m.Comments {
		if c.State != "draft" {
			continue
		}
		text := cmp.Or(c.Reply, c.Text)
		texts = append(texts, text)
		about := c.Words
		if i := slices.IndexFunc(m.blocks, func(x block) bool { return x.ID == c.Block }); about == "" && i >= 0 {
			about = short(cmp.Or(m.blocks[i].MD, m.blocks[i].Raw), 120)
		}
		comment(&b, fmt.Sprintf("%s, on %q", c.ID[:min(8, len(c.ID))], about), text)
	}
	title, repo := m.Title, m.Repo
	agent := devapi.Claude
	if len(m.Sessions) > 0 {
		agent = m.Sessions[0].Agent
	}
	s.mu.Unlock()
	if len(texts) == 0 {
		return wrong("No comment waits to be sent.")
	}
	text := fmt.Sprintf("I commented on the artifact %q:\n%s\n<devbox>\nRead it with `devbox artifact read %s`, change it with `devbox artifact edit`, and close each comment with `devbox artifact resolve %s <id> --note \"<what you changed>\"`.\n</devbox>", title, b.String(), id, id)
	to := a.To
	if to == "" || to == "new" {
		started, err := s.d.begin(r.Context(), devapi.Start{Agent: agent, Text: text, Repo: repo, Artifact: id, Title: "Comments on " + title}, "")
		if err != nil {
			return err
		}
		to = started.k.ID
	} else {
		o, err := s.d.session(to)
		if err != nil {
			return err
		}
		if o.bot == nil {
			return refused("A terminal takes no comments.")
		}
		m := message{id: newID(), text: text}
		o.chat.sends(m.id, m.text)
		o.chat.put(devapi.Item{ID: m.id, K: "you", Text: plainly(text)})
		if err := o.bot.send(r.Context(), m); err != nil {
			return err
		}
	}
	err := s.on(id, func(m *artifact) error {
		for i := range m.Comments {
			if m.Comments[i].State == "draft" {
				m.Comments[i].State, m.Comments[i].Session = "sent", to
			}
		}
		return nil
	})
	if err != nil {
		return err
	}
	return ok(w, map[string]string{"id": to})
}

// What agents do, with `devbox artifact`

// byName is an artifact by its id or its title.
func (s *artifacts) byName(name string) *artifact {
	if m := s.m[name]; m != nil && m.Deleted == 0 {
		return m
	}
	var hit *artifact
	n := 0
	for _, m := range s.m {
		if m.Deleted != 0 {
			continue
		}
		if strings.EqualFold(m.Title, name) || m.ID == slug(name) {
			return m
		}
		if strings.Contains(strings.ToLower(m.Title), strings.ToLower(name)) {
			hit = m
			n++
		}
	}
	if n == 1 {
		return hit
	}
	return nil
}

// worked notes that a session read or changed an artifact: it opens beside the session.
func (s *artifacts) worked(m *artifact, session string, writes bool) {
	o, err := s.d.session(session)
	if err != nil {
		return
	}
	k := o.now()
	m.Sessions = slices.DeleteFunc(m.Sessions, func(x artifactSession) bool { return x.ID == k.ID })
	m.Sessions = append([]artifactSession{{k.ID, k.Title, k.Agent, s.d.now()}}, m.Sessions...)
	m.Sessions = m.Sessions[:min(len(m.Sessions), 10)]
	if writes {
		m.writing = k.Agent
	} else {
		m.reading = true
	}
	if m.calm != nil {
		m.calm.Stop()
	}
	m.calm = time.AfterFunc(glow, func() {
		s.mu.Lock()
		defer s.mu.Unlock()
		m.writing, m.reading = "", false
		s.told(m)
	})
	o.keep(func(k *kept) {
		if !slices.Contains(k.Artifacts, m.ID) {
			k.Artifacts = append(k.Artifacts[:len(k.Artifacts):len(k.Artifacts)], m.ID)
		}
		k.Artifact = m.ID
	})
}

type artifactAsk struct {
	Session string      `json:"session"`
	Name    string      `json:"name"`
	Text    string      `json:"text"`
	Old     string      `json:"old"`
	New     string      `json:"new"`
	All     bool        `json:"all"`
	Edits   [][2]string `json:"edits"`
	Note    string      `json:"note"`
	ID      string      `json:"id"`
	File    string      `json:"file"`
	Repo    string      `json:"repo"`
}

// command is `devbox artifact`: what an agent (or a person in a terminal) asks, and the answer it
// reads.
func (s *artifacts) command(w http.ResponseWriter, r *http.Request) error {
	var a artifactAsk
	if err := body(r, &a); err != nil {
		return err
	}
	by := "you"
	if o, err := s.d.session(a.Session); err == nil && o.bot != nil {
		k := o.now()
		by, a.Repo = k.Agent, cmp.Or(a.Repo, k.Repo)
	}
	say := func(text string) error { return ok(w, map[string]string{"text": text}) }
	do := r.PathValue("do")
	switch do {
	case "list":
		var b strings.Builder
		for _, m := range s.all() {
			open := 0
			for _, c := range m.Comments {
				if c.State == "sent" {
					open++
				}
			}
			fmt.Fprintf(&b, "%s  %q  %s  changed %s  %d open comments\n", m.ID, m.Title, cmp.Or(m.Repo, "no repository"), time.UnixMilli(m.Changed).Format("2006-01-02 15:04"), open)
		}
		return say(cmp.Or(b.String(), "There are no artifacts yet.\n"))
	case "new":
		if a.Name == "" {
			return wrong("An artifact needs a name.")
		}
		s.mu.Lock()
		for _, m := range s.m {
			if m.Deleted == 0 && strings.EqualFold(m.Title, a.Name) {
				s.mu.Unlock()
				return refused(fmt.Sprintf("There is an artifact %q already: change it with `devbox artifact edit %s`, or take another name.", m.Title, m.ID))
			}
		}
		s.mu.Unlock()
		text := a.Text
		if !strings.HasPrefix(strings.TrimSpace(text), "# ") {
			text = "# " + a.Name + "\n\n" + text
		}
		m, err := s.make(a.Name, a.Repo, by, text)
		if err != nil {
			return err
		}
		s.mu.Lock()
		s.worked(m, a.Session, true)
		s.told(m)
		s.mu.Unlock()
		return say(fmt.Sprintf("Made %s (version 1). It is open beside your session.\n", m.ID))
	}
	s.mu.Lock()
	m := s.byName(a.Name)
	s.mu.Unlock()
	if m == nil {
		return problem{http.StatusNotFound, devapi.CodeGone, fmt.Sprintf("There is no artifact %q. `devbox artifact list` shows them.", a.Name)}
	}
	var text string
	err := s.on(m.ID, func(m *artifact) error {
		switch do {
		case "read":
			s.worked(m, a.Session, false)
			text = fmt.Sprintf("%s\n(%s, version %d)\n", join(m.head, m.blocks), m.ID, m.Versions[len(m.Versions)-1].N)
			return nil
		case "edit":
			said, err := s.replace(m, a, by)
			if err != nil {
				return err
			}
			s.worked(m, a.Session, true)
			text = said
			return nil
		case "comments":
			var b strings.Builder
			for _, c := range m.Comments {
				if c.State != "sent" {
					continue
				}
				about := c.Words
				if i := slices.IndexFunc(m.blocks, func(x block) bool { return x.ID == c.Block }); i >= 0 && about == "" {
					about = m.blocks[i].Raw
				}
				fmt.Fprintf(&b, "%s on %q: %s\n", c.ID[:min(8, len(c.ID))], short(about, 200), cmp.Or(c.Reply, c.Text))
			}
			text = cmp.Or(b.String(), "No comment is open.\n")
			return nil
		case "resolve":
			for i := range m.Comments {
				if c := &m.Comments[i]; strings.HasPrefix(c.ID, a.ID) && a.ID != "" {
					c.State, c.Answer, c.Reply = "done", cmp.Or(a.Note, "Done"), ""
					text = "Closed.\n"
					return nil
				}
			}
			return gone("The comment " + a.ID)
		case "image":
			link, err := s.image(a.File)
			text = link + "\n"
			return err
		}
		return wrong("devbox artifact has no " + do + ".")
	})
	if err != nil {
		return err
	}
	return say(text)
}

// replace changes passages. An element the user is writing in is theirs: it stays, and the
// agent gets its words.
func (s *artifacts) replace(m *artifact, a artifactAsk, by string) (string, error) {
	edits := a.Edits
	if a.Old != "" || a.New != "" {
		edits = append(edits, [2]string{a.Old, a.New})
	}
	text := join(m.head, m.blocks)
	if a.Text != "" {
		edits, text = nil, a.Text // the whole of it anew
	} else if len(edits) == 0 {
		return "", wrong("Say what to replace, and with what.")
	}
	for _, e := range edits {
		switch n := strings.Count(text, e[0]); {
		case e[0] == "":
			text = strings.TrimRight(text, "\n") + "\n\n" + e[1] + "\n"
		case n == 0:
			return "", refused(fmt.Sprintf("%q is not in the artifact as it is now. Read it again: it may have changed.", short(e[0], 80)))
		case n > 1 && !a.All:
			return "", refused(fmt.Sprintf("%q is in it %d times. Give more of the text around it, or --all.", short(e[0], 80), n))
		default:
			text = strings.ReplaceAll(text, e[0], e[1])
		}
	}
	head, blocks := parse(text)
	keepIDs(m.blocks, blocks, s.blockID)
	var kept []string
	now := s.d.o.Now()
	for i, was := range m.blocks {
		if now.Sub(m.typed[was.ID]) > yours {
			continue
		}
		j := slices.IndexFunc(blocks, func(b block) bool { return b.ID == was.ID })
		switch {
		case j >= 0 && blocks[j].Raw == was.Raw:
			continue
		case j >= 0:
			blocks[j].Raw, blocks[j].Kind, blocks[j].MD, blocks[j].Done, blocks[j].Rows = was.Raw, was.Kind, was.MD, was.Done, was.Rows
		default:
			blocks = slices.Insert(blocks, min(i, len(blocks)), was)
		}
		kept = append(kept, was.Raw)
		m.mine[was.ID] = true
		id := was.ID
		time.AfterFunc(yours, func() {
			s.mu.Lock()
			defer s.mu.Unlock()
			delete(m.mine, id)
			s.told(m)
		})
	}
	first := slices.IndexFunc(blocks, func(b block) bool {
		return !slices.ContainsFunc(m.blocks, func(o block) bool { return o.ID == b.ID && o.Raw == b.Raw })
	})
	note := cmp.Or(a.Note, "Edited "+section(blocks, max(0, first)))
	m.head, m.blocks = head, blocks
	if len(blocks) > 0 && blocks[0].Kind == "h1" && blocks[0].MD != "" {
		m.Title = s.free(blocks[0].MD, m)
	}
	s.version(m, by, note, join(head, blocks), s.d.now())
	said := fmt.Sprintf("Changed. It is version %d now.\n", m.Versions[len(m.Versions)-1].N)
	for _, k := range kept {
		said += "\nThe user is writing in this part, so it stays as they have it. Work from their words:\n" + k + "\n"
	}
	return said, nil
}

var imageName = regexp.MustCompile(`^[0-9a-f]{12}\.(png|jpe?g|gif|webp|svg|avif)$`)

func (s *artifacts) image(file string) (string, error) {
	ext := strings.ToLower(filepath.Ext(file))
	data, err := os.ReadFile(file)
	if err != nil {
		return "", wrong("That file cannot be read.")
	}
	name := hash(string(data)) + ext
	if !imageName.MatchString(name) {
		return "", wrong("That is not a picture.")
	}
	if err := os.WriteFile(filepath.Join(s.d.o.Artifacts, "images", name), data, 0o600); err != nil {
		return "", err
	}
	return "![" + strings.TrimSuffix(filepath.Base(file), ext) + "](" + devapi.Version + "/artifacts/images/" + name + ")", nil
}

func (s *artifacts) picture(w http.ResponseWriter, r *http.Request) error {
	name := r.PathValue("name")
	if !imageName.MatchString(name) {
		return gone("The picture")
	}
	return serveFile(w, r, filepath.Join(s.d.o.Artifacts, "images", name), "The picture")
}

// keep commits and pushes what changes, and sees what changes without devrexd.
func (s *artifacts) keep(ctx context.Context) {
	if s.d.o.Artifacts == "" {
		return
	}
	s.setUp(ctx)
	look := time.NewTicker(20 * s.d.o.Quick)
	defer look.Stop()
	push := time.NewTimer(pushAfter)
	defer push.Stop()
	for {
		select {
		case <-ctx.Done():
			s.commit(context.WithoutCancel(ctx))
			return
		case <-s.dirty:
			s.commit(ctx)
			push.Reset(min(pushAfter, 50*s.d.o.Quick))
		case <-push.C:
			push.Reset(cmp.Or(s.push(ctx), 10*time.Minute))
			s.d.wrote()
		case <-look.C:
			s.mu.Lock()
			for _, id := range s.look() {
				if m := s.m[id]; m != nil {
					s.told(m)
				} else {
					s.d.say("artifact", map[string]any{"id": id})
				}
			}
			s.empty()
			s.mu.Unlock()
		}
	}
}

// empty removes what was deleted 30 days ago.
func (s *artifacts) empty() {
	old := s.d.o.Now().Add(-binDays).UnixMilli()
	for id, m := range s.m {
		if m.Deleted != 0 && m.Deleted < old {
			_ = os.Remove(s.file(m))
			_ = os.Remove(s.side(m))
			_ = os.RemoveAll(filepath.Join(s.d.o.Artifacts, ".versions", id))
			delete(s.m, id)
			select {
			case s.dirty <- struct{}{}:
			default:
			}
		}
	}
}

func (s *artifacts) git(ctx context.Context, args ...string) (string, error) {
	return s.d.git(ctx, s.d.o.Artifacts, args...)
}

// setUp makes ~/artifacts a git repository, with what GitHub has of it, or a new private one.
func (s *artifacts) setUp(ctx context.Context) {
	if _, err := s.git(ctx, "rev-parse", "--git-dir"); err != nil || !isDir(filepath.Join(s.d.o.Artifacts, ".git")) {
		if _, err := s.git(ctx, "init", "--quiet", "--initial-branch=main"); err != nil {
			s.failed(err)
			return
		}
	}
	s.commit(ctx)
	s.connect(ctx)
}

// connect finds the artifacts' repository on GitHub, or makes it.
func (s *artifacts) connect(ctx context.Context) bool {
	if url, err := s.git(ctx, "remote", "get-url", "origin"); err == nil {
		s.named(s.renamed(ctx, url))
		return true
	}
	login, err := s.d.run(ctx, "gh", "api", "user", "--jq", ".login")
	if err != nil {
		s.failed(err)
		return false
	}
	name := strings.TrimSpace(login) + "/devbox-artifacts"
	if _, err := s.d.run(ctx, "gh", "repo", "view", name, "--json", "name"); err != nil {
		if _, err := s.d.run(ctx, "gh", "repo", "create", name, "--private", "--description", "The artifacts of my devbox, kept by DevRex"); err != nil {
			s.failed(err)
			return false
		}
	}
	url := "https://github.com/" + name + ".git"
	if _, err := s.git(ctx, "remote", "add", "origin", url); err != nil {
		s.failed(err)
		return false
	}
	s.named(url)
	if _, err := s.git(ctx, "fetch", "--quiet", "origin"); err != nil {
		s.failed(err)
		return false
	}
	// What GitHub has of a devbox that was before this one comes back.
	if _, err := s.git(ctx, "rev-parse", "--verify", "--quiet", "origin/main"); err == nil {
		s.pull(ctx)
	}
	return true
}

// renamed follows the repository to the name it has on GitHub now: its old name still leads there,
// and is not what anybody looks for.
func (s *artifacts) renamed(ctx context.Context, url string) string {
	was := repoOf(url)
	is, err := s.d.run(ctx, "gh", "repo", "view", was, "--json", "nameWithOwner", "--jq", ".nameWithOwner")
	if is = strings.TrimSpace(is); err != nil || is == "" || is == was || !strings.HasSuffix(strings.TrimSuffix(url, ".git"), was) {
		return url
	}
	to := strings.TrimSuffix(strings.TrimSuffix(url, ".git"), was) + is + ".git"
	if _, err := s.git(ctx, "remote", "set-url", "origin", to); err != nil {
		return url
	}
	return to
}

// repoOf is owner/name of a repository's address.
func repoOf(url string) string {
	name := strings.TrimSuffix(url, ".git")
	if parts := strings.Split(name, "/"); len(parts) >= 2 {
		return parts[len(parts)-2] + "/" + parts[len(parts)-1]
	}
	return name
}

func (s *artifacts) named(url string) {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.repo = repoOf(url)
}

func (s *artifacts) pull(ctx context.Context) {
	if _, err := s.git(ctx, "rebase", "--quiet", "origin/main"); err != nil {
		_, _ = s.git(ctx, "rebase", "--abort")
		if _, err := s.git(ctx, "merge", "--quiet", "--allow-unrelated-histories", "--strategy-option=ours", "--message=Bring both together", "origin/main"); err != nil {
			_, _ = s.git(ctx, "merge", "--abort")
			s.failed(err)
			return
		}
	}
	s.mu.Lock()
	for _, id := range s.look() {
		if m := s.m[id]; m != nil {
			s.told(m)
		}
	}
	s.mu.Unlock()
}

func (s *artifacts) failed(err error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.problem == "" {
		s.since = s.d.o.Now()
	}
	s.problem = short(err.Error(), 200)
}

// commit writes every change down in git at once.
func (s *artifacts) commit(ctx context.Context) {
	if s.d.o.Artifacts == "" || !isDir(filepath.Join(s.d.o.Artifacts, ".git")) {
		return
	}
	s.commits.Lock()
	defer s.commits.Unlock()
	if _, err := s.git(ctx, "add", "--all"); err != nil {
		return
	}
	text, err := s.git(ctx, "diff", "--cached", "--name-only")
	if err != nil || text == "" {
		return
	}
	about := "Artifacts"
	for name := range strings.SplitSeq(text, "\n") {
		s.mu.Lock()
		if m := s.m[strings.TrimSuffix(name, ".md")]; m != nil && len(m.Versions) > 0 {
			v := m.Versions[len(m.Versions)-1]
			about = fmt.Sprintf("%s: %s", m.Title, v.Note)
		}
		s.mu.Unlock()
	}
	if _, err := s.git(ctx, "-c", "user.name=DevRex", "-c", "user.email=devrex@devbox.invalid", "-c", "commit.gpgsign=false", "commit", "--quiet", "--no-verify", "--message", about); err != nil {
		s.d.log.Warn("the artifacts were not committed", "error", err)
	}
}

// push gives GitHub what it does not have, and says when to try again.
func (s *artifacts) push(ctx context.Context) time.Duration {
	if url, err := s.git(ctx, "remote", "get-url", "origin"); err == nil {
		s.named(url)
	} else if !s.connect(ctx) {
		return time.Minute
	}
	count := func() int {
		n := 0
		text, err := s.git(ctx, "rev-list", "--count", "HEAD", "--not", "--remotes=origin")
		if err == nil {
			_, _ = fmt.Sscan(text, &n)
		}
		return n
	}
	n := count()
	if n == 0 {
		s.reached(0)
		return 0
	}
	_, err := s.git(ctx, "push", "--quiet", "origin", "HEAD:main")
	if err != nil {
		// Another devbox, or the user on GitHub, may have changed it. That is looked for there and not
		// read from what git says, whose last lines are its hints.
		if _, ferr := s.git(ctx, "fetch", "--quiet", "origin"); ferr == nil {
			if _, behind := s.git(ctx, "merge-base", "--is-ancestor", "origin/main", "HEAD"); behind != nil {
				s.pull(ctx)
				_, err = s.git(ctx, "push", "--quiet", "origin", "HEAD:main")
			}
		}
	}
	if err != nil {
		s.failed(err)
		s.mu.Lock()
		s.waiting = n
		s.mu.Unlock()
		s.d.say("artifact", map[string]any{"id": "~"})
		return time.Minute
	}
	s.reached(0)
	return 0
}

func (s *artifacts) reached(n int) {
	s.mu.Lock()
	was := s.problem != ""
	s.waiting, s.problem = n, ""
	s.mu.Unlock()
	if was {
		s.d.say("artifact", map[string]any{"id": "~"})
	}
}

// ill says why the artifacts are not backed up, once that has been so for an hour.
func (s *artifacts) ill() []string {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.problem != "" && s.d.o.Now().Sub(s.since) > time.Hour {
		return []string{"artifacts are not backed up: " + s.problem}
	}
	return []string{}
}
