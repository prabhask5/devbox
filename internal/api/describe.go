package api

import (
	"encoding/json"
	"net/http"
	"reflect"
	"regexp"
	"slices"
	"strings"
	"sync"

	"github.com/prabhask5/devbox/internal/devapi"
)

// The API's own description, at openapi.json: every route, who may ask for it, what it takes and
// what it answers. The shapes are read off the Go types that write them; those that are put together
// where they are written stand below. A test holds the list to the routes there are.

// APIVersion is what `instance` says. It goes up when a client that knows this one would break.
const APIVersion = 1

func (a *API) getInstance(w http.ResponseWriter, r *http.Request) {
	code, err := a.passcode(r.Context())
	if err != nil {
		a.failed(w, r, err)
		return
	}
	key, err := a.hasPasskey(r.Context())
	if err != nil {
		a.failed(w, r, err)
		return
	}
	push, err := a.pushPublic(r.Context())
	if err != nil {
		a.failed(w, r, err)
		return
	}
	devapi.Write(w, http.StatusOK, devapi.Instance{
		Name: "DevRex", Version: a.o.Version, APIVersion: APIVersion, Configured: key || code.hash != "", Power: a.o.Devbox.Power().State, PushKey: push,
		Proof: []string{"passcode"},
	})
}

func (a *API) getDescription(w http.ResponseWriter, _ *http.Request) {
	w.Header().Set("Cache-Control", "no-cache")
	devapi.Write(w, http.StatusOK, a.describe())
}

