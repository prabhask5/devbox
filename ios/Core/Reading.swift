import Foundation
import Wire

// From the server's JSON to what the app shows. Nothing here fails: a field that is missing, is null or is another
// kind of thing than it should be is not known, and a row without what it is known by is left out.

extension JSON {
  func text(_ key: String) -> String? { self[key]?.text }
  /// Nothing where it is empty.
  func words(_ key: String) -> String? { text(key).flatMap { $0.isEmpty ? nil : $0 } }
  func number(_ key: String) -> Double? { self[key]?.number }
  func whole(_ key: String) -> Int? { number(key).flatMap { Int(exactly: $0.rounded()) } }
  func bytes(_ key: String) -> Int64 { number(key).flatMap { Int64(exactly: $0.rounded()) } ?? 0 }
  func flag(_ key: String) -> Bool { self[key]?.bool ?? false }
  func rows<Row>(_ key: String, _ make: (JSON) -> Row?) -> [Row] {
    (self[key]?.list ?? []).compactMap(make)
  }
  func strings(_ key: String) -> [String] { rows(key, \.text) }
  func part(_ key: String) -> JSON? { self[key].flatMap { $0.object == nil ? nil : $0 } }
  /// 0 is never.
  func date(_ key: String) -> Date? {
    number(key).flatMap { $0 > 0 ? Date(timeIntervalSince1970: $0 / 1000) : nil }
  }
  func seconds(_ key: String) -> TimeInterval? { number(key).map { $0 / 1000 } }
  func spans(_ key: String) -> [TimeInterval] { rows(key) { $0.number.map { $0 / 1000 } } }
}

private let longAgo = Date(timeIntervalSince1970: 0)
private func share(_ it: Double?) -> Double { min(max(it ?? 0, 0), 1) }

extension Author {
  init(_ word: String?) { self = word.flatMap(Agent.init).map(Author.agent) ?? .you }
}

extension Ask {
  init?(_ it: JSON) {
    guard let id = it.text("id") else { return nil }
    self.init(
      id: id,
      questions: it.rows("questions") { q in
        Question(
          text: q.text("text") ?? "",
          options: q.rows("options") { o in
            o.text("label").map { Question.Option(label: $0, note: o.words("note")) }
          }, isMany: q.flag("many"))
      }, at: it.date("at") ?? longAgo, isStopped: it.flag("stopped"))
  }
}

extension Session {
  init?(_ it: JSON) {
    guard let id = it.text("id") else { return nil }
    self.init(
      id: id, agent: it.text("agent").flatMap(Agent.init) ?? .terminal,
      title: it.text("title") ?? "",
      place: it.text("place") ?? "", note: it.words("note"),
      state: it.text("state").flatMap(State.init) ?? .idle, status: it.text("status") ?? "",
      started: it.date("started") ?? longAgo,
      preview: it.rows("preview") { line in
        (line.list ?? []).compactMap { piece in
          guard let parts = piece.list, let text = parts.first?.text else { return nil }
          let tone = parts.count > 1 ? parts[1].text.flatMap(Piece.Tone.init) : nil
          return Piece(text: text, tone: tone ?? .plain)
        }
      }, activity: it.rows("activity") { $0.number.map { Int(min(max($0, 0), 100)) } },
      ask: it.part("ask").flatMap(Ask.init), artifacts: it.strings("artifacts"),
      artifact: it.words("artifact"), repo: it.words("repo"), branch: it.words("branch"),
      resumes: it.date("resumes"), ended: it.date("ended"))
  }
}

extension Ended {
  init?(_ it: JSON) {
    guard let id = it.text("id") else { return nil }
    self.init(
      id: id, agent: it.text("agent").flatMap(Agent.init) ?? .terminal,
      title: it.text("title") ?? "",
      summary: it.text("summary") ?? "", ended: it.date("ended") ?? longAgo,
      took: it.seconds("took") ?? 0, files: it.whole("files") ?? 0, tokens: it.whole("tokens") ?? 0,
      isGone: it.flag("gone"))
  }
}

