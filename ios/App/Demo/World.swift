// Made of Tests/Core/World.swift: the invented server of the tests is that of the steps.
#if STEPS
  import Core
  import Foundation
  import Wire

  #if canImport(FoundationNetworking)
    import FoundationNetworking
  #endif

  /// An invented server that does what is asked of it, in the place of the network: the web app's own demo, at 23:10 on
  /// Thursday 24 December unless it is told another time. It answers as DevRex does, so every page, state and movement is
  /// here with nothing real behind it. Its passcode is 246810.
  ///
  /// The same file is the server of the tests and, in App/Demo inside `#if STEPS`, that of the steps.
  actor World: Transport, Sockets {
    static let passcode = "246810"
    static let token = "dr_FAKEvTn6Yw3bLx9RdE5mHs7J"
    static let address = "devrex.example.com"

    /// How things stand when the app looks.
    enum Scene: String, CaseIterable, Sendable {
      /// Three things need the user.
      case home
      /// Nothing does, and two agents work.
      case calm
      /// No agent is at work.
      case still
      /// What needs the user is one that stopped.
      case stopped
      case asleep, waking, long, failed, repos, sleeping
      /// It sleeps in a minute.
      case warns
      /// Rex speaks another API.
      case mismatch
      /// No agent fits any more, and a closed terminal's containers still run.
      case full
      /// Nothing is left running.
      case clean
      /// Nobody has ever used it.
      case empty
      /// Artifacts that are not on GitHub yet, and one in the bin.
      case waiting
      /// The chat of the session `saved` in one of its moments.
      case helpers, screens, machine, queue, dead, interrupted, choices, retry
    }

    /// How it behaves as a server.
    enum Manner: Equatable, Sendable {
      case well
      /// The phone has no signal.
      case noSignal
      /// Nothing is there.
      case gone
      /// It takes what comes and never answers.
      case silent
      /// It does what is asked, and its answer is lost.
      case mute
      /// It does what is asked, and something in between answers in its own words.
      case babble
      /// Each answer takes this long.
      case slow(Duration)
      /// Something in front of it asks who it is.
      case gate
      /// Everything that is to be done is refused, in this sentence.
      case refuses(String)
    }

    // MARK: What it has

    private(set) var all: [String: JSON]
    private(set) var chats: [String: JSON]
    private(set) var wholes: [String: JSON]
    private var order: [String]
    private(set) var shots: [JSON]
    private(set) var about: JSON
    private static let about: JSON = [
      "name": "DevRex", "version": "2.9.0", "api_version": 1, "configured": true, "power": "awake",
      "push_key": "FAKE", "proof": ["passcode"],
    ]
    private(set) var manner = Manner.well
    /// Every request, without what was in it.
    private(set) var asked: [String] = []
    /// What was said to agents, each once however often it came.
    private(set) var messages: [String] = []
    private(set) var looks = ""
    private(set) var wrongs = 0
    private var passcode = World.passcode
    private var knows = true
    private var saidIDs: Set<String> = []
    private var signing: (kind: String, step: Int)?

    private var events: [(n: Int, data: Data)] = []
    private var n = 100
    private var taps: [Int: AsyncThrowingStream<Data, any Error>.Continuation] = [:]
    private var nextTap = 0
    fileprivate var chatTaps: [String: [Int: AsyncThrowingStream<Frame, any Error>.Continuation]] =
      [:]
    private var life = 0
    private let start: Date
    private let began = ContinuousClock.now
    private let shift: Double
    /// How much quicker than the clock everything goes that takes a while; 0.1: a tenth of its time.
    private let pace: Double

    /// `at`: when it is there, for pictures that are always the same.
    init(_ scene: Scene = .home, at: Date = Date(), pace: Double = 1) {
      start = at
      self.pace = pace
      let shift = (at.timeIntervalSince1970 * 1000).rounded() - Contents.start
      self.shift = shift
      func read(_ text: String) -> JSON {
        (JSON(parsing: Data(text.utf8)) ?? .null).moved(shift)
      }
      var all = read(Contents.base).object ?? [:]
      var chats = read(Contents.chats).object ?? [:]
      let shots = read(Contents.shots).list ?? []
      var (wholes, order): ([String: JSON], [String]) = ([:], [])
      var about = Self.about
      for it in read(Contents.artifacts).list ?? [] {
        guard let id = it["id"]?.text else { continue }
        wholes[id] = it
        order.append(id)
      }
      let now = Int64(at.timeIntervalSince1970 * 1000)
      func edit(_ id: String, _ change: [String: JSON?]) {
        all["sessions"] = .list(
          (all["sessions"]?.list ?? []).map { $0["id"]?.text == id ? $0.with(change) : $0 })
      }
      func powers(_ it: JSON) {
        all["power"] = it
        about = about.with(["power": it["state"] ?? "unknown"])
      }
      let usual: [String: JSON] = [
        "usual": 21_000, "each": [3000, 6000, 4000, 3000, 5000],
      ]
      func wakes(_ phase: Int64, _ ago: Int64, _ more: [String: JSON] = [:]) {
        let took = [3100, 5800, 4100, 2900].prefix(Int(phase)).map { JSON.int($0) }
        let wake: [String: JSON] = [
          "began": .int(now - ago), "phase": .int(phase), "part": .double(0.4),
          "took": .list(Array(took)),
          "repos": [],
        ]
        powers([
          "state": "waking", "since": .int(now - ago), "after": 300_000,
          "wake": .object(wake.merging(usual) { $1 }.merging(more) { $1 }),
        ])
      }
      let names = (all["repos"]?["repos"]?.list ?? []).compactMap { $0["name"] }
      switch scene {
      case .home: break
      case .calm, .still:
        edit("passkey", ["state": "run", "status": "Writing code", "ask": nil])
        edit("init", ["state": "idle", "status": "Finished", "ask": nil])
        edit("lint", ["state": "idle", "status": "Finished", "ask": nil])
        if scene == .still {
          for id in ["list", "gateway", "passkey", "logs"] {
            edit(id, ["state": "idle", "status": "Finished", "ask": nil])
          }
        }
      case .stopped:
        edit("passkey", ["state": "run", "status": "Writing code", "ask": nil])
        edit("init", ["state": "run", "status": "Running tests", "ask": nil])
        edit("lint", ["state": "stop", "status": "Its program ended"])
      case .asleep:
        powers([
          "state": "asleep", "since": .int(now - 7_200_000), "after": 300_000,
          "why": "with nothing running",
        ])
      case .waking: wakes(1, 6000)
      case .long: wakes(2, 34_000)
      case .repos:
        wakes(
          4, 17_000,
          [
            "repos": .list(
              names.enumerated().map { i, name in
                let states = ["ok", "ok", "ok", "fail", "get", "get", "wait"]
                return [
                  "name": name, "state": .text(states[min(i, 6)]), "part": .double(i < 4 ? 1 : 0.5),
                  "commits": i == 0 ? 2 : i == 2 ? 3 : 0,
                ]
              })
          ])
      case .failed:
        wakes(
          1, 41_000,
          [
            "error": "Its memory could not be restored.",
            "detail": "incus: The saved state is of another CPU\nexit code 1",
          ])
      case .sleeping:
        powers([
          "state": "stopping", "since": .int(now - 4000),
          "down": [
            "phase": 1, "part": .double(0.4), "upkeep": 2100, "saved": 1_395_864_371,
            "total": 3_489_660_928,
            "usual": 9000, "left": 5400, "again": false,
          ],
        ])
      case .warns: powers(all["power"]!.with(["sleeps": .int(now + 60_000)]))
      case .mismatch: powers(all["power"]!.with(["mismatch": ["speaks": 9, "tested": 8]]))
      case .full: all["load"] = read(Contents.loadWithLeftovers).with(["room": 0])
      case .clean: all["load"] = all["load"]!.with(["keeping": []])
      case .empty:
        for key in [
          "sessions", "history", "schedules", "log", "connections", "passkeys",
        ] { all[key] = [] }
        all["tokens"] = .list(Array((all["tokens"]?.list ?? []).prefix(1)))
        all["devices"] = []
        all["agents"] = .list(
          ["cc", "cx", "oc"].map { ["kind": $0, "signedIn": false, "models": []] })
        all["repos"] = ["repos": [], "artifactsRepo": .null]
        all["load"] = all["load"]!.with(["keeping": [], "room": 5])
        wholes = [:]
      case .waiting:
        all["waiting"] = 2
        wholes["fonts"] = wholes["fonts"]?.with(["deleted": .int(now - 3 * 86_400_000)])
      case .helpers, .screens, .machine, .queue, .dead, .interrupted, .choices, .retry:
        let (key, state, status): (String, JSON, JSON) =
          switch scene {
          case .helpers: ("subs", "run", "Working")
          case .screens: ("shots", "idle", "Finished")
          case .machine: ("machine", "run", "Working")
          case .queue: ("wait", "run", "Working")
          case .dead: ("dead", "stop", "Stopped")
          case .interrupted: ("stop", "need", "Waiting on you")
          case .choices: ("choices", "need", "Waiting on you")
          default: ("retry", "run", "Working")
          }
        var chat = (read(Contents.scenes)[key] ?? .null)
          .with(["models": chats["list"]?["models"], "commands": chats["list"]?["commands"]])
        if scene == .queue { chat = chat.with(["machine": chat["machine"]?.with(["here": true])]) }
        chats["saved"] = chat
        let ask = chat["items"]?.list?.compactMap { $0["ask"] }.last
        let row: JSON = [
          "id": "saved", "agent": "cc", "title": "Saved page", "place": "reader", "repo": "reader",
          "branch": "saved-page", "state": state, "status": status,
          "started": .int(now - 720_000), "preview": [[["$", "dim"], [" qa web"]]],
          "activity": [20, 40, 60, 30], "artifacts": ["reader"], "artifact": "reader",
        ]
        all["sessions"] = .list([row.with(["ask": ask])] + (all["sessions"]?.list ?? []))
      }
      if scene != .empty {
        all["sessions"] = .list(
          (all["sessions"]?.list ?? []).map {
            $0["id"]?.text == "passkey"
              ? $0.with(["artifacts": ["passkey"], "artifact": "passkey"]) : $0
          })
      }
      self.all = all
      self.chats = chats
      self.shots = shots
      self.wholes = wholes
      self.order = order
      self.about = about
    }

    private var now: Int64 {
      Int64((start.timeIntervalSince1970 + (ContinuousClock.now - began) / .seconds(1)) * 1000)
    }

    // MARK: What a test or a step does to it

    func behave(_ manner: Manner) {
      self.manner = manner
      switch manner {
      case .well, .mute, .babble, .refuses, .slow: break
      case .noSignal, .gone, .silent, .gate: cut()
      }
    }
    /// The lines break; what is at work goes on.
    func cut() {
      for tap in taps.values { tap.finish(throwing: URLError(.networkConnectionLost)) }
      taps = [:]
      for tap in chatTaps.values.flatMap(\.values) {
        tap.finish(throwing: URLError(.networkConnectionLost))
      }
      chatTaps = [:]
    }
    /// It forgets what it told: whoever comes back reads everything again.
    func forgetEvents() {
      n += 1000
      events = []
    }
    /// The token is stopped somewhere else.
    func stopToken() {
      knows = false
      cut()
    }
    func changeAbout(_ change: [String: JSON?]) { about = about.with(change) }
    /// A session of its own accord.
    func change(session id: String, _ change: [String: JSON?]) { edit(id, change) }
    /// devbox goes to sleep or is awake, at once.
    func powers(_ state: String, _ more: [String: JSON] = [:]) {
      let it: [String: JSON] = ["state": .text(state), "since": .int(now), "after": 300_000]
      power(.object(it.merging(more) { $1 }))
    }
    /// The agent writes: words that come as they are written.
    func says(_ text: String, in session: String, id: String) async {
      chat(session, item: ["id": .text(id), "k": "say", "text": "", "streaming": true])
      for word in text.split(separator: " ", omittingEmptySubsequences: false).enumerated() {
        await rest(0.05)
        more(session, id, (word.offset > 0 ? " " : "") + word.element)
      }
      if let it = item(session, id) { chat(session, item: it.with(["streaming": nil])) }
    }
    /// The agent asks.
    func asks(_ text: String, _ options: [String], in session: String) {
      let ask: JSON = [
        "id": .text("q\(n)"), "at": .int(now),
        "questions": [
          ["text": .text(text), "options": .list(options.map { ["label": .text($0)] })]
        ],
      ]
      edit(session, ["state": "need", "status": "Waiting on you", "ask": ask])
      chat(session, item: ["id": .text("i\(n)"), "k": "ask", "ask": ask])
    }

    private func rest(_ seconds: Double) async {
      try? await Task.sleep(for: .seconds(seconds * pace))
    }

    // MARK: Its parts

    private func rows(_ key: String) -> [JSON] { all[key]?.list ?? [] }
    private func row(_ key: String, _ id: String) -> JSON? {
      rows(key).first { $0["id"]?.text == id }
    }
    private func edit(row id: String, of key: String, _ change: [String: JSON?]) {
      all[key] = .list(rows(key).map { $0["id"]?.text == id ? $0.with(change) : $0 })
    }
    private func drop(_ id: String, of key: String) {
      all[key] = .list(rows(key).filter { $0["id"]?.text != id })
    }
    private func edit(_ session: String, _ change: [String: JSON?]) {
      edit(row: session, of: "sessions", change)
      if let it = row("sessions", session) {
        say("session", it, ["sessions", "sessions/" + session, "history"])
      }
    }
    private func add(session it: JSON) {
      all["sessions"] = .list([it] + rows("sessions"))
      say("session", it, ["sessions", "history"])
    }
    private func power(_ it: JSON) {
      all["power"] = it
      about = about.with(["power": it["state"] ?? "unknown"])
      say("power", it, ["power", "power/log", "instance"])
    }
    private func logs(_ what: String, _ text: String, _ why: String) {
      let it: JSON = [
        "at": .int(now), "what": .text(what), "text": .text(text), "why": .text(why),
      ]
      all["log"] = .list([it] + rows("log"))
    }
    private func whole(_ id: String, _ change: [String: JSON?], isWritten: Bool = true) {
      guard let it = wholes[id] else { return }
      var change = change
      if isWritten { change["changed"] = .int(now) }
      wholes[id] = it.with(change)
      tell(artifact: id)
    }
    private func tell(artifact id: String) {
      say("artifact", ["id": .text(id)], ["artifacts", "artifacts/" + id])
    }
    private func info(_ it: JSON) -> JSON {
      let blocks = it["blocks"]?.list ?? []
      let open = (it["comments_"]?.list ?? []).count { $0["state"]?.text != "done" }
      return it.with([
        "top": .list(Array(blocks.prefix(4))), "comments": .int(Int64(open)), "blocks": nil,
        "markdown": nil, "comments_": nil, "versions": nil, "sessions": nil, "kept": nil,
      ])
    }

    private func item(_ session: String, _ id: String) -> JSON? {
      chats[session]?["items"]?.list?.first { $0["id"]?.text == id }
    }
    private func chat(_ session: String, item: JSON) {
      var chat = chats[session] ?? Self.fresh(chats["list"])
      var items = chat["items"]?.list ?? []
      if let i = items.firstIndex(where: { $0["id"] == item["id"] }) {
        items[i] = item
      } else {
        items.append(item)
      }
      chat = chat.with(["items": .list(items)])
      chats[session] = chat
      tell(session, ["item": item])
    }
    private func more(_ session: String, _ id: String, _ text: String) {
      guard let it = item(session, id), let chat = chats[session] else { return }
      let new = it.with(["text": .text((it["text"]?.text ?? "") + text)])
      chats[session] = chat.with([
        "items": .list((chat["items"]?.list ?? []).map { $0["id"]?.text == id ? new : $0 })
      ])
      tell(session, ["more": ["id": .text(id), "text": .text(text)]])
    }
    private func meta(_ session: String, _ change: [String: JSON?]) {
      chats[session] = (chats[session] ?? Self.fresh(chats["list"])).with(change)
      tell(session, ["meta": .object(change.mapValues { $0 ?? .null })])
    }
    private func tell(_ session: String, _ it: JSON) {
      let frame = Frame.text(String(decoding: it.data, as: UTF8.self))
      for tap in (chatTaps[session] ?? [:]).values { tap.yield(frame) }
    }
    private static func fresh(_ like: JSON?) -> JSON {
      (like ?? .null).with([
        "items": [], "todos": [], "files": [], "shots": nil, "machine": nil,
      ])
    }

    // MARK: The one line

    private func say(_ kind: String, _ value: JSON?, _ names: [String]) {
      n += 1
      var it: [String: JSON] = [
        "n": .int(Int64(n)), "k": .text(kind), "names": .list(names.map(JSON.text)),
      ]
      it["v"] = value
      let data =
        Data("event: change\nid: \(n)\ndata: ".utf8) + JSON.object(it).data + Data("\n\n".utf8)
      events.append((n, data))
      for tap in taps.values { tap.yield(data) }
    }
    /// Another device changed something.
    func tells(_ kind: String, _ names: [String]) { say(kind, nil, names) }

    nonisolated func answer(_ request: URLRequest) async throws -> Reply {
      try await reply(request)
    }

    nonisolated func pour(_ request: URLRequest) async throws -> Pouring {
      guard request.url?.path == "/api/v1/live" else {
        let reply = try await reply(request)
        let (pieces, tap) = AsyncThrowingStream<Data, any Error>.makeStream()
        tap.yield(reply.body)
        tap.finish()
        return Pouring(head: Reply(status: reply.status, headers: reply.headers), pieces: pieces)
      }
      return try await line(request)
    }

    private func line(_ request: URLRequest) async throws -> Pouring {
      let (pieces, tap) = AsyncThrowingStream<Data, any Error>.makeStream()
      let after = query(request)["after"].flatMap { Int($0) }
      asked.append("GET live" + (after.map { " after \($0)" } ?? ""))
      if let no = try await behaves(request) {
        tap.yield(no.body)
        tap.finish()
        return Pouring(head: Reply(status: no.status, headers: no.headers), pieces: pieces)
      }
      nextTap += 1
      let mine = nextTap
      taps[mine] = tap
      tap.onTermination = { [weak self] _ in Task { await self?.leaves(mine) } }
      let isKnown = after.map { $0 <= n && $0 >= (events.first?.n ?? n + 1) - 1 } ?? false
      let from = isKnown ? after ?? n : n
      let ready: JSON = [
        "n": .int(Int64(from)), "line": .text("line\(mine)"), "again": .bool(!isKnown),
      ]
      tap.yield(Data("event: ready\nid: \(from)\ndata: ".utf8) + ready.data + Data("\n\n".utf8))
      if isKnown { for it in events where it.n > from { tap.yield(it.data) } }
      return Pouring(
        head: Reply(status: 200, headers: ["Content-Type": "text/event-stream"]), pieces: pieces)
    }
    private func leaves(_ tap: Int) { taps[tap] = nil }

    // MARK: As the network

    private func query(_ request: URLRequest) -> [String: String] {
      let items = request.url.flatMap {
        URLComponents(url: $0, resolvingAgainstBaseURL: false)?.queryItems
      }
      return Dictionary((items ?? []).map { ($0.name, $0.value ?? "") }, uniquingKeysWith: { $1 })
    }

    /// What comes instead of an answer, or nothing where it answers.
    private func behaves(_ request: URLRequest) async throws -> Reply? {
      switch manner {
      case .well, .mute, .babble, .refuses: break
      case .noSignal: throw URLError(.notConnectedToInternet)
      case .gone: throw URLError(.cannotConnectToHost)
      case .silent:
        try await Task.sleep(for: .seconds(3600))
        throw URLError(.timedOut)
      case .slow(let time): try await Task.sleep(for: time)
      case .gate:
        return Reply(
          status: 302,
          headers: ["Content-Type": "text/html", "Location": "https://login.example.com"])
      }
      if ["/api/v1/instance", "/api/v1/power"].contains(request.url?.path) { return nil }
      guard knows, request.value(forHTTPHeaderField: "Authorization") == "Bearer " + Self.token
      else {
        return Self.no(401, "sign-in", "Sign in first.")
      }
      return nil
    }
    static func no(
      _ status: Int, _ code: String, _ message: String, _ headers: [String: String] = [:]
    ) -> Reply {
      let body: JSON = ["error": ["code": .text(code), "message": .text(message)]]
      return Reply(
        status: status, headers: ["Content-Type": "application/json"].merging(headers) { $1 },
        body: body.data)
    }
    private static func yes(_ it: JSON = [:], _ headers: [String: String] = [:]) -> Reply {
      Reply(
        status: 200, headers: ["Content-Type": "application/json"].merging(headers) { $1 },
        body: it.data)
    }
    private static let gone = no(404, "gone", "It is not there any more.")
    private static let asleep = no(503, "asleep", "devbox is asleep.", ["Retry-After": "5"])
    private var isAwake: Bool { all["power"]?["state"]?.text == "awake" }

    private func reply(_ request: URLRequest) async throws -> Reply {
      let path = String((request.url?.path ?? "").dropFirst("/api/v1/".count))
      let method = request.httpMethod ?? "GET"
      asked.append(method + " " + path)
      if let no = try await behaves(request) { return no }
      if method == "GET" { return read(path, query(request), request) }
      if case .refuses(let why) = manner { return Self.no(409, "refused", why) }
      let body = request.httpBody.flatMap { JSON(parsing: $0) } ?? .null
      let parts = path.split(separator: "/").map(String.init)
      let reply =
        path == "uploads"
        ? Self.yes(["id": .text("0a1b2c3d-" + (query(request)["name"] ?? "file"))])
        : does(method, parts, body, query(request))
      if manner == .babble { return Reply(status: 200, body: Data("OK".utf8)) }
      if manner == .mute { throw URLError(.networkConnectionLost) }
      return reply
    }

    // MARK: What is read

    private static let inside: Set<String> = [
      "sessions", "history", "artifacts", "load", "agents", "connections", "repos", "find", "shots",
      "uploads",
    ]

    private func read(_ path: String, _ query: [String: String], _ request: URLRequest) -> Reply {
      let parts = path.split(separator: "/").map(String.init)
      let isInside = parts.first.map(Self.inside.contains) ?? false
      if isInside, !isAwake {
        // what devbox left before it went to sleep
        let kept = ["sessions", "history", "artifacts", "agents", "connections", "repos"]
        guard kept.contains(path), query.isEmpty, let it = find(path, query) else {
          return Self.asleep
        }
        let at = all["power"]?["since"]?.int ?? now
        return Self.yes(it, ["X-Devbox-As-Of": String(at)])
      }
      if parts.first == "shots" || path.hasPrefix("artifacts/images") || parts.first == "uploads" {
        return Reply(
          status: 200, headers: ["Content-Type": "image/bmp"], body: Self.picture(parts.last ?? ""))
      }
      guard let it = find(path, query) else { return Self.gone }
      let tag = "\"\(it.hashValue)\""
      if request.value(forHTTPHeaderField: "If-None-Match") == tag { return Reply(status: 304) }
      return Self.yes(it, ["ETag": tag])
    }

    private func find(_ path: String, _ query: [String: String]) -> JSON? {
      let parts = path.split(separator: "/").map(String.init)
      switch (parts.first ?? "", parts.count) {
      case ("instance", 1): return about
      case ("me", 1): return ["version": "2.9.0", "device": "token.this"]
      case ("power", 1): return all["power"]
      case ("power", 2): return all["log"]
      case ("auth", 2) where parts[1] == "passkeys": return all["passkeys"]
      case ("artifacts", 1):
        let list = order.compactMap { wholes[$0] }.map(info)
        var it: [String: JSON] = [
          "list": .list(
            list.filter { $0["deleted"] == nil }.sorted {
              $0["changed"]?.int ?? 0 > $1["changed"]?.int ?? 0
            }),
          "bin": .list(list.filter { $0["deleted"] != nil }),
        ]
        it["waiting"] = all["waiting"]
        return .object(it)
      case ("artifacts", 2): return wholes[parts[1]].flatMap { $0["deleted"] == nil ? $0 : nil }
      case ("artifacts", 4):
        guard let it = wholes[parts[1]], let n = Int(parts[3]) else { return nil }
        let blocks = it["blocks"]?.list ?? []
        let newest = it["versions"]?.list?.compactMap { $0["n"]?.int }.max() ?? 1
        return it.with([
          "blocks": .list(Array(blocks.prefix(max(2, blocks.count - Int(newest) + n)))),
          "comments_": [],
        ])
      case ("history", 1):
        guard let words = query["q"]?.lowercased() else { return all["history"] }
        return .list(
          rows("history").filter {
            "\($0["title"]?.text ?? "") \($0["summary"]?.text ?? "")".lowercased().contains(words)
          }.compactMap { $0["id"] })
      case ("find", 1):
        let words = (query["q"] ?? "").lowercased()
        let files: [JSON] = [
          ["kind": "file", "name": "List.tsx", "where": "web/sessions", "value": "List.tsx"],
          ["kind": "file", "name": "listview.css", "where": "web/styles", "value": "listview.css"],
          ["kind": "folder", "name": "sessions", "where": "web", "value": "web/sessions/"],
          [
            "kind": "artifact", "name": "Offline reader plan", "where": "an artifact",
            "value": "Offline-reader-plan",
          ],
          ["kind": "file", "name": "Saved.tsx", "where": "reader", "value": "Saved.tsx"],
        ]
        return .list(
          files.filter { words.isEmpty || $0["name"]!.text!.lowercased().contains(words) })
      case ("repos", 3): return ["main", "session-list", "passkeys"]
      case ("agents", 3): return signingIn(parts[1])
      case ("sessions", 2): return row("sessions", parts[1])
      case ("sessions", 3...) where row("sessions", parts[1]) == nil: return nil
      case ("sessions", 3):
        switch parts[2] {
        case "changes":
          return [
            "files": (JSON(parsing: Data(Contents.changes.utf8)) ?? []), "pushed": false,
          ]
        case "screens": return ["taken": .int(now - 125_000), "list": .list(shots)]
        case "closing":
          let isSafe = parts[1] != "saved" && parts[1] != "passkey"
          return [
            "commits": isSafe ? 0 : 2, "files": isSafe ? 0 : 3, "repo": "reader",
            "branch": "saved-page", "started": ["a dev server", "Postgres", "a GitHub machine"],
          ]
        default: return nil
        }
      case ("sessions", 4): return JSON(parsing: Data(Contents.helper.utf8))
      case (let key, 1): return all[key]
      default: return nil
      }
    }

    private func signingIn(_ kind: String) -> JSON? {
      guard let signing, signing.kind == kind else { return nil }
      switch signing.step {
      case 0: return ["step": "starts"]
      case 1:
        return [
          "step": "choose", "label": "How do you pay for it?",
          "options": [
            ["value": "sub", "label": "A subscription", "note": "Pro, Max, Team or Enterprise"],
            ["value": "api", "label": "The Console", "note": "By what is used"],
          ],
        ]
      case 2:
        return kind == "oc"
          ? [
            "step": "type", "label": "Your OpenRouter key", "placeholder": "sk-or-…",
            "secret": true,
          ]
          : [
            "step": "page", "url": "https://login.example.com/", "code": "FAKE-7KQ2", "takes": true,
          ]
      case 3: return ["step": "checks"]
      case -1: return ["step": "failed", "text": "It did not take that code."]
      default: return ["step": "done"]
      }
    }

    /// An invented screen in flat colours, 200 or 600 by 400.
    private static func picture(_ name: String) -> Data {
      let (isPhone, isNight) = (name.contains("phone"), name.contains("night"))
      let (w, h) = (name.contains("computer") ? 600 : isPhone ? 200 : 300, 400)
      let paper: [UInt8] = isNight ? [0x24, 0x1a, 0x1c] : [0xe4, 0xef, 0xf4]
      let ink: [UInt8] = isNight ? [0x3f, 0x32, 0x36] : [0xc8, 0xd8, 0xe0]
      let main: [UInt8] = isNight ? [0x6a, 0xa9, 0xe9] : [0x3a, 0x64, 0xc9]
      func little(_ n: Int, _ bytes: Int) -> [UInt8] {
        (0..<bytes).map { UInt8(truncatingIfNeeded: n >> (8 * $0)) }
      }
      var out = Data("BM".utf8)
      out += little(54 + w * h * 4, 4) + little(0, 4) + little(54, 4) + little(40, 4)
      out += little(w, 4) + little(-h, 4) + little(1, 2) + little(32, 2) + little(0, 24)
      let gap = name.contains("before") ? 30 : 40
      for y in 0..<h {
        for x in 0..<w {
          let isIn = x > w / 12 && x < w - w / 12
          let colour =
            isIn && y > 24 && y < 50 && x < w / 2
            ? main
            : isIn && y > 80 && y < 320 && y % gap < 14
              ? ink : isIn && y > 350 && y < 380 ? main : paper
          out += colour + [0xff]
        }
      }
      return out
    }

    // MARK: What is done

    private func proves(_ body: JSON) -> Reply? {
      guard let typed = body["proof"]?["passcode"]?.text else {
        return Self.no(403, "needs_proof", "This needs your passcode with it.")
      }
      if wrongs >= 5 {
        return Self.no(429, "wait", "Too many wrong passcodes.", ["Retry-After": "28"])
      }
      guard typed == passcode else {
        wrongs += 1
        return Self.no(403, "wrong_passcode", "It wasn't that one.")
      }
      wrongs = 0
      return nil
    }

    private func does(
      _ method: String, _ parts: [String], _ body: JSON, _ query: [String: String]
    ) -> Reply {
      let (a, b) = (parts.first ?? "", parts.count > 1 ? parts[1] : "")
      let (c, d) = (parts.count > 2 ? parts[2] : "", parts.count > 3 ? parts[3] : "")
      if Self.inside.contains(a), !isAwake { return Self.asleep }
      switch (method, a) {
      case ("PUT", "live"):
        looks = body["look"]?.text ?? ""
      case (_, "power"):
        switch b {
        case "wake": wakes()
        case "sleep": sleeps()
        default:
          let named = query["sleeps"].flatMap { Int64($0) }
          let isThat = named == nil || all["power"]?["sleeps"]?.int == named
          if isThat { power(all["power"]!.with(["sleeps": nil])) }
          return Self.yes(["kept": .bool(isThat)])
        }
      case (_, "awake"):
        let keeping = all["load"]?["keeping"]?.list ?? []
        let new: [JSON] =
          b == "stop-rest"
          ? keeping.filter { $0["agent"] == true }
          : c == "stop"
            ? keeping.filter { $0["id"]?.text != b }
            : keeping.map { $0["id"]?.text == b ? $0.with(["kept": true]) : $0 }
        all["load"] = all["load"]?.with(["keeping": .list(new)])
        say("load", nil, ["load"])
      case ("POST", "sessions") where b.isEmpty: return starts(body)
      case (_, "sessions"): return session(method, b, c, d, body)
      case (_, "schedules"): return schedule(method, b, c, body)
      case (_, "artifacts"): return artifact(method, parts, body)
      case ("PATCH", "settings"):
        all["settings"] = all["settings"]?.with((body.object ?? [:]).mapValues { $0 })
        say("settings", nil, ["settings", "me"])
      case (_, "repos"):
        var repos = all["repos"]?["repos"]?.list ?? []
        repos = repos.map { $0.with(["state": "Current, just now"]) }
        all["repos"] = all["repos"]?.with(["repos": .list(repos)])
        say("repo", nil, ["repos"])
      case (_, "agents"): signs(method, b, body["text"]?.text)
      case (_, "connections"): return connection(method, b, c, body)
      case (_, "push"):
        if parts.last == "app" {
          edit(row: "this", of: "tokens", ["rings": .bool(method == "POST")])
          say("token", nil, ["tokens"])
        } else if row("tokens", "this")?["rings"] != true {
          return Self.no(409, "refused", "Notifications are not on for this device.")
        }
      case (_, "tokens"), (_, "devices"), (_, "auth"): return lets(method, a, b, c, body)
      default: return Self.gone
      }
      return Self.yes()
    }

    /// Who may come in: each with the passcode.
    private func lets(_ method: String, _ a: String, _ b: String, _ c: String, _ body: JSON)
      -> Reply
    {
      if let no = proves(body) { return no }
      switch (method, a, b) {
      case ("POST", "tokens", _):
        let id = "t\(n)"
        let made: JSON = [
          "id": .text(id), "name": body["name"] ?? "", "start": "dr_FAK3", "made": .int(now),
          "rings": false, "this": false,
        ]
        all["tokens"] = .list([made] + rows("tokens"))
        say("token", nil, ["tokens"])
        return Self.yes(
          made.with(["token": "dr_FAKE3xQ8mWk2", "url": .text("https://" + Self.address)]))
      case ("DELETE", "tokens", _):
        drop(b, of: "tokens")
        say("token", nil, ["tokens"])
        if b == "this" { stopToken() }
      case ("POST", "devices", _):
        return Self.yes(["url": .text("https://\(Self.address)/link/FAKE4rT7uY1o")])
      case ("DELETE", "devices", _):
        drop(b, of: "devices")
        say("device", ["id": .text(b)], ["devices"])
      case ("DELETE", "auth", "passkeys"):
        drop(c, of: "passkeys")
        say("passkey", nil, ["auth/passkeys", "me"])
      case ("PUT", "auth", "passcode"):
        guard let new = body["passcode"]?.text, (6...12).contains(new.count) else {
          return Self.no(400, "wrong", "A passcode has 6 to 12 digits.")
        }
        passcode = new
        all["settings"] = all["settings"]?.with(["digits": .int(Int64(new.count))])
        say("settings", nil, ["settings", "me"])
      case ("POST", "auth", "out"):
        if c == "everywhere" {
          all["devices"] = []
          say("device", nil, ["devices"])
        } else {
          stopToken()
        }
      default: break
      }
      return Self.yes()
    }

    private func wakes() {
      guard !["awake", "waking"].contains(all["power"]?["state"]?.text) else {
        if all["power"]?["wake"]?["error"] == nil { return }
        return go()
      }
      if all["power"]?["state"]?.text == "stopping" {
        let down = all["power"]?["down"]?.with(["again": true])
        return power(all["power"]!.with(["down": down]))
      }
      go()
      func go() {
        life += 1
        let mine = life
        let began = now
        Task {
          let each = [1.0, 2.0, 1.2, 1.0, 1.6]
          let names = (self.all["repos"]?["repos"]?.list ?? []).compactMap { $0["name"] }
          for (phase, time) in each.enumerated() {
            for part in 0..<4 {
              guard self.life == mine else { return }
              let done = Double(part) / 4
              let repos = names.enumerated().map { i, name -> JSON in
                let at = done * Double(names.count) * 1.3 - Double(i)
                return [
                  "name": name, "state": at > 1 ? "ok" : at > 0 ? "get" : "wait",
                  "part": .double(min(max(at, 0), 1)), "commits": i == 0 && at > 1 ? 5 : 0,
                ]
              }
              self.power([
                "state": "waking", "since": .int(began), "after": 300_000,
                "wake": [
                  "began": .int(began), "phase": .int(Int64(phase)), "part": .double(done),
                  "took": .list(each.prefix(phase).map { .int(Int64($0 * 1000)) }), "usual": 6800,
                  "each": .list(each.map { .int(Int64($0 * 1000)) }),
                  "repos": .list(phase == 4 ? repos : []),
                ],
              ])
              await self.rest(time / 4)
            }
          }
          guard self.life == mine else { return }
          self.logs("woke", "Woke in 7 s", "You, on DevRex on iPhone")
          self.power(["state": "awake", "since": .int(self.now), "after": 300_000])
          self.say("box", ["up": true], ["sessions", "load", "artifacts"])
        }
      }
    }
    private func sleeps() {
      life += 1
      let mine = life
      let total: Int64 = 3_489_660_928
      Task {
        for part in 0..<8 {
          guard self.life == mine else { return }
          let again = self.all["power"]?["down"]?["again"] ?? false
          self.power([
            "state": "stopping", "since": .int(self.now),
            "down": [
              "phase": part == 0 ? 0 : 1, "part": .double(Double(part) / 8),
              "saved": .int(total * Int64(part) / 8), "total": .int(total), "usual": 4000,
              "left": .int(Int64(8 - part) * 500), "again": again,
            ],
          ])
          await self.rest(0.5)
        }
        guard self.life == mine else { return }
        let again = self.all["power"]?["down"]?["again"] == true
        self.logs("slept", "Went to sleep", "You, on DevRex on iPhone. 3.2 GiB saved")
        self.power([
          "state": "asleep", "since": .int(self.now), "after": 300_000,
          "why": "because you said so",
        ])
        if again { self.wakes() }
      }
    }

    private func starts(_ body: JSON) -> Reply {
      let text = body["text"]?.text ?? ""
      let isBare = body["agent"] == "tm"
      let id = "s\(n)"
      add(session: [
        "id": .text(id), "agent": body["agent"] ?? "cc",
        "title": .text(isBare ? "~/code" : String(text.prefix(40))),
        "place": body["repo"] ?? "devbox", "state": isBare ? "idle" : "run",
        "status": isBare ? "Idle" : "Working", "started": .int(now), "preview": [], "activity": [],
        "artifacts": [],
      ])
      if !isBare {
        chats[id] = Self.fresh(chats["list"])
        chat(id, item: ["id": .text("m\(n)"), "k": "you", "text": .text(text)])
        works(id)
      }
      return Self.yes(["id": .text(id)])
    }

    /// Its agent goes on for a moment: a tool, and a few words.
    private func works(_ session: String) {
      let turn = n
      Task {
        await self.rest(0.6)
        let tool: JSON = ["id": .text("t\(turn)"), "name": "Read", "arg": "README.md"]
        self.chat(session, item: ["id": .text("k\(turn)"), "k": "tools", "tools": [tool]])
        await self.rest(0.8)
        self.chat(
          session,
          item: ["id": .text("k\(turn)"), "k": "tools", "tools": [tool.with(["ms": 120])]])
        await self.says(
          "I have read it. It is a small change, and I begin now.", in: session, id: "w\(turn)")
      }
    }

    private func session(_ method: String, _ id: String, _ c: String, _ d: String, _ body: JSON)
      -> Reply
    {
      if c == "resume", let old = row("history", id) {
        if old["gone"] == true {
          return Self.no(409, "refused", "Its transcript is not kept any more.")
        }
        drop(id, of: "history")
        add(session: [
          "id": .text(id), "agent": old["agent"] ?? "cc", "title": old["title"] ?? "",
          "place": "devbox", "state": "run", "status": "Working", "started": .int(now),
          "preview": [], "activity": [], "artifacts": [],
        ])
        return Self.yes(["id": .text(id)])
      }
      guard let it = row("sessions", id) else { return Self.gone }
      switch (method, c) {
      case ("DELETE", _):
        drop(id, of: "sessions")
        let closed: JSON = [
          "id": .text(id), "agent": it["agent"] ?? "cc", "title": it["title"] ?? "",
          "summary": "Closed from the iPhone.", "ended": .int(now), "took": 720_000, "files": 3,
          "tokens": 24_000,
        ]
        all["history"] = .list([closed] + rows("history"))
        say("session", ["id": .text(id), "gone": true], ["sessions", "sessions/" + id, "history"])
      case ("PATCH", _): edit(id, ["title": body["title"]])
      case (_, "answer"):
        guard let ask = it["ask"], ask["id"] == body["ask"] else {
          return Self.no(409, "refused", "It does not ask that any more.")
        }
        let words = (body["answers"]?.list ?? []).map {
          ($0.list ?? []).compactMap(\.text).joined(separator: ", ")
        }
        edit(id, ["ask": nil, "state": "run", "status": "Working"])
        for old in chats[id]?["items"]?.list ?? [] where old["k"] == "ask" {
          guard let chat = chats[id], let key = old["id"]?.text else { continue }
          chats[id] = chat.with([
            "items": .list((chat["items"]?.list ?? []).filter { $0["id"]?.text != key })
          ])
          tell(id, ["drop": .text(key)])
        }
        chat(
          id,
          item: [
            "id": .text("a\(n)"), "k": "you", "text": .text(words.joined(separator: "\n")),
          ])
        works(id)
      case (_, "messages"):
        guard let key = body["id"]?.text, saidIDs.insert(key).inserted else { return Self.yes() }
        messages.append(body["text"]?.text ?? "")
        var item: [String: JSON] = ["id": .text(key), "k": "you", "text": body["text"] ?? ""]
        item["images"] = body["images"]?.list.map { all in
          .list(all.map { .text("/api/v1/uploads/" + ($0.text ?? "")) })
        }
        chat(id, item: .object(item))
        edit(id, ["state": "run", "status": "Thinking"])
        works(id)
      case (_, "stop"):
        edit(id, ["state": "need", "status": "Waiting on you"])
        chat(
          id,
          item: [
            "id": .text("stop\(n)"), "k": "note", "icon": "stop",
            "text": "You stopped it after 41 s",
          ])
      case (_, "wait"): meta(id, ["machine": nil])
      case (_, "model"): meta(id, ["model": body["model"], "effort": body["effort"]])
      case (_, "resume"):
        edit(id, ["state": "run", "status": "Working", "ended": nil, "ask": nil])
        for old in chats[id]?["items"]?.list ?? [] where old["k"] == "dead" {
          tell(id, ["drop": old["id"] ?? ""])
        }
        return Self.yes(["id": .text(id)])
      case (_, "screens"):
        if d == "send" {
          shots = shots.map { shot in
            shot.with(["notes": .list((shot["notes"]?.list ?? []).map { $0.with(["sent": true]) })])
          }
        } else if !d.isEmpty {
          shots = shots.map { shot in
            guard shot["id"]?.text == d else { return shot }
            return shot.with([
              "notes": .list((shot["notes"]?.list ?? []) + [body.with(["sent": false])])
            ])
          }
        }
        say("screens", ["id": .text(id)], ["sessions/\(id)/screens"])
      default: return Self.gone
      }
      return Self.yes()
    }

    private func schedule(_ method: String, _ id: String, _ c: String, _ body: JSON) -> Reply {
      defer { say("schedule", nil, ["schedules"]) }
      if method == "POST", id.isEmpty {
        let new = body.with([
          "id": .text("sc\(n)"), "zone": nil, "next": .int(now + 36_000_000),
          "title": body["title"]?.text?.isEmpty == false ? body["title"] : body["text"],
        ])
        all["schedules"] = .list(rows("schedules") + [new])
        return Self.yes(new)
      }
      guard let it = row("schedules", id) else { return Self.gone }
      if c == "run" { return starts(it) }
      if method == "DELETE" {
        drop(id, of: "schedules")
      } else {
        edit(row: id, of: "schedules", (body.object ?? [:]).mapValues { $0 })
      }
      return Self.yes(row("schedules", id) ?? [:])
    }

    private func artifact(_ method: String, _ parts: [String], _ body: JSON) -> Reply {
      if parts.count == 1 {
        let id = "a\(n)"
        let title = body["title"] ?? "Untitled"
        wholes[id] = [
          "id": .text(id), "title": title, "repo": "", "by": "you", "changed": .int(now),
          "pinned": false, "blocks": [["id": "b1", "t": "h1", "md": title]],
          "markdown": .text("# " + (title.text ?? "")), "comments_": [], "sessions": [],
          "versions": [["n": 1, "by": "you", "note": "Started", "at": .int(now)]], "reading": false,
          "kept": [],
        ]
        order.append(id)
        tell(artifact: id)
        return Self.yes(["id": .text(id)])
      }
      let id = parts[1]
      guard let it = wholes[id] else { return Self.gone }
      let comments = it["comments_"]?.list ?? []
      func comment(_ id: String, _ change: [String: JSON?]) -> JSON {
        .list(comments.map { $0["id"]?.text == id ? $0.with(change) : $0 })
      }
      switch (method, parts.count > 2 ? parts[2] : "") {
      case ("DELETE", ""): whole(id, ["deleted": .int(now)], isWritten: false)
      case ("PATCH", _): whole(id, (body.object ?? [:]).mapValues { $0 }, isWritten: false)
      case (_, "restore"): whole(id, ["deleted": nil], isWritten: false)
      case (_, "blocks"):
        if parts.count > 4 { return Self.yes() }
        guard (it["blocks"]?.list ?? []).contains(where: { $0["id"]?.text == parts[3] }) else {
          return Self.gone
        }
        whole(
          id,
          [
            "by": "you",
            "blocks": .list(
              (it["blocks"]?.list ?? []).map { block in
                guard block["id"]?.text == parts[3] else { return block }
                if let done = body["done"] { return block.with(["done": done]) }
                return block.with(["md": Self.bare(body["markdown"]?.text ?? "")])
              }),
          ])
      case ("DELETE", "comments"):
        whole(
          id, ["comments_": .list(comments.filter { $0["id"]?.text != parts[3] })], isWritten: false
        )
      case (_, "comments") where parts.count == 3:
        whole(
          id, ["comments_": .list(comments + [body.with(["state": "draft"])])], isWritten: false)
      case (_, "comments") where parts[3] == "send":
        whole(
          id,
          [
            "comments_": .list(
              comments.map { $0["state"] == "draft" ? $0.with(["state": "sent"]) : $0 }),
            "writing": "cc",
          ], isWritten: false)
        Task {
          await self.rest(3)
          guard let it = self.wholes[id] else { return }
          self.whole(
            id,
            [
              "comments_": .list(
                (it["comments_"]?.list ?? []).map {
                  $0["state"] == "sent"
                    ? $0.with(["state": "done", "answer": "Done as you said."]) : $0
                }), "writing": nil, "by": "cc",
            ])
        }
        return Self.yes(["id": body["to"]?.text == "new" ? "list" : body["to"] ?? "list"])
      case (_, "comments"):
        whole(
          id, ["comments_": comment(parts[3], ["reply": body["text"], "state": "draft"])],
          isWritten: false)
      case (_, "versions"):
        guard let old = find(parts.prefix(4).joined(separator: "/"), [:]) else { return Self.gone }
        let versions = it["versions"]?.list ?? []
        let newest = versions.compactMap { $0["n"]?.int }.max() ?? 1
        whole(
          id,
          [
            "blocks": old["blocks"],
            "versions": .list(
              versions + [
                [
                  "n": .int(newest + 1), "by": "you", "note": .text("Version \(parts[3]) again"),
                  "at": .int(now),
                ]
              ]),
          ])
      default: return Self.gone
      }
      return Self.yes()
    }
    private static func bare(_ markdown: String) -> JSON {
      var it = markdown[...]
      for mark in ["### ", "## ", "# ", "- [x] ", "- [ ] ", "- ", "> "] where it.hasPrefix(mark) {
        it = it.dropFirst(mark.count)
        break
      }
      return .text(String(it))
    }

    private func signs(_ method: String, _ kind: String, _ text: String?) {
      func tell() { say("agent", nil, ["agents"]) }
      switch method {
      case "DELETE": signing = nil
      case "POST":
        signing = (kind, 0)
        Task {
          await self.rest(0.8)
          if self.signing?.step == 0 { self.signing?.step = 1 }
          self.say("agent", nil, ["agents"])
        }
      default:
        guard let step = signing?.step else { return }
        if text == "wrong" {
          signing?.step = -1
        } else if step == 1 {
          signing?.step = 2
        } else {
          signing?.step = 3
          Task {
            await self.rest(0.8)
            guard self.signing?.step == 3 else { return }
            self.signing?.step = 4
            let models = self.rows("agents").first { $0["kind"] == "cc" }?["models"] ?? []
            self.all["agents"] = .list(
              self.rows("agents").map {
                $0["kind"]?.text == kind
                  ? $0.with(["signedIn": true, "plan": "OpenRouter", "models": models]) : $0
              })
            self.say("agent", nil, ["agents"])
          }
        }
      }
      tell()
    }

    private func connection(_ method: String, _ id: String, _ c: String, _ body: JSON) -> Reply {
      defer { say("connection", nil, ["connections"]) }
      if c == "in" { return Self.yes(["url": "https://login.example.com/connect"]) }
      if method == "DELETE" {
        drop(id, of: "connections")
        return Self.yes()
      }
      guard let address = body["address"]?.text, let host = URL(string: address)?.host() else {
        return Self.no(400, "wrong", "That is no address.")
      }
      let new: JSON = ["id": .text("c\(n)"), "name": .text(host), "state": "in"]
      all["connections"] = .list(rows("connections") + [new])
      return Self.yes()
    }

    // MARK: Lines of a session's own

    nonisolated func open(_ request: URLRequest) -> any Socket { WorldSocket(self, request) }

    /// What a socket hears when it opens, and its place among those who are told.
    fileprivate func joins(
      _ request: URLRequest, _ tap: AsyncThrowingStream<Frame, any Error>.Continuation
    ) -> Bool {
      let parts = (request.url?.path ?? "").split(separator: "/").map(String.init)
      guard manner == .well, knows, isAwake, parts.count == 5,
        request.value(forHTTPHeaderField: "Authorization") == "Bearer " + Self.token,
        row("sessions", parts[3]) != nil
      else { return false }
      asked.append("OPEN " + parts[3...].joined(separator: "/"))
      let id = parts[3]
      nextTap += 1
      let mine = nextTap
      if parts[4] == "chat" {
        let chat = chats[id] ?? Self.fresh(chats["list"])
        tap.yield(.text(String(decoding: JSON.object(["chat": chat]).data, as: UTF8.self)))
        chatTaps[id, default: [:]][mine] = tap
      } else {
        // (a terminal breaks with the rest, and is told nothing of chats)
        chatTaps["terminal " + id, default: [:]][mine] = tap
        tap.yield(.data(Data([1]) + Data(Self.screen(id).utf8)))
        if id == "logs" { Task { await self.prints(mine, "terminal " + id) } }
      }
      return true
    }
    fileprivate func heard(_ size: String) { asked.append("SIZE " + size) }

    private func prints(_ tap: Int, _ key: String) async {
      for n in 0..<1000 {
        await rest(0.9)
        guard let to = chatTaps[key]?[tap] else { return }
        let lines = [
          "GET /planner 200", "src/Day.tsx changed", "build \u{1B}[32mdone\u{1B}[0m 0.4 s",
          "GET /api/day 200",
        ]
        let text = "\u{1B}[90m00:41:\(13 + n % 47)\u{1B}[0m \(lines[n % 4])\r\n"
        to.yield(.data(Data([0]) + Data(text.utf8)))
      }
    }
    fileprivate static let prompt = "\u{1B}[32m~/code\u{1B}[0m "
    private static func screen(_ id: String) -> String {
      let (green, dim, off) = ("\u{1B}[32m", "\u{1B}[90m", "\u{1B}[0m")
      let lines =
        id == "code"
        ? [
          "\(green)~/code\(off) ls", "devbox  devrex  dotfiles  feed  moi  stellar", "",
          "\(green)~/code\(off) cd moi && cargo test --quiet", "running 412 tests",
          "\(dim)........................................\(off)",
          "\(green)test result: ok.\(off) 412 passed; 0 failed", "", prompt,
        ]
        : id == "logs"
          ? [
            "\(green)~/code/stellar\(off) tail -f dev.log",
            "\(dim)00:40:58\(off) dev server on :5173",
            "\(dim)00:41:02\(off) GET / 200", "",
          ]
          : [
            "\(green)~/code/devrex\(off) qa web --route /sessions",
            "\(dim)dev stack up in 2.1 s\(off)",
            "", "scrolled 500 rows in 4.1 s",
            "frame p50 \(green)4.2 ms\(off)  p95 \(green)6.8 ms\(off)  dropped \(green)0\(off)",
            "\(green)✓ passed\(off)", "", "\(green)~/code/devrex\(off) ",
          ]
      return "\u{1B}[H\u{1B}[2J\u{1B}[3J" + lines.joined(separator: "\r\n")
    }
  }

  /// A line of an invented session: its chat, or a shell that says a little and repeats what is typed.
  nonisolated private final class WorldSocket: Socket {
    private let world: World
    private let request: URLRequest
    private let frames: AsyncThrowingStream<Frame, any Error>
    private let tap: AsyncThrowingStream<Frame, any Error>.Continuation
    private let shell = Shell()
    private actor Shell {
      var isIn = false
      var line = ""
      func joins(
        _ world: World, _ request: URLRequest,
        _ tap: AsyncThrowingStream<Frame, any Error>.Continuation
      ) async -> Bool {
        if isIn { return true }
        isIn = true
        return await world.joins(request, tap)
      }
      /// What comes back for what was typed; nil at the end.
      func types(_ text: String) -> String? {
        var out = ""
        for letter in text {
          switch letter {
          case "\r", "\n", "\r\n":
            let words = line
            line = ""
            if words == "exit" { return nil }
            out += "\r\n" + (words.isEmpty ? "" : "\(words): done\r\n") + World.prompt
          case "\u{7F}":
            if !line.isEmpty {
              line.removeLast()
              out += "\u{8} \u{8}"
            }
          case let it where it.isASCII && it.asciiValue! < 32: break
          default:
            line.append(letter)
            out.append(letter)
          }
        }
        return out
      }
    }

    init(_ world: World, _ request: URLRequest) {
      self.world = world
      self.request = request
      (frames, tap) = AsyncThrowingStream<Frame, any Error>.makeStream()
    }

    func next() async throws -> Frame {
      guard await shell.joins(world, request, tap) else { throw URLError(.badServerResponse) }
      for try await frame in frames { return frame }
      throw URLError(.networkConnectionLost)
    }
    func send(_ frame: Frame) async throws {
      switch frame {
      case .text(let words): await world.heard(words)
      case .data(let bytes):
        if let back = await shell.types(String(decoding: bytes, as: UTF8.self)) {
          if !back.isEmpty { tap.yield(.data(Data([0]) + Data(back.utf8))) }
        } else {
          tap.yield(.text("{\"ended\":true}"))
        }
      }
    }
    func ping(_ back: @escaping @Sendable () -> Void) { back() }
    func close() { tap.finish() }
  }

  nonisolated extension JSON {
    /// With these others; nil takes one away.
    fileprivate func with(_ change: [String: JSON?]) -> JSON {
      var it = object ?? [:]
      for (key, value) in change { it[key] = value }
      return .object(it)
    }
    /// Every moment in it, by so many milliseconds.
    fileprivate func moved(_ by: Double) -> JSON {
      switch self {
      case .int(let n) where n > 1_500_000_000_000 && n < 2_500_000_000_000: .int(n + Int64(by))
      case .double(let n) where n > 1.5e12 && n < 2.5e12: .int(Int64(n + by))
      case .list(let all): .list(all.map { $0.moved(by) })
      case .object(let all): .object(all.mapValues { $0.moved(by) })
      default: self
      }
    }
  }
#endif