type (
	block struct {
		ID    string     `json:"id"`
		T     string     `json:"t" one:"h1 h2 h3 p li quote task table drawing code image html rule"`
		MD    string     `json:"md,omitempty"`
		Done  bool       `json:"done,omitempty"`
		Rows  [][]string `json:"rows,omitempty"`
		Code  string     `json:"code,omitempty"`
		Lang  string     `json:"lang,omitempty"`
		Src   string     `json:"src,omitempty"`
		Alt   string     `json:"alt,omitempty"`
		HTML  string     `json:"html,omitempty"`
		Nodes []struct {
			Name string `json:"name"`
			Tone string `json:"tone,omitempty"`
		} `json:"nodes,omitempty"`
	}
	artifactInfo struct {
		ID       string  `json:"id"`
		Title    string  `json:"title"`
		Repo     string  `json:"repo"`
		By       string  `json:"by" one:"you cc cx oc"`
		Changed  int64   `json:"changed"`
		Comments int     `json:"comments"`
		Pinned   bool    `json:"pinned"`
		Top      []block `json:"top"`
		Deleted  int64   `json:"deleted,omitempty"`
	}
	artifactList struct {
		List    []artifactInfo `json:"list"`
		Bin     []artifactInfo `json:"bin"`
		Waiting int            `json:"waiting,omitempty"`
	}
	artifactNote struct {
		ID      string `json:"id"`
		Block   string `json:"block"`
		Words   string `json:"words,omitempty"`
		Text    string `json:"text"`
		State   string `json:"state,omitempty" one:"draft sent done"`
		Answer  string `json:"answer,omitempty"`
		Reply   string `json:"reply,omitempty"`
		Session string `json:"session,omitempty"`
	}
	artifactWhole struct {
		artifactInfo
		Blocks   []block        `json:"blocks"`
		Markdown string         `json:"markdown"`
		Notes    []artifactNote `json:"comments_"`
		Versions []struct {
			N    int    `json:"n"`
			By   string `json:"by"`
			Note string `json:"note"`
			At   int64  `json:"at"`
			Blob string `json:"blob"`
		} `json:"versions"`
		Sessions []struct {
			ID    string `json:"id"`
			Title string `json:"title"`
			Agent string `json:"agent"`
			About string `json:"about"`
		} `json:"sessions"`
		Writing string   `json:"writing,omitempty"`
		Reading bool     `json:"reading"`
		Kept    []string `json:"kept"`
	}
	loadNow struct {
		Memory struct {
			Total int64 `json:"total"`
			Parts []struct {
				Name  string `json:"name"`
				Bytes int64  `json:"bytes"`
				Kind  string `json:"kind" one:"session leftover system"`
			} `json:"parts"`
		} `json:"memory"`
		CPUs int     `json:"cpus"`
		CPU  float64 `json:"cpu"`
		Disk struct {
			Used  int64 `json:"used"`
			Total int64 `json:"total"`
		} `json:"disk"`
		Awake   string  `json:"awake,omitempty"`
		History []int64 `json:"history"`
		Keeping []struct {
			ID       string `json:"id"`
			Name     string `json:"name"`
			Why      string `json:"why"`
			Leftover bool   `json:"leftover"`
			Agent    bool   `json:"agent,omitempty"`
			Kept     bool   `json:"kept,omitempty"`
			Bytes    int64  `json:"bytes"`
		} `json:"keeping"`
		Room int `json:"room"`
	}
	settingsAll struct {
		Notify struct {
			Needs  string `json:"needs" one:"now batched off"`
			System string `json:"system" one:"now batched off"`
			Power  string `json:"power" one:"now batched off"`
		} `json:"notify"`
		Start struct {
			Agent string `json:"agent" one:"last cc cx oc"`
		} `json:"start"`
		Models struct {
			CC string `json:"cc"`
			CX string `json:"cx"`
			OC string `json:"oc"`
		} `json:"models"`
		Efforts struct {
			CC string `json:"cc"`
			CX string `json:"cx"`
			OC string `json:"oc"`
		} `json:"efforts"`
		Keys     []string `json:"keys"`
		Look     string   `json:"look" one:"system night day"`
		Zone     string   `json:"zone"`
		Passcode bool     `json:"passcode"`
		Digits   int      `json:"digits"`
		Version  string   `json:"version"`
	}
	reposNow struct {
		Repos []struct {
			Name  string `json:"name"`
			State string `json:"state"`
			Kept  bool   `json:"kept,omitempty"`
		} `json:"repos"`
		Artifacts *struct {
			Name    string `json:"name"`
			Waiting int    `json:"waiting"`
		} `json:"artifactsRepo"`
	}
	connectionNow struct {
		ID      string `json:"id"`
		Name    string `json:"name"`
		State   string `json:"state" one:"in out"`
		BuiltIn string `json:"builtIn,omitempty"`
	}
	changesNow struct {
		Files  []devapi.FileDiff `json:"files"`
		Pushed bool              `json:"pushed"` // all of it is on GitHub
	}
	idOf struct {
		ID string `json:"id"`
	}
	urlOf struct {
		URL string `json:"url"`
	}
	textOf struct {
		Text string `json:"text"`
	}
	nameOf struct {
		Name string `json:"name"`
	}
	lookOf struct {
		Look string `json:"look"`
	}
	chosenModel struct {
		Model  string `json:"model"`
		Effort string `json:"effort"`
	}
	sendMessage struct {
		ID     string   `json:"id"`
		Text   string   `json:"text"`
		Images []string `json:"images,omitempty"`
		Plan   bool     `json:"plan,omitempty"`
	}
	giveAnswer struct {
		Ask     string     `json:"ask"`
		Answers [][]string `json:"answers"`
	}
	nothing struct{}
	// withProof goes beside what a route takes, where a token asks for what it may not do alone. A
	// browser leaves it out.
	withProof struct {
		Proof *struct {
			Passcode string `json:"passcode"`
		} `json:"proof,omitempty"`
	}
)

// inSession are the paths that devbox's own commands use inside a session; they pass here because
// devrexd has one door.
const inSession = "Used by devbox's own commands inside a session."

type operation struct {
	about   string
	in, out any
	or      any    // what it answers with instead, where `about` says when
	query   string // names of its parameters, with what each is: "after: the last number seen"
	kind    string // what it answers with when that is not JSON
	proof   bool   // a token needs the passcode with it, as `proof`
}

