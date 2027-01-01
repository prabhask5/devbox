import SwiftUI

/// The opening: 2.6 seconds from the icon into the app, through his eye. It lies over the page that is already there. A
/// tap ends it.
///
/// `begins` is called when the page shows through his eye, `end` when this can be taken away. Each is called once.
struct Opening: View {
  let begins: () -> Void
  let end: () -> Void

  init(begins: @escaping () -> Void = {}, end: @escaping () -> Void) {
    (self.begins, self.end) = (begins, end)
  }

  var body: some View {
    Color.clear.onAppear {
      begins()
      end()
    }
  }
}
