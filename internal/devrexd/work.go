package devrexd

import (
	"cmp"
	"context"
	"io"
	"mime"
	"net/http"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"time"

	"github.com/prabhask5/devbox/internal/devapi"
)

func itoa(n int) string { return strconv.Itoa(n) }

// fails is a turn that ended because the model, or the way to it, did not work.
func (s *session) fails(ctx context.Context, kind, text string) {
	s.chat.halt()
	if kind == "rate_limit" {
		s.pauses(ctx, resetTime(text, s.d.o.Now()))
		return
	}
	text = strings.TrimSpace(cmp.Or(text, "The model did not answer"))
	if last, ok := s.chat.last(""); !ok || last.K != "note" || !strings.Contains(text, last.Text) {
		s.chat.put(devapi.Item{ID: "fail-" + newID()[:8], K: "note", Icon: "stop", Text: short(text, 300)})
	}
	s.asks(&devapi.Ask{ID: "stopped-" + newID()[:8], At: s.d.now(), Stopped: true, Questions: []devapi.Question{{Text: "Stopped: " + short(text, 120), Options: []devapi.Option{}}}})
	s.stands(devapi.Failed, "Stopped with an error")
	s.needs("Stopped: " + text)
}

// noReset is how long a limit is waited out when nobody says how long it lasts.
const noReset = 30 * time.Minute

// pauses waits a plan's limit out, and lets the agent go on after it.
func (s *session) pauses(ctx context.Context, until int64) {
	now := s.d.now()
	said := "Goes on at " + clock(until)
	if until <= now {
		until, said = now+noReset.Milliseconds(), "Tries again at "+clock(now+noReset.Milliseconds())
	}
	s.chat.halt()
	id := "limit-" + strconv.FormatInt(until/60_000, 10)
	s.chat.put(devapi.Item{ID: id, K: "note", Icon: "clock", Text: "Its usage limit is reached. " + said})
	s.keep(func(k *kept) {
		k.State, k.Status, k.Resumes = devapi.Paused, "Paused", until
	})
	s.d.wrote()
	s.d.say("limit", map[string]any{"id": s.now().ID, "title": s.now().Title, "until": until, "text": said})
	s.d.wg.Go(func() { s.goesOn(ctx, until) })
}

// goesOn continues a paused session when its limit has passed. A devbox that slept through it
// goes on when it wakes.
func (s *session) goesOn(ctx context.Context, until int64) {
	for {
		k := s.now()
		if k.State != devapi.Paused || k.Resumes != until {
			return
		}
		left := time.Duration(until-s.d.now()) * time.Millisecond
		if left <= 0 {
			break
		}
		if pause(ctx, min(left+time.Second, 30*time.Second)) != nil {
			return
		}
	}
	if err := s.tells(ctx, message{id: "go-" + newID()[:8], text: "Go on where you stopped."}, nil); err != nil && ctx.Err() == nil {
		s.d.log.Warn("a paused session did not go on", "session", s.now().ID, "error", err)
	}
}

func clock(ms int64) string { return time.UnixMilli(ms).Format("15:04") }

var resetAt = regexp.MustCompile(`(?i)resets?(?: at)? (?:([A-Z][a-z]{2}) (\d{1,2}),? (?:at )?)?(\d{1,2})(?::(\d{2}))? ?(am|pm)?(?: \(([\w/+-]+)\))?`)

// resetTime reads when a limit ends from the sentence an agent says it in, in ms, or 0.
func resetTime(text string, now time.Time) int64 {
	m := resetAt.FindStringSubmatch(text)
	if m == nil {
		return 0
	}
	zone := now.Location()
	if m[6] != "" {
		if z, err := time.LoadLocation(m[6]); err == nil {
			zone = z
		}
	}
	hour, _ := strconv.Atoi(m[3])
	minute, _ := strconv.Atoi(m[4])
	switch strings.ToLower(m[5]) {
	case "pm":
		hour = hour%12 + 12
	case "am":
		hour %= 12
	}
	there := now.In(zone)
	at := time.Date(there.Year(), there.Month(), there.Day(), hour, minute, 0, 0, zone)
	if m[1] != "" {
		if month, err := time.Parse("Jan", m[1]); err == nil {
			day, _ := strconv.Atoi(m[2])
			at = time.Date(there.Year(), month.Month(), day, hour, minute, 0, 0, zone)
			if at.Before(now.Add(-24 * time.Hour)) {
				at = at.AddDate(1, 0, 0)
			}
			return at.UnixMilli()
		}
	}
	if !at.After(now) {
		at = at.AddDate(0, 0, 1)
	}
	return at.UnixMilli()
}