var described = map[string]operation{
	"GET instance":     {about: "What is at this address. Needs nothing.", out: devapi.Instance{}},
	"GET openapi.json": {about: "This description.", out: map[string]any{}},
	"GET health":       {about: "How the gateway and devbox stand, for a monitor.", kind: "text/plain"},
	"GET me":           {about: "Who asks. With `gate` nobody is in, and it says what lets them.", out: devapi.Me{}},

	"POST auth/passcode": {about: "Signs in with the passcode.", in: struct {
		Passcode string `json:"passcode"`
	}{}, out: devapi.Me{}},
	"PUT auth/passcode": {proof: true, about: "Chooses the passcode, 6 to 12 digits; `was` is the one there is, from a browser.", in: givenPasscode{}, out: devapi.Me{}},
	"POST auth/passcode/check": {proof: true, about: "Whether a passcode is the right one.", in: struct {
		Passcode string `json:"passcode"`
	}{}, out: nothing{}},
	"POST auth/passcode/later":  {about: "Not to be asked for a passcode again, where there is none.", out: nothing{}},
	"GET auth/passkey":          {about: "A challenge for a passkey, and the ids there are.", out: map[string]any{}},
	"POST auth/passkey":         {about: "Signs in with a passkey's answer.", in: map[string]any{}, out: devapi.Me{}},
	"PUT auth/passkey":          {about: "Adds a passkey.", in: map[string]any{}, out: nothing{}},
	"GET auth/passkeys":         {about: "The passkeys.", out: []devapi.Passkey{}},
	"DELETE auth/passkeys/{id}": {proof: true, about: "Removes a passkey.", out: nothing{}},
	"GET auth/link/{key}":       {about: "What became of a link of the server's: new, open, used or gone.", out: map[string]string{}},
	"POST auth/link/{key}":      {about: "Opens a link of the server's.", out: devapi.Me{}},
	"POST auth/ticket": {about: "An address that signs this device in at the editor's.", in: struct {
		Next string `json:"next"`
	}{}, out: urlOf{}},
	"POST auth/out":            {proof: true, about: "Signs this device out. For a token: stops it.", out: nothing{}},
	"POST auth/out/everywhere": {proof: true, about: "Signs every device out. Tokens go on working.", out: nothing{}},

	"GET devices":         {about: "The devices that are signed in, this one first.", out: []devapi.Device{}},
	"POST devices":        {proof: true, about: "A link that lets one more device in, once, for ten minutes.", out: urlOf{}},
	"DELETE devices/{id}": {proof: true, about: "Signs a device out.", out: nothing{}},
	"GET tokens":          {about: "The tokens of this API.", out: []devapi.Token{}},
	"POST tokens":         {proof: true, about: "Makes a token. The answer is the only time it is shown.", in: nameOf{}, out: devapi.NewToken{}},
	"DELETE tokens/{id}":  {proof: true, about: "Stops a token, and ends what it has open.", out: nothing{}},

	"GET power":        {about: "Whether devbox is there, and what it does on the way. Needs nothing; signed in it says more.", out: devapi.Power{}},
	"GET power/log":    {about: "Every sleep and wake kept, the newest first.", out: []devapi.PowerNote{}},
	"POST power/wake":  {about: "Wakes devbox. Only for a person's own press.", out: nothing{}},
	"POST power/sleep": {about: "Puts devbox to sleep.", out: nothing{}},
	"POST power/stay":  {about: "Calls off a sleep that was announced, and says whether it did.", out: stayed{}, query: "sleeps: only the sleep announced for this moment (`sleeps` of `GET power`); a later one is left as it is, and nothing is ever woken for it"},

	"GET live": {
		about: "Server-sent events. `ready` at once (Ready), then a `change` (Change) for whatever changes, whose `names` are the paths to read again, and a comment every 20 seconds. After 45 seconds of silence, connect again, with the last `n` as `after`.",
		out:   devapi.Change{}, query: "after: the last number seen; what came since is told again", kind: "text/event-stream",
	},
	"PUT live/{line}": {about: "What is on the client's screen (`/sessions/{id}`, `/`, or nothing): no notification is sent about that. `line` is what `ready` said.", in: lookOf{}, out: nothing{}},

	"GET settings":   {about: "The settings the gateway keeps.", out: settingsAll{}},
	"PATCH settings": {about: "Changes some of `notify`, `start`, `models`, `efforts`, `keys`, `look` and `zone`, each as a whole.", in: map[string]any{}, out: nothing{}},

	"GET push":       {about: "The key a browser subscribes to notifications with.", out: map[string]string{}},
	"PUT push":       {about: "Sends notifications to this browser.", in: map[string]any{}, out: nothing{}},
	"DELETE push":    {about: "Sends none to it any more.", out: nothing{}},
	"POST push/test": {about: "Sends one to this device, a browser or the iPhone of an app, and answers whether its push service took it.", out: nothing{}},
	"POST push/app": {
		about: "An iPhone app says where it is reached while it is closed: the address that the standards dashboard it was installed from gave it. Only with an API token, which it goes with. Send it at each launch: the last one counts. `kind`: device, notifications (what it is when left out), with the `keys` they are sealed with; activity, one Live Activity that is shown, with its `about`; activity_start, lets DevRex start them. `wants` are the kinds of notifications (needs, system, power), or for activity_start `session`; left out, all.",
		in:    appIn{}, out: okay{},
	},
	"DELETE push/app":    {about: "It is not reached there any more. Also right where it never was.", in: appOut{}, out: okay{}},
	"POST push/app/test": {about: "Sends the test to the iPhones registered with this token, and says what became of it. Once in five seconds.", out: appTested{}},

	"GET schedules":           {about: "The sessions that begin by themselves.", out: []devapi.Schedule{}},
	"POST schedules":          {about: "Adds one.", in: devapi.Schedule{}, out: devapi.Schedule{}},
	"PUT schedules/{id}":      {about: "Changes one.", in: devapi.Schedule{}, out: devapi.Schedule{}},
	"DELETE schedules/{id}":   {about: "Removes one.", out: nothing{}},
	"POST schedules/{id}/run": {about: "Begins its session now.", out: nothing{}},

	"GET sessions":      {about: "The open sessions.", out: []devapi.Session{}},
	"POST sessions":     {about: "Begins one.", in: devapi.Start{}, out: idOf{}},
	"GET sessions/{id}": {about: "One session.", out: devapi.Session{}},
	"PATCH sessions/{id}": {about: "Renames it.", in: struct {
		Title string `json:"title"`
	}{}, out: nothing{}},
	"DELETE sessions/{id}":                       {about: "Closes it, with everything it made; its card goes to `history`.", out: nothing{}},
	"GET sessions/{id}/closing":                  {about: "What closing it would lose.", out: devapi.Closing{}},
	"GET sessions/{id}/chat":                     {about: "A WebSocket. First `{\"chat\": Chat}`, then `{\"item\": Item}` for a new or changed one, `{\"more\": {id, text}}` for words added to it, `{\"drop\": id}`, and `{\"meta\": …}` for the rest of Chat.", out: devapi.Chat{}, kind: "websocket"},
	"GET sessions/{id}/terminal":                 {about: "A WebSocket. From devbox: a byte 1 and the whole screen, then a byte 0 and what is printed; `{\"ended\": true}` as text at its end. To devbox: keys as bytes, `{\"size\": [cols, rows]}` as text.", query: "cols: its width; rows: its height", kind: "websocket"},
	"POST sessions/{id}/messages":                {about: "Says something to its agent. `id` is the client's own, so that nothing is said twice.", in: sendMessage{}, out: nothing{}},
	"POST sessions/{id}/answer":                  {about: "Answers what it asks: for each question the labels chosen, or own words.", in: giveAnswer{}, out: nothing{}},
	"POST sessions/{id}/stop":                    {about: "Stops what its agent does now.", out: nothing{}},
	"POST sessions/{id}/model":                   {about: "Changes its model or its effort.", in: chosenModel{}, out: nothing{}},
	"POST sessions/{id}/resume":                  {about: "Goes on with a session whose program ended, or one of `history`.", out: idOf{}},
	"GET sessions/{id}/changes":                  {about: "What it changed, file by file, and whether all of it is on GitHub.", out: changesNow{}},
	"GET sessions/{id}/subagents/{sub}":          {about: "The conversation of an agent its agent started.", out: []devapi.Item{}},
	"GET sessions/{id}/screens":                  {about: "The pictures of screens it took.", out: devapi.Shots{}},
	"POST sessions/{id}/screens":                 {about: "Has its agent take them again.", out: nothing{}},
	"POST sessions/{id}/screens/send":            {about: "Sends the comments on them to its agent.", out: nothing{}},
	"POST sessions/{id}/screens/{shot}/comments": {about: "A comment on a spot, in parts of the picture's width and height.", in: devapi.ShotNote{}, out: nothing{}},
	"POST sessions/{id}/wait/here":               {about: "Runs here what waits for a machine of GitHub's.", out: nothing{}},
	"POST sessions/{id}/shots":                   {about: inSession},
	"POST sessions/{id}/hook":                    {about: inSession},
	"GET sessions/{id}/thread":                   {about: inSession},
	"POST sessions/{id}/ask":                     {about: inSession},
	"POST sessions/{id}/where":                   {about: inSession},
	"POST sessions/{id}/needed":                  {about: inSession},
	"POST sessions/{id}/machine":                 {about: inSession},
	"POST sessions/{id}/wait":                    {about: inSession},
	"POST sessions/{id}/wait/says":               {about: inSession},
	"GET shots/{id}/{name}":                      {about: "A picture.", kind: "image/png"},
	"POST uploads":                               {about: "Keeps a picture to send with a message; the body is the file.", out: idOf{}, query: "name: the file's name"},
	"GET uploads/{id}":                           {about: "One of them.", kind: "image/png"},
	"GET find":                                   {about: "Files, folders and artifacts by a part of their name.", out: []devapi.Found{}, query: "q: what to look for; session: whose files"},
	"GET history":                                {about: "The closed sessions; with `q` only the ids of those that say it.", out: []devapi.Ended{}, or: []string{}, query: "q: words"},

	"GET load":                {about: "What devbox uses, and what keeps it awake.", out: loadNow{}},
	"POST awake/stop-rest":    {about: "Ends everything that is left over.", out: nothing{}},
	"POST awake/{id}/stop":    {about: "Ends one thing that keeps it awake.", out: nothing{}},
	"POST awake/{id}/keep":    {about: "Leaves it, and says no more about it.", out: nothing{}},
	"GET agents":              {about: "The agents: who is signed in, and what models each has.", out: []devapi.Agent{}},
	"GET agents/{kind}/in":    {about: "The sign-in under way.", out: devapi.SigningIn{}},
	"POST agents/{kind}/in":   {about: "Begins signing in to an agent; how it goes on comes as a change of `agents`.", out: devapi.SigningIn{}},
	"PUT agents/{kind}/in":    {about: "What it waits for: the choice, the words, the key or the code.", in: textOf{}, out: nothing{}},
	"DELETE agents/{kind}/in": {about: "Calls it off.", out: nothing{}},
	"GET connections":         {about: "What agents reach besides devbox.", out: []connectionNow{}},
	"POST connections": {about: "Adds an MCP server by its address.", in: struct {
		Address string `json:"address"`
	}{}, out: map[string]string{}},
	"GET connections/back":      {about: "Where a connection's own sign-in comes back to.", kind: "text/html"},
	"POST connections/{id}/in":  {about: "The page that signs in to it.", out: urlOf{}},
	"DELETE connections/{id}":   {about: "Removes it.", out: nothing{}},
	"POST connections/{id}/mcp": {about: inSession},
	"GET repos":                 {about: "The repositories, and the artifacts' own.", out: reposNow{}},
	"POST repos/sync":           {about: "Brings every repository to where GitHub has it.", out: nothing{}},
	"GET repos/{repo}/branches": {about: "Its branches, the last worked on first.", out: []string{}},

	"GET artifacts": {about: "The artifacts, and the bin.", out: artifactList{}},
	"POST artifacts": {about: "Starts one, by this name or as Untitled.", in: struct {
		Title string `json:"title,omitempty"`
	}{}, out: idOf{}},
	"GET artifacts/{id}": {about: "One of them, whole.", out: artifactWhole{}},
	"PATCH artifacts/{id}": {about: "Renames or pins it.", in: struct {
		Title  string `json:"title,omitempty"`
		Pinned bool   `json:"pinned,omitempty"`
	}{}, out: nothing{}},
	"DELETE artifacts/{id}":       {about: "Puts it in the bin, for 30 days.", out: nothing{}},
	"POST artifacts/{id}/restore": {about: "Takes it out again.", out: nothing{}},
	"PUT artifacts/{id}/blocks/{block}": {about: "Changes one element: its markdown, or whether it is done.", in: struct {
		Markdown string `json:"markdown,omitempty"`
		Done     bool   `json:"done,omitempty"`
	}{}, out: map[string]any{}},
	"POST artifacts/{id}/blocks/{block}/hold":   {about: "Somebody writes in it: an agent leaves it alone for a while.", out: nothing{}},
	"DELETE artifacts/{id}/blocks/{block}/hold": {about: "Nobody does any more.", out: nothing{}},
	"GET artifacts/{id}/versions/{n}":           {about: "It as it was then.", out: artifactWhole{}},
	"POST artifacts/{id}/versions/{n}/restore":  {about: "Makes it so again, as a new version.", out: nothing{}},
	"POST artifacts/{id}/comments":              {about: "A comment, not sent yet.", in: artifactNote{}, out: nothing{}},
	"POST artifacts/{id}/comments/send": {about: "Sends what is not sent to a session.", in: struct {
		To string `json:"to"`
	}{}, out: idOf{}},
	"DELETE artifacts/{id}/comments/{comment}":     {about: "Takes one back.", out: nothing{}},
	"POST artifacts/{id}/comments/{comment}/reply": {about: "Answers what an agent said to it.", in: textOf{}, out: nothing{}},
	"GET artifacts/images/{name}":                  {about: "A picture in one.", kind: "image/png"},
	"GET docs/images/{name}":                       {about: "The same, under the address that older artifacts have.", kind: "image/png"},
}

