package devrexd

import (
	"regexp"
	"strings"
)

// block is one element of an artifact: its own lines as they stand in the file, and what they are.
type block struct {
	ID   string
	Raw  string
	Gap  int // empty lines after it
	Kind string

	MD    string
	Done  bool
	Rows  [][]string
	Nodes []docNode
	Lang  string
	Src   string
}

type docNode struct {
	Name string `json:"name"`
	Tone string `json:"tone,omitempty"`
}

var (
	mdHeading = regexp.MustCompile(`^(#{1,6})\s+(.*?)\s*#*$`)
	mdTask    = regexp.MustCompile(`^\s*[-*+]\s+\[([ xX])\]\s+(.*)$`)
	mdItem    = regexp.MustCompile(`^(\s*)(?:[-*+]|\d+[.)])\s+(.*)$`)
	mdRule    = regexp.MustCompile(`^\s*(?:(?:-\s*){3,}|(?:\*\s*){3,}|(?:_\s*){3,})$`)
	mdImage   = regexp.MustCompile(`^!\[([^\]]*)\]\(([^)\s]+)[^)]*\)$`)
	mdFence   = regexp.MustCompile("^\\s*(```+|~~~+)\\s*([\\w+-]*)")
	mdHTML    = regexp.MustCompile(`^<(?:!--|/?[a-zA-Z])`)
	mdTable   = regexp.MustCompile(`^\s*\|?\s*:?-{2,}:?\s*(?:\|\s*:?-{2,}:?\s*)*\|?\s*$`)
)

// parse takes an artifact apart into its elements. Joined again they are the same text.
func parse(text string) (head int, blocks []block) {
	lines := strings.Split(strings.ReplaceAll(text, "\r\n", "\n"), "\n")
	if n := len(lines); n > 0 && lines[n-1] == "" {
		lines = lines[:n-1]
	}
	i := 0
	for i < len(lines) && strings.TrimSpace(lines[i]) == "" {
		i++
		head++
	}
	for i < len(lines) {
		from := i
		b := element(lines, &i)
		b.Raw = strings.Join(lines[from:i], "\n")
		for i < len(lines) && strings.TrimSpace(lines[i]) == "" {
			i++
			b.Gap++
		}
		blocks = append(blocks, b)
	}
	return head, blocks
}

func element(lines []string, i *int) block {
	line := lines[*i]
	*i++
	if m := mdFence.FindStringSubmatch(line); m != nil {
		var code []string
		for *i < len(lines) {
			l := lines[*i]
			*i++
			if strings.HasPrefix(strings.TrimSpace(l), m[1]) {
				break
			}
			code = append(code, l)
		}
		b := block{Kind: "code", Lang: m[2], MD: strings.Join(code, "\n")}
		if m[2] == "mermaid" {
			if b.Nodes = drawing(code); len(b.Nodes) > 0 {
				b.Kind = "drawing"
			}
		}
		return b
	}
	if m := mdHeading.FindStringSubmatch(line); m != nil {
		return block{Kind: []string{"h1", "h2", "h3"}[min(len(m[1]), 3)-1], MD: m[2]}
	}
	if mdRule.MatchString(line) {
		return block{Kind: "rule"}
	}
	if m := mdImage.FindStringSubmatch(strings.TrimSpace(line)); m != nil {
		return block{Kind: "image", MD: m[1], Src: m[2]}
	}
	if m := mdTask.FindStringSubmatch(line); m != nil {
		return block{Kind: "task", MD: more1(lines, i, m[2]), Done: m[1] != " "}
	}
	if m := mdItem.FindStringSubmatch(line); m != nil {
		return block{Kind: "li", MD: more1(lines, i, m[2])}
	}
	if strings.HasPrefix(line, ">") {
		text := []string{strings.TrimSpace(strings.TrimPrefix(line, ">"))}
		for *i < len(lines) && strings.HasPrefix(lines[*i], ">") {
			text = append(text, strings.TrimSpace(strings.TrimPrefix(lines[*i], ">")))
			*i++
		}
		return block{Kind: "quote", MD: strings.Join(text, "\n")}
	}
	if strings.Contains(line, "|") && *i < len(lines) && mdTable.MatchString(lines[*i]) && strings.Contains(lines[*i], "-") {
		rows := [][]string{cells(line)}
		*i++
		for *i < len(lines) && strings.Contains(lines[*i], "|") && strings.TrimSpace(lines[*i]) != "" {
			rows = append(rows, cells(lines[*i]))
			*i++
		}
		return block{Kind: "table", Rows: rows}
	}
	if mdHTML.MatchString(line) {
		for *i < len(lines) && strings.TrimSpace(lines[*i]) != "" {
			*i++
		}
		return block{Kind: "html"}
	}
	text := []string{line}
	for *i < len(lines) && !begins(lines, *i) {
		text = append(text, lines[*i])
		*i++
	}
	return block{Kind: "p", MD: strings.Join(text, "\n")}
}

// more1 is the rest of a list's item: lines under it that are indented, and begin no other.
func more1(lines []string, i *int, first string) string {
	text := first
	for *i < len(lines) {
		l := lines[*i]
		if strings.TrimSpace(l) == "" || !strings.HasPrefix(l, "  ") && !strings.HasPrefix(l, "\t") || begins(lines, *i) {
			break
		}
		text += "\n" + strings.TrimSpace(l)
		*i++
	}
	return text
}

func begins(lines []string, i int) bool {
	l := lines[i]
	return strings.TrimSpace(l) == "" || mdHeading.MatchString(l) || mdItem.MatchString(l) || mdFence.MatchString(l) || mdRule.MatchString(l) || strings.HasPrefix(l, ">") ||
		mdImage.MatchString(strings.TrimSpace(l)) || strings.Contains(l, "|") && i+1 < len(lines) && mdTable.MatchString(lines[i+1])
}