// touched counts what the session changed again, after a step that may have changed a file.
func (s *session) touched(tool string) {
	switch tool {
	case "Bash", "Edit", "Write", "NotebookEdit":
	default:
		return
	}
	s.mu.Lock()
	if s.counting {
		s.mu.Unlock()
		return
	}
	s.counting = true
	s.mu.Unlock()
	time.AfterFunc(5*s.d.o.Quick, func() {
		s.mu.Lock()
		s.counting = false
		s.mu.Unlock()
		if s.d.ctx.Err() == nil {
			s.counts(s.d.ctx)
		}
	})
}

// counts lists the files the session changed since it began, and what it stands on.
func (s *session) counts(ctx context.Context) {
	k := s.now()
	if k.Base == "" || !isDir(k.Dir) {
		return
	}
	files, err := s.changedFiles(ctx, k)
	if err != nil {
		return
	}
	s.chat.meta(map[string]any{"files": files})
	if branch, err := s.d.git(ctx, k.Dir, "symbolic-ref", "--short", "--quiet", "HEAD"); err == nil && branch != "" && branch != k.Branch {
		s.keep(func(k *kept) { k.Branch = branch })
	}
}

func (s *session) changedFiles(ctx context.Context, k kept) ([]devapi.Changed, error) {
	text, err := s.d.git(ctx, k.Dir, "diff", "--numstat", "--no-renames", "-z", s.d.since(ctx, k))
	if err != nil {
		return nil, err
	}
	files := []devapi.Changed{}
	for line := range strings.SplitSeq(text, "\x00") {
		f := strings.SplitN(line, "\t", 3)
		if len(f) != 3 {
			continue
		}
		added, _ := strconv.Atoi(f[0])
		removed, _ := strconv.Atoi(f[1])
		files = append(files, devapi.Changed{Path: f[2], Added: added, Removed: removed})
	}
	fresh, _ := s.d.git(ctx, k.Dir, "diff", "--name-only", "--diff-filter=A", "--no-renames", "-z", s.d.since(ctx, k))
	added := strings.Split(fresh, "\x00")
	for i := range files {
		files[i].Fresh = slices.Contains(added, files[i].Path)
	}
	others, _ := s.d.git(ctx, k.Dir, "ls-files", "--others", "--exclude-standard", "-z")
	for name := range strings.SplitSeq(others, "\x00") {
		if name == "" || len(files) >= 500 {
			continue
		}
		files = append(files, devapi.Changed{Path: name, Added: lineCount(filepath.Join(k.Dir, name)), Fresh: true})
	}
	return files, nil
}

// since is the commit a session's changes are counted from: where its branch left the default
// one, so that what a rebase brought in is not the session's.
func (d *Daemon) since(ctx context.Context, k kept) string {
	if base, err := d.git(ctx, k.Dir, "merge-base", "HEAD", "origin/HEAD"); err == nil && k.New {
		return base
	}
	return k.Base
}

func lineCount(path string) int {
	info, err := os.Stat(path)
	if err != nil || info.Size() > 1<<20 {
		return 0
	}
	data, err := os.ReadFile(path)
	if err != nil || strings.ContainsRune(string(data[:min(len(data), 8000)]), 0) {
		return 0
	}
	n := strings.Count(string(data), "\n")
	if len(data) > 0 && data[len(data)-1] != '\n' {
		n++
	}
	return n
}

// changes is every changed file, line by line.
func (d *Daemon) changes(w http.ResponseWriter, r *http.Request) error {
	s, err := d.session(r.PathValue("id"))
	if err != nil {
		return err
	}
	k := s.now()
	out := []devapi.FileDiff{}
	if k.Base == "" {
		return ok(w, map[string]any{"files": out, "pushed": true})
	}
	files, err := s.changedFiles(r.Context(), k)
	if err != nil {
		return err
	}
	since := d.since(r.Context(), k)
	for i, f := range files {
		if i >= 200 {
			break
		}
		one := devapi.FileDiff{Path: f.Path, Added: f.Added, Removed: f.Removed}
		text, _ := d.git(r.Context(), k.Dir, "diff", "--no-color", "--no-ext-diff", "--no-renames", since, "--", f.Path)
		if text == "" && f.Fresh {
			data, _ := os.ReadFile(filepath.Join(k.Dir, f.Path))
			if len(data) < 1<<18 {
				one.Lines = lines("+", string(data))
			}
		} else {
			one.Lines = gitDiff(text)
		}
		if one.Lines == nil {
			one.Lines = []devapi.DiffLine{}
		}
		out = append(out, one)
	}
	lost := s.loses(r.Context())
	return ok(w, map[string]any{"files": out, "pushed": lost.Commits == 0 && lost.Files == 0})
}