extension Schedule {
  init?(_ it: JSON) {
    guard let id = it.text("id") else { return nil }
    self.init(
      id: id, agent: it.text("agent").flatMap(Agent.init) ?? .claude, title: it.text("title") ?? "",
      text: it.text("text") ?? "", repeats: it.text("repeat").flatMap(Repeat.init) ?? .once,
      at: it.text("at") ?? "", day: it.whole("day"), isOn: it.flag("on"), next: it.date("next"),
      last: it.date("last"), repo: it.words("repo"), model: it.words("model"),
      effort: it.words("effort"))
  }
  var json: JSON {
    var out: [String: JSON] = [
      "agent": .text(agent.rawValue), "title": .text(title), "text": .text(text),
      "repeat": .text(repeats.rawValue), "at": .text(at), "on": .bool(isOn),
      "zone": .text(TimeZone.current.identifier),
    ]
    if let day, repeats == .weekly { out["day"] = .int(Int64(day)) }
    for (name, value) in [("repo", repo), ("model", model), ("effort", effort)] {
      if let value { out[name] = .text(value) }
    }
    return .object(out)
  }
}

extension Start {
  var json: JSON {
    var out: [String: JSON] = ["agent": .text(agent.rawValue), "text": .text(text)]
    for (name, value) in [
      ("repo", repo), ("branch", branch), ("model", model), ("effort", effort),
      ("artifact", artifact),
    ] {
      if let value { out[name] = .text(value) }
    }
    if planFirst { out["plan"] = true }
    if !images.isEmpty { out["images"] = .list(images.map(JSON.text)) }
    return .object(out)
  }
}

extension Closing {
  init?(_ it: JSON) {
    // (what would be lost is said, or nothing is closed for it)
    guard let commits = it.whole("commits"), let files = it.whole("files") else { return nil }
    self.init(
      commits: commits, files: files, repo: it.words("repo"), branch: it.words("branch"),
      started: it.strings("started"))
  }
}

extension DiffLine {
  init?(_ it: JSON) {
    guard let parts = it.list, parts.count > 1, let text = parts[1].text else { return nil }
    self.init(what: parts[0].text.flatMap(What.init) ?? .same, text: text)
  }
}

extension Tool {
  init?(_ it: JSON) {
    guard let id = it.text("id") else { return nil }
    let took = it.seconds("ms")
    let said = it.words("said")
    let state: State =
      it.flag("stopped")
      ? .stopped : it.flag("failed") ? .failed : took == nil && said == nil ? .runs : .done
    self.init(
      id: id, name: it.text("name") ?? "", argument: it.text("arg") ?? "",
      place: it.text("where").flatMap(Place.init), took: took, said: said, state: state,
      diff: it.rows("diff", DiffLine.init), output: it.words("out"), artifact: it.words("artifact"))
  }
}

extension Item {
  init?(_ it: JSON) {
    guard let id = it.text("id") else { return nil }
    let text = it.text("text") ?? ""
    let what: What
    switch it.text("k") {
    case "you": what = .you(text, images: it.strings("images"))
    case "say": what = .says(text, isComing: it.flag("streaming"), isQuiet: it.flag("quiet"))
    case "tools": what = .tools(it.rows("tools", Tool.init))
    case "ask":
      guard let ask = it.part("ask").flatMap(Ask.init) else { return nil }
      what = .asks(ask)
    case "subs":
      what = .helpers(
        it.rows("subs") { s in
          s.text("id").map {
            Helper(
              id: $0, title: s.text("title") ?? "", now: s.text("now") ?? "",
              since: s.date("since") ?? longAgo, ended: s.date("ended"))
          }
        })
    case "shots":
      what = .screens(
        count: it.whole("count") ?? 0, changed: it.whole("changed") ?? 0,
        first: it.rows("first", Shot.init))
    case "note": what = .note(text, isStop: it.text("icon") == "stop")
    case "dead":
      what = .ended(
        it.text("agent").flatMap(Agent.init) ?? .claude, at: it.date("at"), output: text)
    case "comments": what = .comments(artifact: it.text("artifact") ?? "", it.strings("texts"))
    default:
      // one this version does not know: its words, if it has any
      guard !text.isEmpty else { return nil }
      what = .note(text, isStop: false)
    }
    self.init(id: id, what: what)
  }
}

extension Machine {
  init?(_ it: JSON) {
    guard let state = it.text("state").flatMap(State.init) else { return nil }
    self.init(
      system: it.text("system") ?? "Linux", state: state, since: it.date("since") ?? longAgo,
      step: it.words("step"), canRunHere: it.flag("here"))
  }
}

