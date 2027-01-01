nonisolated class Prop: Model {
  var flash: Float { 0 }
  static func make(_ thing: Thing) -> Prop { Prop(root: Node()) }
  func stand(_ life: Life, _ body: Body) {}
}
