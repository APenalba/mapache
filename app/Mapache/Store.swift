import Foundation

enum UnitChoice: String, CaseIterable {
    case automatic, metric, miles

    static var chosen: UnitChoice {
        UserDefaults.standard.string(forKey: "units").flatMap(UnitChoice.init) ?? .automatic
    }

    var units: Units {
        let region = Locale.current.measurementSystem
        return switch self {
        case .metric: .metric
        case .automatic where region == .metric: .metric
        case .automatic, .miles: region == .uk ? .yards : .feet
        }
    }
}

/// What stays on the phone between rides, one JSON file each.
enum Store {
    /// Readable with the phone locked, as long as it was unlocked once since it was switched on.
    static var protection: [FileAttributeKey: Any] {
        [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication]
    }

    static let folder: URL = {
        let url = URL.applicationSupportDirectory
        try? FileManager.default.createDirectory(
            at: url, withIntermediateDirectories: true, attributes: protection)
        return url
    }()

    /// Not worth a place in the backup: it can be downloaded again.
    static let maps: URL = {
        var url = folder.appending(path: "maps")
        try? FileManager.default.createDirectory(
            at: url, withIntermediateDirectories: true, attributes: protection)
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? url.setResourceValues(values)
        return url
    }()

    @MainActor static func load<Value: Decodable>(_ name: String) -> Value? {
        guard let data = read(name) else { return nil }
        do {
            return try JSONDecoder().decode(Value.self, from: data)
        } catch {
            setAside(name, because: error)
            return nil
        }
    }

    /// Fills in what an older version did not know yet.
    @MainActor static func load<Value: Codable>(_ name: String, over initial: Value) -> Value {
        guard let data = read(name) else { return initial }
        do {
            let known = try JSONSerialization.jsonObject(with: JSONEncoder().encode(initial))
            let saved = try JSONSerialization.jsonObject(with: data)
            guard let known = known as? [String: Any], let saved = saved as? [String: Any] else {
                return initial
            }
            let whole = try JSONSerialization.data(withJSONObject: known.merging(saved) { $1 })
            return try JSONDecoder().decode(Value.self, from: whole)
        } catch {
            setAside(name, because: error)
            return initial
        }
    }

    /// There are files that could not be opened, as happens before the first unlock of the phone.
    /// They are not written until a read has worked, or what they hold would be lost.
    @MainActor static var hasUnread: Bool { !unread.isEmpty }
    @MainActor private static var unread: Set<String> = []

    @MainActor private static func read(_ name: String) -> Data? {
        do {
            let data = try Data(contentsOf: folder.appending(path: name))
            unread.remove(name)
            return data
        } catch CocoaError.fileReadNoSuchFile {
            unread.remove(name)
        } catch {
            unread.insert(name)
            LogFile.shared.add("store", "\(name) cannot be opened: \(error)")
        }
        return nil
    }

    /// Keeps a damaged file under another name, because this one will be written again.
    private static func setAside(_ name: String, because error: any Error) {
        LogFile.shared.add("store", "\(name) is damaged: \(error)")
        let damaged = folder.appending(path: "damaged-\(name)")
        try? FileManager.default.removeItem(at: damaged)
        try? FileManager.default.moveItem(at: folder.appending(path: name), to: damaged)
    }

    @MainActor static func remove(_ name: String) {
        unread.remove(name)
        try? FileManager.default.removeItem(at: folder.appending(path: name))
    }

    @MainActor static func save(_ value: some Encodable, as name: String) {
        guard !unread.contains(name) else { return }
        do {
            try JSONEncoder().encode(value).write(
                to: folder.appending(path: name),
                options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
        } catch {
            LogFile.shared.add("store", "\(name) cannot be written: \(error)")
        }
    }
}

struct UnfinishedTrip: Codable {
    static let file = "trip.json"
    static let lifetime: TimeInterval = 3 * 3600

    let destination: PlaceInfo
    let date: Date
}

struct Places: Codable, Equatable {
    var home: PlaceInfo?
    var work: PlaceInfo?
    var favourites: [PlaceInfo] = []
    var recents: [PlaceInfo] = []

    mutating func remember(_ place: PlaceInfo) {
        recents.removeAll { $0.isSame(as: place) }
        recents.insert(place, at: 0)
        recents = Array(recents.prefix(20))
    }

    func isFavourite(_ place: PlaceInfo) -> Bool {
        favourites.contains { $0.isSame(as: place) }
    }

    mutating func toggleFavourite(_ place: PlaceInfo) {
        if isFavourite(place) {
            favourites.removeAll { $0.isSame(as: place) }
        } else {
            favourites.append(place)
        }
    }

    /// Recents that are not already one tap away.
    var otherRecents: [PlaceInfo] {
        let shown = favourites + [home, work].compactMap { $0 }
        return recents.filter { recent in !shown.contains { $0.isSame(as: recent) } }
    }
}

extension PlaceInfo: Identifiable {
    public var id: String { "\(latitude),\(longitude),\(name)" }

    /// The same door, whatever each service calls it: closer than about 30 m.
    func isSame(as other: PlaceInfo) -> Bool {
        abs(latitude - other.latitude) < 0.0003 && abs(longitude - other.longitude) < 0.0004
    }
}

/// By what is in the file, which version wrote it.
private struct OptionsFile: Decodable {
    struct Anything: Decodable { init(from decoder: any Decoder) {} }

    /// The names 0.5.1 had for what is several options now.
    let speak: Bool?
    let waze: Bool?
    let directions: Anything?
}

extension Options {
    /// Those of the rider. What they had switched off in an older version stays off.
    @MainActor static func saved(over initial: Options) -> Options {
        let file: OptionsFile? = Store.load("options.json")
        var initial = initial
        if file?.speak == false { (initial.directions, initial.alertSound) = (.off, .tone) }
        if file?.waze == false { initial.asksWaze = false }
        // "Never" is not written, and must not be taken for something an old version did not know.
        if file?.directions != nil { (initial.changeRouteFromMin, initial.beepOverKmh) = (nil, nil) }
        return Store.load("options.json", over: initial)
    }

    static let initial = Options(
        avoidTolls: false, avoidMotorways: false, avoidFerries: false, changeRouteFromMin: 3,
        units: .metric, directions: .all, speakStreets: true, alertCameras: true,
        alertPolice: true, alertHazards: true, alertJams: true, alertSound: .voiceAndTone,
        alertTiming: .normal, beepOverKmh: 5, quality: .balanced, appearance: .automatic,
        zoom: 0, unconfirmedLimits: false)

    var speaks: Bool {
        get { directions != .off }
        set { directions = newValue ? .all : .off }
    }

    var asksWaze: Bool {
        get { alertPolice || alertHazards || alertJams }
        set { (alertPolice, alertHazards, alertJams) = (newValue, newValue, newValue) }
    }
}