extension Chat {
  init(_ it: JSON) {
    self.init()
    items = it.rows("items", Item.init)
    take(it)
  }
  /// All but the items, as far as it is said.
  mutating func take(_ it: JSON) {
    if it["todos"] != nil {
      todos = it.rows("todos") { t in
        t.text("text").map {
          Todo(text: $0, state: t.text("state").flatMap(Todo.State.init) ?? .next)
        }
      }
    }
    if it["files"] != nil {
      files = it.rows("files") { f in
        f.text("path").map {
          Changed(
            path: $0, added: f.whole("added") ?? 0, removed: f.whole("removed") ?? 0,
            isFresh: f.flag("fresh"))
        }
      }
    }
    model = it.text("model") ?? model
    effort = it.text("effort") ?? effort
    if it["models"] != nil { models = it.rows("models", Model.init) }
    if it["commands"] != nil {
      commands = it.rows("commands") { c in
        c.text("name").map { Command(name: $0, about: c.text("about") ?? "") }
      }
    }
    if let shots = it["shots"] {
      screens =
        shots.object == nil
        ? nil
        : Screens(
          count: shots.whole("count") ?? 0, changed: shots.whole("changed") ?? 0,
          first: shots.rows("first", Shot.init))
    }
    // (one that ended is null)
    if let it = it["machine"] { machine = Machine(it) }
  }
}

extension Model {
  init?(_ it: JSON) {
    guard let name = it.text("name") else { return nil }
    self.init(
      id: it.words("id") ?? name, name: name, about: it.text("about") ?? "",
      efforts: it.strings("efforts"), effort: it.words("effort"), isDefault: it.flag("default"))
  }
}

extension FileDiff {
  init?(_ it: JSON) {
    guard let path = it.text("path") else { return nil }
    self.init(
      path: path, added: it.whole("added") ?? 0, removed: it.whole("removed") ?? 0,
      lines: it.rows("lines", DiffLine.init))
  }
}
extension Changes {
  init?(_ it: JSON) {
    guard it.object != nil else { return nil }
    self.init(files: it.rows("files", FileDiff.init), isOnGitHub: it.flag("pushed"))
  }
}

extension Found {
  init?(_ it: JSON) {
    guard let value = it.text("value") else { return nil }
    self.init(
      kind: it.text("kind").flatMap(Kind.init) ?? .file, name: it.text("name") ?? value,
      place: it.text("where") ?? "", value: value)
  }
}

extension Shot {
  init?(_ it: JSON) {
    guard let id = it.text("id") else { return nil }
    self.init(
      id: id, name: it.text("name") ?? "", source: it.text("src") ?? "", before: it.words("before"),
      isPhone: it.flag("phone"), isNight: it.flag("night"), engine: it.text("engine") ?? "",
      notes: it.rows("notes") { n in
        n.text("id").map {
          Note(
            id: $0, x: share(n.number("x")), y: share(n.number("y")), text: n.text("text") ?? "",
            isSent: n.flag("sent"))
        }
      })
  }
}
extension Shots {
  init?(_ it: JSON) {
    guard it.object != nil else { return nil }
    self.init(taken: it.date("taken") ?? longAgo, list: it.rows("list", Shot.init))
  }
}

extension Element {
  init?(_ it: JSON) {
    guard let id = it.text("id") else { return nil }
    let md = it.text("md") ?? ""
    let what: What
    switch it.text("t") {
    case "h1": what = .heading(1, md)
    case "h2": what = .heading(2, md)
    case "h3": what = .heading(3, md)
    case "li": what = .item(md)
    case "quote": what = .quote(md)
    case "task": what = .task(md, isDone: it.flag("done"))
    case "table": what = .table(it.rows("rows") { $0.list?.map { $0.text ?? "" } })
    case "drawing":
      what = .drawing(
        it.rows("nodes") { n in
          n.text("name").map {
            Node(name: $0, tone: n.text("tone").flatMap(Node.Tone.init) ?? .plain)
          }
        }, code: it.text("code") ?? "")
    case "code": what = .code(it.text("code") ?? "", language: it.text("lang") ?? "")
    case "image": what = .image(source: it.text("src") ?? "", says: it.text("alt") ?? "")
    case "html": what = .html(it.text("html") ?? "")
    case "rule": what = .rule
    default: what = .paragraph(md)
    }
    self.init(id: id, what: what)
  }
}

