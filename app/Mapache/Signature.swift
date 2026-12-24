import UserNotifications

enum Signature {
    /// With a free Apple account it lasts seven days, and then iOS does not open the app any more.
    /// The profile is signed, but the property list inside is plain text.
    static let ends: Date? = {
        guard let url = Bundle.main.url(forResource: "embedded", withExtension: "mobileprovision"),
            let profile = try? Data(contentsOf: url),
            let start = profile.range(of: Data("<?xml".utf8))?.lowerBound,
            let end = profile.range(of: Data("</plist>".utf8), in: start..<profile.endIndex),
            let plist = try? PropertyListSerialization.propertyList(
                from: profile[start..<end.upperBound], format: nil)
        else { return nil }
        return (plist as? [String: Any])?["ExpirationDate"] as? Date
    }()

    /// Leaves a notice for the day before, that a new signature moves. Without a question: iOS puts
    /// it quietly among the others.
    static func warnBeforeEnd() async {
        guard let ends, ends.timeIntervalSinceNow > 86_400 else { return }
        let center = UNUserNotificationCenter.current()
        let isAllowed = try? await center.requestAuthorization(options: [.alert, .provisional])
        guard isAllowed == true else { return }
        let content = UNMutableNotificationContent()
        content.title = String(localized: "Mapache stops opening tomorrow")
        content.body = String(localized: "Its signature ends. Renew it where you installed it from.")
        let trigger = UNTimeIntervalNotificationTrigger(
            timeInterval: ends.timeIntervalSinceNow - 86_400, repeats: false)
        try? await center.add(
            UNNotificationRequest(identifier: "signature", content: content, trigger: trigger))
    }
}