// gitDiff is a file's diff without git's own heading, each piece under its place.
func gitDiff(text string) []devapi.DiffLine {
	_, text, ok := strings.Cut(text, "\n@@")
	if !ok {
		return nil
	}
	var out []devapi.DiffLine
	for line := range strings.Lines("@@" + text) {
		line = strings.TrimRight(line, "\r\n")
		switch {
		case strings.HasPrefix(line, "@@"):
			out = append(out, devapi.DiffLine{"@", line})
		case line == "" || line[0] == '\\':
		default:
			out = append(out, devapi.DiffLine{line[:1], line[1:]})
		}
		if len(out) >= 4*diffMost {
			return append(out, devapi.DiffLine{"@", "…"})
		}
	}
	return out
}

// Uploads

func (d *Daemon) uploads() string { return filepath.Join(d.o.Data, "uploads") }

// uploadURL is where a page finds an uploaded file.
func uploadURL(name string) string { return devapi.Version + "/uploads/" + name }

var uploadName = regexp.MustCompile(`^[0-9a-f]{8}-[A-Za-z0-9._-]{1,80}$`)

// uploaded are the files of what a page calls them: an id, or an address that ends with one.
func (d *Daemon) uploaded(ids []string) []string {
	var out []string
	for _, id := range ids {
		id = id[strings.LastIndexByte(id, '/')+1:]
		if uploadName.MatchString(id) {
			out = append(out, filepath.Join(d.uploads(), id))
		}
	}
	return out
}

const uploadMost = 50 << 20

func (d *Daemon) upload(w http.ResponseWriter, r *http.Request) error {
	name := regexp.MustCompile(`[^A-Za-z0-9._-]+`).ReplaceAllString(filepath.Base(cmp.Or(r.URL.Query().Get("name"), "file")), "-")
	name = strings.TrimLeft(name, "-.")
	if ext := filepath.Ext(name); len(name) > 70 {
		name = name[:max(1, 70-len(ext))] + ext
	}
	id := newID()[:8] + "-" + cmp.Or(name, "file")
	if err := os.MkdirAll(d.uploads(), 0o700); err != nil {
		return err
	}
	f, err := os.OpenFile(filepath.Join(d.uploads(), id), os.O_CREATE|os.O_EXCL|os.O_WRONLY, 0o600)
	if err != nil {
		return err
	}
	n, err := io.Copy(f, io.LimitReader(r.Body, uploadMost+1))
	if cerr := f.Close(); err == nil {
		err = cerr
	}
	if n > uploadMost {
		err = wrong("Files up to 50 MB can be sent.")
	}
	if err != nil {
		_ = os.Remove(f.Name())
		return err
	}
	return ok(w, map[string]string{"id": id})
}

func (d *Daemon) uploadedFile(w http.ResponseWriter, r *http.Request) error {
	id := r.PathValue("id")
	if !uploadName.MatchString(id) {
		return gone("The file")
	}
	return serveFile(w, r, filepath.Join(d.uploads(), id), "The file")
}

// serveFile gives a file that never changes, as nothing a browser would run.
func serveFile(w http.ResponseWriter, r *http.Request, path, what string) error {
	f, err := os.Open(path)
	if err != nil {
		return gone(what)
	}
	defer f.Close() //nolint:errcheck // only read
	info, err := f.Stat()
	if err != nil {
		return err
	}
	h := w.Header()
	kind := mime.TypeByExtension(filepath.Ext(path))
	if !strings.HasPrefix(kind, "image/") && !strings.HasPrefix(kind, "video/") {
		kind = "application/octet-stream"
	}
	h.Set("Content-Type", kind)
	h.Set("X-Content-Type-Options", "nosniff")
	h.Set("Content-Security-Policy", "default-src 'none'; style-src 'unsafe-inline'; sandbox")
	h.Set("Cache-Control", "private, max-age=31536000, immutable")
	http.ServeContent(w, r, "", info.ModTime(), f)
	return nil
}

// shown are the pictures of a message as the page sent them.
func (s *session) shown(id string, found []string) []string {
	s.mu.Lock()
	defer s.mu.Unlock()
	if sent := s.pictures[id]; len(sent) > 0 {
		return sent
	}
	return found
}

// What /, @ and the palette find