extension ArtifactInfo {
  init?(_ it: JSON) {
    guard let id = it.text("id") else { return nil }
    self.init(
      id: id, title: it.text("title") ?? "", repo: it.text("repo") ?? "", by: Author(it.text("by")),
      changed: it.date("changed") ?? longAgo, comments: it.whole("comments") ?? 0,
      isPinned: it.flag("pinned"), top: it.rows("top", Element.init), deleted: it.date("deleted"))
  }
}
extension Artifacts {
  init?(_ it: JSON) {
    guard it["list"] != nil else { return nil }
    self.init(
      list: it.rows("list", ArtifactInfo.init), bin: it.rows("bin", ArtifactInfo.init),
      waiting: it.whole("waiting") ?? 0)
  }
}
extension Artifact {
  init?(_ it: JSON) {
    guard let info = ArtifactInfo(it) else { return nil }
    self.init(
      info: info, elements: it.rows("blocks", Element.init), markdown: it.text("markdown") ?? "",
      comments: it.rows("comments_") { c in
        c.text("id").map {
          Comment(
            id: $0, element: c.text("block") ?? "", words: c.words("words"),
            text: c.text("text") ?? "",
            state: c.text("state").flatMap(Comment.State.init) ?? .draft,
            answer: c.words("answer"), reply: c.words("reply"))
        }
      },
      versions: it.rows("versions") { v in
        v.whole("n").map {
          Version(
            number: $0, by: Author(v.text("by")), note: v.text("note") ?? "",
            at: v.date("at") ?? longAgo)
        }
      }, writing: it.text("writing").flatMap(Agent.init), isRead: it.flag("reading"),
      sessions: it.rows("sessions") { s in
        s.text("id").map {
          Worker(
            id: $0, title: s.text("title") ?? "",
            agent: s.text("agent").flatMap(Agent.init) ?? .claude, about: s.text("about") ?? "")
        }
      }, kept: it.strings("kept"))
  }
}

extension Power {
  init?(_ it: JSON) {
    guard let state = it.text("state") else { return nil }
    self.init(
      state: State(rawValue: state) ?? .unknown, since: it.date("since") ?? longAgo,
      why: it.words("why"), wake: it.part("wake").map(Wake.init),
      down: it.part("down").map(Down.init),
      sleeps: it.date("sleeps"), after: it.seconds("after").flatMap { $0 > 0 ? $0 : nil },
      mismatch: it.part("mismatch").map {
        Mismatch(speaks: $0.whole("speaks") ?? 0, tested: $0.whole("tested") ?? 0)
      })
  }
}
extension Wake {
  init(_ it: JSON) {
    self.init(
      began: it.date("began") ?? longAgo, phase: it.whole("phase") ?? 0,
      part: share(it.number("part")), took: it.spans("took"), usual: it.seconds("usual") ?? 0,
      each: it.spans("each"),
      repos: it.rows("repos") { r in
        r.text("name").map {
          Repo(
            name: $0, state: r.text("state").flatMap(Repo.State.init) ?? .waits,
            part: share(r.number("part")), commits: r.whole("commits") ?? 0)
        }
      }, error: it.words("error"), detail: it.words("detail"))
  }
}
extension Down {
  init(_ it: JSON) {
    self.init(
      phase: it.whole("phase") ?? 0, part: share(it.number("part")), upkeep: it.seconds("upkeep"),
      saved: it.bytes("saved"), total: it.bytes("total"), usual: it.seconds("usual"),
      left: it.seconds("left") ?? 0, wakesAgain: it.flag("again"))
  }
}
extension PowerNote {
  init?(_ it: JSON) {
    guard let at = it.date("at"), let what = it.text("what").flatMap(What.init) else { return nil }
    self.init(at: at, what: what, text: it.text("text") ?? "", why: it.text("why") ?? "")
  }
}

extension Load {
  init?(_ it: JSON) {
    guard let memory = it.part("memory") else { return nil }
    self.init(
      memory: memory.bytes("total"),
      parts: memory.rows("parts") { p in
        p.text("name").map {
          Part(
            name: $0, bytes: p.bytes("bytes"),
            kind: p.text("kind").flatMap(Part.Kind.init) ?? .system)
        }
      }, cpus: it.whole("cpus") ?? 0, cpu: share(it.number("cpu")),
      diskUsed: it["disk"]?.bytes("used") ?? 0, disk: it["disk"]?.bytes("total") ?? 0,
      awake: it.words("awake"),
      history: it.rows("history") { $0.number.flatMap { Int64(exactly: $0.rounded()) } },
      keeping: it.rows("keeping") { k in
        k.text("id").map {
          Keeper(
            id: $0, name: k.text("name") ?? "", why: k.text("why") ?? "",
            isLeftover: k.flag("leftover"), isAgent: k.flag("agent"), isKept: k.flag("kept"),
            bytes: k.bytes("bytes"))
        }
      }, room: it.whole("room") ?? 0)
  }
}

