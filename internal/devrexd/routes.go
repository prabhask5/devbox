package devrexd

import "net/http"

// Patterns are its paths, for the API's description.
func Patterns() []string {
	var all []string
	(&Daemon{artifacts: &artifacts{}}).routes(func(pattern string, _ func(http.ResponseWriter, *http.Request) error) {
		all = append(all, pattern)
	})
	return all
}

// routes are the paths of the API without /api/v1/, as the gateway passes them on; `events`,
// `ready`, `hook` and what the commands in a session use are only here.
func (d *Daemon) routes(h func(pattern string, f func(w http.ResponseWriter, r *http.Request) error)) {
	h("GET /ready", d.ready)
	h("GET /events", d.events)
	h("POST /gateway/{id}", d.fromGateway)

	h("GET /sessions", d.list)
	h("POST /sessions", d.start)
	h("GET /sessions/{id}", d.one)
	h("PATCH /sessions/{id}", d.rename)
	h("DELETE /sessions/{id}", d.end)
	h("GET /sessions/{id}/closing", d.closingOf)
	h("GET /sessions/{id}/chat", d.chatOf)
	h("GET /sessions/{id}/terminal", d.terminal)
	h("POST /sessions/{id}/messages", d.sendTo)
	h("POST /sessions/{id}/answer", d.answerTo)
	h("POST /sessions/{id}/stop", d.stopTurn)
	h("POST /sessions/{id}/model", d.modelOf)
	h("POST /sessions/{id}/resume", d.resume)
	h("GET /sessions/{id}/changes", d.changes)
	h("GET /sessions/{id}/subagents/{sub}", d.subagentOf)
	h("POST /sessions/{id}/hook", d.hookOf)
	h("GET /sessions/{id}/thread", d.threadOf)
	h("POST /sessions/{id}/ask", d.askFor)
	h("POST /sessions/{id}/where", d.whereOf)
	h("POST /sessions/{id}/needed", d.needed)
	h("POST /sessions/{id}/machine", d.hired)
	h("POST /sessions/{id}/wait", d.waitFor)
	h("POST /sessions/{id}/wait/says", d.waitSays)
	h("POST /sessions/{id}/wait/here", d.runHereNow)
	h("GET /mac", d.macLine)
	h("GET /sessions/{id}/screens", d.shots)
	h("POST /sessions/{id}/screens", d.takeShots)
	h("POST /sessions/{id}/shots", d.addShots)
	h("POST /sessions/{id}/screens/send", d.sendSpots)
	h("POST /sessions/{id}/screens/{shot}/comments", d.spot)
	h("GET /shots/{id}/{name}", d.shotPicture)

	h("POST /uploads", d.upload)
	h("GET /uploads/{id}", d.uploadedFile)
	h("GET /find", d.find)
	h("GET /history", d.history)

	h("GET /load", d.load)
	h("POST /awake/stop-rest", d.stopKeeper)
	h("POST /awake/{id}/stop", d.stopKeeper)
	h("POST /awake/{id}/keep", d.keepKeeper)

	h("GET /agents", d.agents)
	h("GET /agents/{kind}/in", d.signingIn)
	h("POST /agents/{kind}/in", d.signIn)
	h("PUT /agents/{kind}/in", d.signAnswer)
	h("DELETE /agents/{kind}/in", d.signCancel)
	h("GET /connections", d.connections)
	h("POST /connections", d.connect)
	h("GET /connections/back", d.connectBack)
	h("POST /connections/{id}/in", d.connectIn)
	h("DELETE /connections/{id}", d.disconnect)
	h("POST /connections/{id}/mcp", d.mcp)
	h("GET /repos", d.repos)
	h("POST /repos/sync", d.sync)
	h("GET /repos/{repo}/branches", d.branches)

	s := d.artifacts
	h("GET /artifacts", s.list)
	h("POST /artifacts", s.fresh)
	h("GET /artifacts/{id}", s.one)
	h("PATCH /artifacts/{id}", s.patch)
	h("DELETE /artifacts/{id}", s.bin)
	h("POST /artifacts/{id}/restore", s.bin)
	h("PUT /artifacts/{id}/blocks/{block}", s.edit)
	h("POST /artifacts/{id}/blocks/{block}/hold", s.hold)
	h("DELETE /artifacts/{id}/blocks/{block}/hold", s.hold)
	h("GET /artifacts/{id}/versions/{n}", s.old)
	h("POST /artifacts/{id}/versions/{n}/restore", s.restore)
	h("POST /artifacts/{id}/comments", s.comment)
	h("POST /artifacts/{id}/comments/send", s.sendComments)
	h("DELETE /artifacts/{id}/comments/{comment}", s.uncomment)
	h("POST /artifacts/{id}/comments/{comment}/reply", s.reply)
	h("GET /artifacts/images/{name}", s.picture)
	h("GET /docs/images/{name}", s.picture) // where the markdown of older artifacts has its pictures
	h("POST /artifact/{do}", s.command)
	h("POST /schedule/{do}", d.scheduleBy)
}