var parameter = regexp.MustCompile(`\{(\w+)(\.\.\.)?\}`)

var description = sync.OnceValue(func() map[string]any {
	paths := map[string]map[string]any{}
	shapes := shapes{}
	for pattern, op := range described {
		method, path, _ := strings.Cut(pattern, " ")
		one := map[string]any{"summary": op.about, "operationId": strings.ToLower(method) + nameOfPath(path)}
		var params []any
		for _, p := range parameter.FindAllStringSubmatch(path, -1) {
			params = append(params, map[string]any{"name": p[1], "in": "path", "required": true, "schema": map[string]any{"type": "string"}})
		}
		for p := range strings.SplitSeq(op.query, "; ") {
			if name, about, ok := strings.Cut(p, ": "); ok {
				params = append(params, map[string]any{"name": name, "in": "query", "description": about, "schema": map[string]any{"type": "string"}})
			}
		}
		if params != nil {
			one["parameters"] = params
		}
		if op.in != nil {
			one["requestBody"] = map[string]any{"required": true, "content": map[string]any{"application/json": map[string]any{"schema": shapes.of(reflect.TypeOf(op.in))}}}
		}
		if op.proof {
			one["x-proof"] = "passcode"
			body := shapes.of(reflect.TypeFor[withProof]())
			if op.in != nil {
				body = map[string]any{"allOf": []any{shapes.of(reflect.TypeOf(op.in)), body}}
			}
			one["requestBody"] = map[string]any{"required": op.in != nil, "content": map[string]any{"application/json": map[string]any{"schema": body}}}
		}
		good := map[string]any{"description": "Done."}
		status := "200"
		switch {
		case op.kind == "websocket":
			status, good = "101", map[string]any{"description": "A WebSocket."}
			if op.out != nil {
				shapes.of(reflect.TypeOf(op.out))
				shapes.of(reflect.TypeFor[devapi.Item]())
			}
		case op.kind != "":
			content := map[string]any{"schema": map[string]any{"type": "string"}}
			if op.out != nil {
				content["schema"] = shapes.of(reflect.TypeOf(op.out))
				shapes.of(reflect.TypeFor[devapi.Ready]())
			}
			good["content"] = map[string]any{op.kind: content}
		case op.out != nil:
			is := shapes.of(reflect.TypeOf(op.out))
			if op.or != nil {
				is = map[string]any{"anyOf": []any{is, shapes.of(reflect.TypeOf(op.or))}}
			}
			good["content"] = map[string]any{"application/json": map[string]any{"schema": is}}
		}
		one["responses"] = map[string]any{status: good, "default": map[string]any{"$ref": "#/components/responses/Problem"}}
		if op.proof {
			one["responses"].(map[string]any)["403"] = map[string]any{"$ref": "#/components/responses/NeedsPasscode"} //nolint:forcetypeassert // made above
			one["responses"].(map[string]any)["429"] = map[string]any{"$ref": "#/components/responses/Waits"}         //nolint:forcetypeassert // made above
		}
		at := devapi.Version + "/" + strings.ReplaceAll(path, "...}", "}")
		if paths[at] == nil {
			paths[at] = map[string]any{}
		}
		paths[at][strings.ToLower(method)] = one
	}
	return map[string]any{
		"openapi": "3.1.0",
		"info": map[string]any{
			"title":       "DevRex",
			"description": "Everything DevRex shows and does. Times are milliseconds since 1970, sizes bytes. While devbox sleeps, what is in it answers 503 `asleep`, or a list as it stood, with when in `X-Devbox-As-Of`. It only ever grows: leave out what you do not know. docs/iphone-app.md says in which order a client uses it.",
		},
		"paths": paths,
		"components": map[string]any{
			"schemas": shapes,
			"securitySchemes": map[string]any{
				"token":  map[string]any{"type": "http", "scheme": "bearer", "description": "From Settings, API tokens; it begins with dr_."},
				"device": map[string]any{"type": "apiKey", "in": "cookie", "name": cookieIn},
			},
			"responses": map[string]any{
				"NeedsPasscode": problem("A token without the passcode, `needs_proof`, or with one that is not it, `wrong_passcode`. Neither ends the token."),
				"Waits":         problem("Too many wrong ones, everybody's together: `wait`, for `Retry-After` seconds."),
				"Problem":       problem("It did not work: a word to act on, and a sentence to show. 401 `sign-in`: the token or the sign-in is over. 429 `wait` and 503 `asleep` have Retry-After, in seconds.")},
		},
	}
})