extension ServerSettings {
  init?(_ it: JSON) {
    guard it.object != nil, it["keys"] != nil || it["notify"] != nil else { return nil }
    let byAgent = { (key: String) in
      var out: [Agent: String] = [:]
      for agent in Agent.bots { out[agent] = it[key]?.words(agent.rawValue) }
      return out
    }
    var rings: [RingKind: Ring] = [:]
    for kind in RingKind.allCases {
      rings[kind] = it["notify"]?.text(kind.rawValue).flatMap(Ring.init) ?? .now
    }
    self.init(
      rings: rings, start: it["start"]?.text("agent").flatMap(Agent.init),
      models: byAgent("models"), efforts: byAgent("efforts"), keys: it.strings("keys"),
      look: it.text("look").flatMap(Look.init) ?? .system, hasPasscode: it.flag("passcode"),
      digits: it.whole("digits") ?? 6, zone: it.words("zone"))
  }
}

extension AgentInfo {
  init?(_ it: JSON) {
    guard let agent = it.text("kind").flatMap(Agent.init) else { return nil }
    self.init(
      agent: agent, isSignedIn: it.flag("signedIn"), plan: it.words("plan"),
      models: it.rows("models", Model.init))
  }
}
extension SigningIn {
  init?(_ it: JSON) {
    guard let step = it.text("step").flatMap(Step.init) else { return nil }
    self.init(
      step: step, label: it.words("label"),
      options: it.rows("options") { o in
        o.text("value").map {
          Choice(value: $0, label: o.text("label") ?? $0, note: o.words("note"))
        }
      }, placeholder: it.words("placeholder"), isSecret: it.flag("secret"),
      url: it.words("url").flatMap { URL(string: $0) }.flatMap { $0.scheme == "https" ? $0 : nil },
      code: it.words("code"), takesCode: it.flag("takes"), text: it.words("text"))
  }
}
extension Link {
  init?(_ it: JSON) {
    guard let id = it.text("id") else { return nil }
    self.init(
      id: id, name: it.text("name") ?? id, isIn: it.text("state") == "in",
      builtIn: it.words("builtIn"))
  }
}
extension Device {
  init?(_ it: JSON) {
    guard let id = it.text("id") else { return nil }
    self.init(
      id: id, name: it.text("name") ?? "", how: it.text("how") ?? "",
      kind: it.text("kind").flatMap(Kind.init) ?? .computer, seen: it.date("seen") ?? longAgo,
      rings: it.flag("rings"))
  }
}
extension Passkey {
  init?(_ it: JSON) {
    guard let id = it.text("id") else { return nil }
    self.init(
      id: id, name: it.text("name") ?? "", made: it.date("made") ?? longAgo, seen: it.date("seen"))
  }
}
extension Token {
  init?(_ it: JSON) {
    guard let id = it.text("id") else { return nil }
    self.init(
      id: id, name: it.text("name") ?? "", start: it.text("start") ?? "",
      made: it.date("made") ?? longAgo, seen: it.date("seen"), rings: it.flag("rings"),
      isThis: it.flag("this"))
  }
}
extension Repos {
  init?(_ it: JSON) {
    guard it["repos"] != nil else { return nil }
    self.init(
      list: it.rows("repos") { r in
        r.text("name").map { Repo(name: $0, state: r.text("state") ?? "", isKept: r.flag("kept")) }
      }, artifacts: it["artifactsRepo"]?.words("name"),
      waiting: it["artifactsRepo"]?.whole("waiting") ?? 0)
  }
}
extension About {
  init?(_ it: JSON) {
    guard it.text("name")?.lowercased() == "devrex" || it["power"] != nil,
      let version = it.text("version")
    else { return nil }
    self.init(
      version: version, isConfigured: it["configured"]?.bool ?? true,
      power: it.text("power").flatMap(Power.State.init) ?? .unknown, pushKey: it.words("push_key"),
      takesPasscode: it.strings("proof").contains("passcode"))
  }
}
extension Answer {
  init(_ it: JSON) {
    id = it.words("id")
    url = it.words("url")
    token = it.words("token")
    wasKept = it["kept"]?.bool
  }
}
