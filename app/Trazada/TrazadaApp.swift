import SwiftUI

@main
struct TrazadaApp: App {
    @UIApplicationDelegateAdaptor(AppDelegate.self) private var delegate
    @Environment(\.scenePhase) private var phase

    var body: some Scene {
        WindowGroup {
            MainScreen()
                .environment(Engine.shared)
                .onOpenURL { Engine.shared.open($0) }
        }
        .onChange(of: phase, initial: true) { _, phase in
            Engine.shared.isVisible = phase == .active
        }
    }
}

/// iOS also starts the app without any screen, when the motorcycle or the rider moves.
final class AppDelegate: NSObject, UIApplicationDelegate {
    func application(
        _ application: UIApplication,
        didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]? = nil
    ) -> Bool {
        let reason = options?[.location] != nil ? "location" : "other"
        Engine.shared.start(reason: "launch, \(application.applicationState.name), \(reason)")
        return true
    }
}
