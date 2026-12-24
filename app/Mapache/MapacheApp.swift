import BackgroundTasks
import SwiftUI

@main
struct MapacheApp: App {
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
        .backgroundTask(.appRefresh(Refresh.name)) {
            await Refresh.ask()
            await Engine.shared.wake("refresh")
        }
    }
}

/// The motorcycle only wakes an app that is still in memory. Being started now and then puts it
/// back there after iOS has closed it.
@MainActor
enum Refresh {
    nonisolated static let name = "mapache.refresh"

    static var isAllowed: Bool { UIApplication.shared.backgroundRefreshStatus == .available }

    static func ask() {
        let request = BGAppRefreshTaskRequest(identifier: name)
        request.earliestBeginDate = .now + 1800
        do {
            try BGTaskScheduler.shared.submit(request)
        } catch {
            LogFile.shared.add("app", "no refresh in the background: \(error.localizedDescription)")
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
        Refresh.ask()
        Engine.shared.wake("launch, \(application.applicationState.name), \(reason)")
        return true
    }
}