var builtIn = map[string][]devapi.Command{
	devapi.Claude: {
		{Name: "compact", About: "Shorten what it remembers"}, {Name: "clear", About: "Start again in this session"},
		{Name: "review", About: "Read the changes with fresh eyes"}, {Name: "context", About: "What fills its memory"},
	},
	devapi.Codex: {
		{Name: "compact", About: "Shorten what it remembers"}, {Name: "review", About: "Read the changes with fresh eyes"},
	},
	devapi.OpenCode: {
		{Name: "compact", About: "Shorten what it remembers"}, {Name: "init", About: "Write what an agent should know of this repository"},
	},
}

// commands are an agent's own and every skill it has, with a line on each.
func (d *Daemon) commands(k kept) []devapi.Command {
	out := slices.Clone(builtIn[k.Agent])
	seen := map[string]bool{}
	for _, c := range out {
		seen[c.Name] = true
	}
	skills := map[string][]string{devapi.Claude: {".claude/skills"}, devapi.Codex: {".agents/skills"}, devapi.OpenCode: {".claude/skills", ".agents/skills"}}[k.Agent]
	for _, base := range []string{k.Dir, d.o.Home} {
		for _, at := range skills {
			files, _ := filepath.Glob(filepath.Join(base, at, "*", "SKILL.md"))
			for _, file := range files {
				name, about := front(file)
				if name = cmp.Or(name, filepath.Base(filepath.Dir(file))); !seen[name] {
					seen[name] = true
					out = append(out, devapi.Command{Name: name, About: firstSentence(about)})
				}
			}
		}
		if k.Agent == devapi.Claude {
			files, _ := filepath.Glob(filepath.Join(base, ".claude", "commands", "*.md"))
			for _, file := range files {
				if name := strings.TrimSuffix(filepath.Base(file), ".md"); !seen[name] {
					_, about := front(file)
					seen[name] = true
					out = append(out, devapi.Command{Name: name, About: firstSentence(about)})
				}
			}
		}
	}
	return out
}

func front(file string) (name, about string) {
	data, err := os.ReadFile(file)
	if err != nil {
		return "", ""
	}
	text, ok := strings.CutPrefix(string(data), "---\n")
	if !ok {
		return "", ""
	}
	text, _, _ = strings.Cut(text, "\n---")
	for line := range strings.Lines(text) {
		key, v, _ := strings.Cut(line, ":")
		v = strings.Trim(strings.TrimSpace(v), `"'`)
		switch key {
		case "name":
			name = v
		case "description":
			about = v
		}
	}
	return name, about
}

func firstSentence(s string) string {
	if i := strings.Index(s, ". "); i > 0 {
		s = s[:i]
	}
	return short(strings.TrimSuffix(s, "."), 90)
}

// find is what @ in a message and the palette look through: files and folders of a session's
// copy, and docs. The best match is first.
func (d *Daemon) find(w http.ResponseWriter, r *http.Request) error {
	q := strings.ToLower(strings.TrimSpace(r.URL.Query().Get("q")))
	type hit struct {
		f     devapi.Found
		score int
	}
	var hits []hit
	if id := r.URL.Query().Get("session"); id != "" {
		s, err := d.session(id)
		if err != nil {
			return err
		}
		k := s.now()
		if k.Repo != "" {
			text, err := d.git(r.Context(), k.Dir, "ls-files", "--cached", "--others", "--exclude-standard", "-z")
			if err != nil {
				return err
			}
			folders := map[string]bool{}
			for path := range strings.SplitSeq(text, "\x00") {
				if path == "" {
					continue
				}
				for dir := filepath.Dir(path); dir != "." && !folders[dir]; dir = filepath.Dir(dir) {
					folders[dir] = true
					if n := score(q, dir); n > 0 {
						hits = append(hits, hit{devapi.Found{Kind: "folder", Name: filepath.Base(dir) + "/", Where: up(dir), Value: "@" + dir + "/"}, n - 1})
					}
				}
				if n := score(q, path); n > 0 {
					hits = append(hits, hit{devapi.Found{Kind: "file", Name: filepath.Base(path), Where: up(path), Value: "@" + path}, n})
				}
			}
		}
	}
	for _, doc := range d.docs.all() {
		if n := score(q, doc.Title); n > 0 {
			hits = append(hits, hit{devapi.Found{Kind: "doc", Name: doc.Title, Where: cmp.Or(doc.Repo, "docs"), Value: "[[" + doc.Title + "]]"}, n})
		}
	}
	slices.SortStableFunc(hits, func(a, b hit) int {
		return cmp.Or(b.score-a.score, len(a.f.Value)-len(b.f.Value), strings.Compare(a.f.Value, b.f.Value))
	})
	out := []devapi.Found{}
	for _, h := range hits[:min(len(hits), 20)] {
		out = append(out, h.f)
	}
	return ok(w, out)
}