func cells(line string) []string {
	line = strings.TrimSuffix(strings.TrimPrefix(strings.TrimSpace(line), "|"), "|")
	var out []string
	var cell strings.Builder
	for i := 0; i < len(line); i++ {
		switch {
		case line[i] == '\\' && i+1 < len(line) && line[i+1] == '|':
			cell.WriteByte('|')
			i++
		case line[i] == '|':
			out = append(out, strings.TrimSpace(cell.String()))
			cell.Reset()
		default:
			cell.WriteByte(line[i])
		}
	}
	return append(out, strings.TrimSpace(cell.String()))
}

var (
	mermaidNode  = regexp.MustCompile(`([A-Za-z_][\w-]*)\s*(?:\[\(|\(\[|\[\[|\(\(|[\[({>])"?([^\])}"|]+)"?[\])}]+(?::::(\w+))?`)
	mermaidArrow = regexp.MustCompile(`\s*(?:--+>|==+>|-\.+->|---)(?:\|[^|]*\|)?\s*`)
)

// drawing is the row of boxes a simple Mermaid flowchart is: enough for the page to draw it
// itself, in its own look. Anything else is shown as its code.
func drawing(lines []string) []docNode {
	if len(lines) == 0 || !regexp.MustCompile(`^\s*(?:graph|flowchart)\b`).MatchString(lines[0]) {
		return nil
	}
	names, order, tones := map[string]string{}, []string{}, map[string]string{}
	see := func(id string) {
		if _, ok := names[id]; !ok {
			names[id] = id
			order = append(order, id)
		}
	}
	for _, line := range lines[1:] {
		line = strings.TrimSuffix(strings.TrimSpace(line), ";")
		if line == "" || strings.HasPrefix(line, "%%") || strings.HasPrefix(line, "classDef") || strings.HasPrefix(line, "style") {
			continue
		}
		if strings.HasPrefix(line, "subgraph") || line == "end" {
			return nil
		}
		for _, part := range mermaidArrow.Split(line, -1) {
			part = strings.TrimSpace(part)
			if m := mermaidNode.FindStringSubmatch(part); m != nil {
				see(m[1])
				names[m[1]] = strings.TrimSpace(m[2])
				tones[m[1]] = m[3]
			} else if regexp.MustCompile(`^[\w-]+$`).MatchString(part) {
				see(part)
			} else if part != "" {
				return nil
			}
		}
	}
	if len(order) > 8 {
		return nil
	}
	var out []docNode
	for _, id := range order {
		n := docNode{Name: names[id]}
		if t := tones[id]; t == "g" || t == "l" || t == "a" {
			n.Tone = t
		}
		out = append(out, n)
	}
	return out
}

func join(head int, blocks []block) string {
	var b strings.Builder
	b.WriteString(strings.Repeat("\n", head))
	for _, x := range blocks {
		b.WriteString(x.Raw)
		b.WriteString(strings.Repeat("\n", x.Gap+1))
	}
	return b.String()
}

// keepIDs gives the elements of a changed artifact the ids they had: those that stand as they stood
// first, and between them those in the same place.
func keepIDs(old, now []block, fresh func() string) {
	n, m := len(old), len(now)
	table := make([][]int, n+1)
	for i := range table {
		table[i] = make([]int, m+1)
	}
	for i := n - 1; i >= 0; i-- {
		for j := m - 1; j >= 0; j-- {
			if old[i].Raw == now[j].Raw {
				table[i][j] = table[i+1][j+1] + 1
			} else {
				table[i][j] = max(table[i+1][j], table[i][j+1])
			}
		}
	}
	i, j := 0, 0
	pair := func(toI, toJ int) {
		for i < toI && j < toJ {
			// A new element of another kind in front of a changed one is a new one.
			if toJ-j > toI-i && !alike(old[i], now[j]) {
				j++
				continue
			}
			now[j].ID = old[i].ID
			i++
			j++
		}
		i, j = toI, toJ
	}
	for a, b := 0, 0; ; {
		for a < n && b < m && old[a].Raw != now[b].Raw {
			if table[a+1][b] >= table[a][b+1] {
				a++
			} else {
				b++
			}
		}
		if a >= n || b >= m {
			break
		}
		pair(a, b)
		now[b].ID = old[a].ID
		a++
		b++
		i, j = a, b
	}
	pair(n, m)
	used := map[string]bool{}
	for k := range now {
		if now[k].ID == "" || used[now[k].ID] {
			now[k].ID = fresh()
		}
		used[now[k].ID] = true
	}
}

// alike says that two elements are likely one that was changed.
func alike(a, b block) bool {
	if a.Kind != b.Kind {
		return false
	}
	wa, wb := strings.Fields(a.MD), map[string]bool{}
	for _, w := range strings.Fields(b.MD) {
		wb[w] = true
	}
	same := 0
	for _, w := range wa {
		if wb[w] {
			same++
		}
	}
	return len(wa) == 0 || same*3 >= len(wa)
}

// shapeOf is an element as the page reads it.
func (b block) shapeOf() map[string]any {
	out := map[string]any{"id": b.ID, "t": b.Kind}
	switch b.Kind {
	case "task":
		out["md"], out["done"] = b.MD, b.Done
	case "table":
		out["rows"] = b.Rows
	case "drawing":
		out["nodes"], out["code"] = b.Nodes, b.MD
	case "code":
		out["code"], out["lang"] = b.MD, b.Lang
	case "image":
		out["src"], out["alt"] = b.Src, b.MD
	case "html":
		out["html"] = b.Raw
	case "rule":
	default:
		out["md"] = b.MD
	}
	return out
}
