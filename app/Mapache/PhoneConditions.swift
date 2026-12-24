import AVFoundation
import UIKit

/// Writes to the log what the phone was going through: heat, battery, memory, sound.
@MainActor
final class PhoneConditions {
    var onChange: () -> Void = {}

    var isPlugged: Bool {
        [.charging, .full].contains(UIDevice.current.batteryState)
    }

    func start() {
        UIDevice.current.isBatteryMonitoringEnabled = true
        let app = UIApplication.self
        let events: [Notification.Name: String] = [
            app.didEnterBackgroundNotification: "in the background",
            app.willEnterForegroundNotification: "coming to the foreground",
            app.willTerminateNotification: "terminated",
            app.didReceiveMemoryWarningNotification: "memory warning",
            app.protectedDataWillBecomeUnavailableNotification: "phone locked",
            app.protectedDataDidBecomeAvailableNotification: "phone unlocked",
            ProcessInfo.thermalStateDidChangeNotification: "temperature changed",
            .NSProcessInfoPowerStateDidChange: "low power mode changed",
            app.backgroundRefreshStatusDidChangeNotification: "refresh in the background changed",
            UIDevice.batteryStateDidChangeNotification: "charger changed",
            UIDevice.batteryLevelDidChangeNotification: "battery changed",
            AVAudioSession.routeChangeNotification: "sound output changed",
            AVAudioSession.interruptionNotification: "sound interrupted",
        ]
        for (name, text) in events {
            NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) {
                [weak self] _ in
                MainActor.assumeIsolated {
                    Self.log(text)
                    self?.onChange()
                }
            }
        }
        Self.log("start")
    }

    private static func log(_ event: String) {
        let process = ProcessInfo.processInfo
        let heat = ["cool", "warm", "hot", "critical"]
        let device = UIDevice.current
        let outputs = AVAudioSession.sharedInstance().currentRoute.outputs.map(\.portType.rawValue)
        LogFile.shared.add(
            "phone",
            """
            \(event); battery \(Int(device.batteryLevel * 100)) %, \
            \(device.batteryState == .unplugged ? "unplugged" : "plugged"), \
            \(heat[min(process.thermalState.rawValue, 3)])\
            \(process.isLowPowerModeEnabled ? ", low power mode" : "")\
            \(Refresh.isAllowed ? "" : ", no refresh in the background"), \
            sound to \(outputs.joined(separator: "+"))
            """)
    }
}

extension UIApplication.State {
    var name: String {
        switch self {
        case .active: "active"
        case .inactive: "inactive"
        case .background: "background"
        @unknown default: "unknown"
        }
    }
}
