import SwiftUI

@main
struct TrazadaApp: App {
    var body: some Scene {
        WindowGroup {
            Text(verbatim: "Trazada \(coreVersion())")
        }
    }
}