// problem is an answer in the one shape that every error has.
func problem(says string) map[string]any {
	return map[string]any{"description": says, "content": map[string]any{"application/json": map[string]any{"schema": map[string]any{
		"type": "object", "required": []string{"error"},
		"properties": map[string]any{"error": map[string]any{
			"type": "object", "required": []string{"code", "message"},
			"properties": map[string]any{
				"code":    map[string]any{"type": "string", "enum": []string{devapi.CodeSignIn, devapi.CodeAsleep, devapi.CodeLine, devapi.CodeGone, devapi.CodeRefused, devapi.CodeWrong, devapi.CodeWait, devapi.CodeRex, devapi.CodeNeedsProof, devapi.CodeWrongPasscode, devapi.CodeNoPasscode}},
				"message": map[string]any{"type": "string"},
				"wrong":   map[string]any{"type": "boolean", "description": "With `wait`, for a passcode that a token sent: whether it was looked at and was wrong, or was not looked at."},
			},
		}},
	}}}}
}

// Description is what of it is the same everywhere.
func Description() map[string]any { return copied(description()) }

// describe is the description, with who may ask for each route and the version that runs.
func (a *API) describe() map[string]any {
	who := map[string][]map[string][]string{
		Anyone: {{}}, SignedIn: {{"token": {}}, {"device": {}}}, Proven: {{"token": {}}, {"device": {}}}, DeviceOnly: {{"device": {}}},
	}
	all := Description()
	info := copied(all["info"].(map[string]any)) //nolint:forcetypeassert // made above
	info["version"] = a.o.Version
	all["info"] = info
	may := map[string]string{}
	for _, r := range a.all {
		may[r.Pattern] = r.Who
	}
	paths := map[string]map[string]any{}
	for pattern := range described {
		method, path, _ := strings.Cut(pattern, " ")
		at := devapi.Version + "/" + strings.ReplaceAll(path, "...}", "}")
		op := copied(description()["paths"].(map[string]map[string]any)[at][strings.ToLower(method)].(map[string]any)) //nolint:forcetypeassert // made above
		is, ours := may[pattern]
		if !ours {
			is = SignedIn // what devrexd answers
		}
		op["security"] = who[is]
		if paths[at] == nil {
			paths[at] = map[string]any{}
		}
		paths[at][strings.ToLower(method)] = op
	}
	all["paths"] = paths
	return all
}

