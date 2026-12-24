import AppIntents

struct GoHome: AppIntent {
    static let title: LocalizedStringResource = "Take me home"
    static let description = IntentDescription("Starts the route home on the dash.")
    static let authenticationPolicy = IntentAuthenticationPolicy.alwaysAllowed

    @MainActor
    func perform() async throws -> some IntentResult & ProvidesDialog {
        try start(Engine.shared.places.home)
    }
}

struct GoToWork: AppIntent {
    static let title: LocalizedStringResource = "Take me to work"
    static let description = IntentDescription("Starts the route to work on the dash.")
    static let authenticationPolicy = IntentAuthenticationPolicy.alwaysAllowed

    @MainActor
    func perform() async throws -> some IntentResult & ProvidesDialog {
        try start(Engine.shared.places.work)
    }
}

struct GoToFavourite: AppIntent {
    static let title: LocalizedStringResource = "Take me to a favourite"
    static let description = IntentDescription("Starts the route to one of your favourites.")
    static let authenticationPolicy = IntentAuthenticationPolicy.alwaysAllowed

    @Parameter(title: "Favourite")
    var place: Favourite

    @MainActor
    func perform() async throws -> some IntentResult & ProvidesDialog {
        try start(place.info)
    }
}

struct StopTrip: AppIntent {
    static let title: LocalizedStringResource = "Stop the route"
    static let description = IntentDescription("Ends the route. The map stays on the dash.")
    static let authenticationPolicy = IntentAuthenticationPolicy.alwaysAllowed

    @MainActor
    func perform() async throws -> some IntentResult & ProvidesDialog {
        Engine.shared.stopTrip()
        return .result(dialog: "Route stopped")
    }
}

/// For a shortcut in the share sheet: an extension of our own would use up one more app identifier.
struct OpenLink: AppIntent {
    static let title: LocalizedStringResource = "Open link in Mapache"
    static let description = IntentDescription(
        "Starts the route to a place shared from Google Maps, Apple Maps or Waze.")
    static let authenticationPolicy = IntentAuthenticationPolicy.alwaysAllowed

    @Parameter(title: "Link or text")
    var link: String

    @MainActor
    func perform() async throws -> some IntentResult & ProvidesDialog {
        let engine = Engine.shared
        switch await engine.follow(link: link) {
        case .noConnection: throw TripError.noConnection
        case .notUnderstood, .noPlace: throw TripError.unknownLink
        case .severalPlaces: return .result(dialog: "Choose the place in Mapache")
        case nil: break
        }
        if engine.status.openingLink { return .result(dialog: "Looking for the place") }
        guard let place = engine.status.trip?.destination else { throw TripError.unknownLink }
        return .result(dialog: "On our way to \(place.name)")
    }
}

/// For an automation that runs when the Bluetooth of the motorcycle connects.
struct ConnectToDash: AppIntent {
    static let title: LocalizedStringResource = "Connect to the dash"
    static let description = IntentDescription("Wakes Mapache up when the motorcycle is switched on.")
    static let authenticationPolicy = IntentAuthenticationPolicy.alwaysAllowed

    func perform() async throws -> some IntentResult {
        let found = await Engine.shared.waitForDash()
        LogFile.shared.add("app", "shortcut ended, dash \(found ? "found" : "not found")")
        return .result()
    }
}

@MainActor
private func start(_ place: PlaceInfo?) throws -> some IntentResult & ProvidesDialog {
    guard let place else { throw TripError.notSaved }
    Engine.shared.go(to: place)
    return .result(dialog: "On our way to \(place.name)")
}

private enum TripError: Error, CustomLocalizedStringResourceConvertible {
    case notSaved, unknownLink, noConnection

    var localizedStringResource: LocalizedStringResource {
        switch self {
        case .notSaved: "Save that place in Mapache first."
        case .unknownLink: "That link has no place Mapache understands"
        case .noConnection: "There is no connection to open that link"
        }
    }
}

struct Favourite: AppEntity {
    static let typeDisplayRepresentation = TypeDisplayRepresentation(name: "Favourite")
    static let defaultQuery = FavouriteQuery()

    let info: PlaceInfo
    var id: String { info.id }
    var displayRepresentation: DisplayRepresentation { DisplayRepresentation(title: "\(info.name)") }
}

struct FavouriteQuery: EntityStringQuery {
    @MainActor
    func entities(for identifiers: [String]) async throws -> [Favourite] {
        all.filter { identifiers.contains($0.id) }
    }

    @MainActor
    func entities(matching string: String) async throws -> [Favourite] {
        all.filter { $0.info.name.localizedStandardContains(string) }
    }

    @MainActor
    func suggestedEntities() async throws -> [Favourite] { all }

    @MainActor
    private var all: [Favourite] { Engine.shared.places.favourites.map(Favourite.init) }
}

struct MapacheShortcuts: AppShortcutsProvider {
    static var appShortcuts: [AppShortcut] {
        AppShortcut(
            intent: GoHome(),
            phrases: [
                "Take me home with \(.applicationName)",
                "\(.applicationName), take me home",
            ],
            shortTitle: "Take me home", systemImageName: "house.fill")
        AppShortcut(
            intent: GoToWork(),
            phrases: [
                "Take me to work with \(.applicationName)",
                "\(.applicationName), take me to work",
            ],
            shortTitle: "Take me to work", systemImageName: "briefcase.fill")
        AppShortcut(
            intent: GoToFavourite(),
            phrases: [
                "Take me to \(\.$place) with \(.applicationName)",
                "Take me to a favourite with \(.applicationName)",
            ],
            shortTitle: "Take me to a favourite", systemImageName: "star.fill")
        AppShortcut(
            intent: StopTrip(),
            phrases: [
                "Stop the route in \(.applicationName)",
                "\(.applicationName), stop the route",
            ],
            shortTitle: "Stop the route", systemImageName: "xmark")
        AppShortcut(
            intent: OpenLink(),
            phrases: ["Open a link in \(.applicationName)"],
            shortTitle: "Open link in Mapache", systemImageName: "link")
        AppShortcut(
            intent: ConnectToDash(),
            phrases: ["Connect \(.applicationName) to the dash"],
            shortTitle: "Connect to the dash", systemImageName: "dot.radiowaves.left.and.right")
    }
}