func up(path string) string {
	if dir := filepath.Dir(path); dir != "." {
		return dir
	}
	return ""
}

// score is how well a path or a title matches: its name's beginning, its name, a word of it, all
// letters in their order. 0 is not at all.
func score(q, path string) int {
	if q == "" {
		return 1
	}
	path = strings.ToLower(path)
	name := filepath.Base(path)
	switch {
	case name == q || strings.TrimSuffix(name, filepath.Ext(name)) == q:
		return 100
	case strings.HasPrefix(name, q):
		return 80
	case strings.Contains(name, q):
		return 60
	case strings.Contains(path, q):
		return 40
	}
	i := 0
	for _, r := range path {
		if i < len(q) && r == rune(q[i]) {
			i++
		}
	}
	if i == len(q) {
		return 10
	}
	return 0
}

// History

func (d *Daemon) history(w http.ResponseWriter, r *http.Request) error {
	if q := strings.TrimSpace(r.URL.Query().Get("q")); q != "" {
		return d.historyFind(w, r, q)
	}
	rows, err := d.db.QueryContext(r.Context(), `SELECT cards.body, sessions.id IS NULL FROM cards LEFT JOIN sessions ON sessions.id = cards.id ORDER BY cards.ended DESC LIMIT 1000`)
	if err != nil {
		return err
	}
	defer rows.Close() //nolint:errcheck // read to its end
	out := []devapi.Ended{}
	for rows.Next() {
		var data string
		var c devapi.Ended
		var past bool
		if err := rows.Scan(&data, &past); err != nil {
			return err
		}
		if decode(data, &c) {
			c.Gone = past
			out = append(out, c)
		}
	}
	if err := rows.Err(); err != nil {
		return err
	}
	return ok(w, out)
}

// historyFind is the ended sessions whose words have every word of q.
func (d *Daemon) historyFind(w http.ResponseWriter, r *http.Request, q string) error {
	query, args := `SELECT session FROM words WHERE 1`, []any{}
	for _, word := range strings.Fields(q) {
		query += ` AND text LIKE ? ESCAPE '\'`
		args = append(args, "%"+strings.NewReplacer(`\`, `\\`, "%", `\%`, "_", `\_`).Replace(word)+"%")
	}
	rows, err := d.db.QueryContext(r.Context(), query+` LIMIT 500`, args...)
	if err != nil {
		return err
	}
	defer rows.Close() //nolint:errcheck // read to its end
	ids := []string{}
	for rows.Next() {
		var id string
		if err := rows.Scan(&id); err != nil {
			return err
		}
		ids = append(ids, id)
	}
	if err := rows.Err(); err != nil {
		return err
	}
	return ok(w, ids)
}

func sortModels(models []devapi.Model) {
	slices.SortFunc(models, func(a, b devapi.Model) int {
		return cmp.Or(strings.Compare(a.About, b.About), strings.Compare(a.Name, b.Name))
	})
}

// where says of a step that ran elsewhere where that was: the command itself says it, or a line of
// `qa`, which stands before or after what the command printed.
func where(t *devapi.Tool) {
	t.Where = there(t.Arg)
	for _, m := range ran.FindAllStringSubmatch(t.Out, -1) {
		t.Where = map[string]string{onGitHub: onGitHub, onMac: onMac}[m[1]]
	}
	if rest, ok := strings.CutPrefix(t.Arg, "qa run -- "); ok {
		t.Arg = rest
	}
}

var ran = regexp.MustCompile(`(?m)^qa: on (github|mac|devbox)\b`)

// hires are the commands that work on a machine of GitHub's by themselves.
var hires = regexp.MustCompile(`(?:^|[\s;&|(])standards\s+(?:(machine)\s+(?:run|start|up|open|get)\b(\s+--mac\b)?|iphone\s+open\b)`)

func there(command string) string {
	switch m := hires.FindStringSubmatch(command); {
	case strings.HasPrefix(command, "mac "):
		return onMac
	case m == nil:
		return ""
	case m[1] == "" || m[2] != "":
		return onMac
	}
	return onGitHub
}

var docCommand = regexp.MustCompile(`^devbox doc (\w+)(?: (\S+))?`)

// docStep shows a step that works on a doc as what it does with it.
func docStep(t devapi.Tool) (devapi.Tool, bool) {
	m := docCommand.FindStringSubmatch(t.Arg)
	if m == nil {
		return t, false
	}
	switch m[1] {
	case "read":
		t.Name = "Read"
	case "new":
		t.Name = "Write"
	case "edit", "reply", "restore":
		t.Name = "Edit"
	default:
		return t, false
	}
	return t, true
}