func copied(m map[string]any) map[string]any {
	out := make(map[string]any, len(m))
	for k, v := range m {
		out[k] = v
	}
	return out
}

func nameOfPath(path string) string {
	var b strings.Builder
	for word := range strings.FieldsFuncSeq(path, func(r rune) bool { return r < 'a' || r > 'z' }) {
		b.WriteString(strings.ToUpper(word[:1]) + word[1:])
	}
	return b.String()
}

// shapes are the named types of the description.
type shapes map[string]any

func (s shapes) of(t reflect.Type) map[string]any {
	switch t {
	case reflect.TypeFor[json.RawMessage]():
		return map[string]any{}
	case reflect.TypeFor[devapi.Piece](), reflect.TypeFor[devapi.DiffLine]():
		return map[string]any{"type": "array", "items": map[string]any{"type": "string"}}
	}
	switch t.Kind() {
	case reflect.Pointer:
		return s.of(t.Elem())
	case reflect.Slice, reflect.Array:
		return map[string]any{"type": "array", "items": s.of(t.Elem())}
	case reflect.Map:
		return map[string]any{"type": "object", "additionalProperties": s.of(t.Elem())}
	case reflect.Interface:
		return map[string]any{}
	case reflect.Bool:
		return map[string]any{"type": "boolean"}
	case reflect.Int, reflect.Int64:
		return map[string]any{"type": "integer"}
	case reflect.Float64:
		return map[string]any{"type": "number"}
	case reflect.Struct:
	default:
		return map[string]any{"type": "string"}
	}
	name := t.Name()
	if name != "" {
		name = strings.ToUpper(name[:1]) + name[1:]
		if _, done := s[name]; done {
			return map[string]any{"$ref": "#/components/schemas/" + name}
		}
		s[name] = nil // it may hold itself
	}
	props, need := map[string]any{}, []string{}
	s.fields(t, props, &need)
	slices.Sort(need)
	is := map[string]any{"type": "object", "properties": props}
	if len(need) > 0 {
		is["required"] = need
	}
	if name == "" {
		return is
	}
	s[name] = is
	return map[string]any{"$ref": "#/components/schemas/" + name}
}

func (s shapes) fields(t reflect.Type, props map[string]any, need *[]string) {
	for f := range t.Fields() {
		if f.Anonymous {
			s.fields(f.Type, props, need)
			continue
		}
		name, rest, _ := strings.Cut(f.Tag.Get("json"), ",")
		if name == "" || name == "-" {
			continue
		}
		is := s.of(f.Type)
		if f.Type.Kind() == reflect.Pointer && rest != "omitempty" {
			is = map[string]any{"anyOf": []any{is, map[string]any{"type": "null"}}}
		}
		if one := f.Tag.Get("one"); one != "" {
			is["enum"] = strings.Fields(one)
		}
		props[name] = is
		if rest != "omitempty" {
			*need = append(*need, name)
		}
	}
}
