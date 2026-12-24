import CoreLocation
import SwiftUI

/// Joins the core with the phone: feeds it, carries out what it asks for, and decides when the app
/// has to be awake. The screens read everything from here.
@MainActor
@Observable
final class Engine {
    static let shared = Engine()

    private(set) var status: Status
    private(set) var permission: CLAuthorizationStatus
    private(set) var seesWholePosition = true
    /// Taken for good until iOS answers, or every start would say that there is none.
    private(set) var connection: Connection = .free
    private(set) var bluetooth: BluetoothState = .unknown
    /// When the dash was last connected.
    private(set) var bikeSeen = UserDefaults.standard.object(forKey: "bikeSeen") as? Date {
        didSet { UserDefaults.standard.set(bikeSeen, forKey: "bikeSeen") }
    }
    private(set) var isLowPower = ProcessInfo.processInfo.isLowPowerModeEnabled
    /// Without it iOS may not start the app again once it has closed it.
    private(set) var refreshesInBackground = Refresh.isAllowed
    /// When the shortcut that finds the dash last ran, by itself or by hand.
    private(set) var shortcutRan = UserDefaults.standard.object(forKey: "shortcutRan") as? Date {
        didSet { UserDefaults.standard.set(shortcutRan, forKey: "shortcutRan") }
    }
    let signatureEnds = Signature.ends
    /// Why the last link led nowhere, until the rider has read it.
    var linkProblem: LinkProblem?
    /// The same, for the shortcut that waits for it.
    @ObservationIgnored private var linkAnswer: LinkProblem?
    /// Asked to go home or to work without that place saved, until the rider has read it.
    var isPlaceMissing = false
    /// The trip that the rider has just stopped, while it can be taken up again.
    private(set) var endedTrip: PlaceInfo?
    var places: Places {
        didSet {
            Store.save(places, as: "places.json")
            sharePlaces()
            MapacheShortcuts.updateAppShortcutParameters()
        }
    }
    var options: Options {
        didSet {
            Store.save(options, as: "options.json")
            core.setOptions(options: options)
            log("options", "\(options)")
        }
    }
    var isVisible = false {
        didSet {
            guard isVisible != oldValue else { return }
            core.appVisible(visible: isVisible)
            log("app", isVisible ? "on screen" : "off screen")
            if isVisible {
                applyUnits()
                watchBluetooth()
                stayAwake(seconds: 5)
                resumeTrip()
            }
            tick()
        }
    }

    @ObservationIgnored private let core: Mapache
    @ObservationIgnored private let dash: DashLink
    @ObservationIgnored private let position = RiderPosition()
    @ObservationIgnored private let network = Network()
    @ObservationIgnored private let connectionWatch = ConnectionWatch()
    @ObservationIgnored private var bluetoothWatch: BluetoothWatch?
    @ObservationIgnored private let voice: Voice
    @ObservationIgnored private let conditions = PhoneConditions()
    @ObservationIgnored private var timer: Timer?
    @ObservationIgnored private var background = UIBackgroundTaskIdentifier.invalid
    @ObservationIgnored private var awakeUntil: UInt64 = 0
    @ObservationIgnored private var hasLoggedPlace = false
    @ObservationIgnored private var unfinished: UnfinishedTrip?
    @ObservationIgnored private var forgetting: Task<Void, Never>?

    private init() {
        let setup = Self.setup()
        #if DEBUG
            core = Demo.screen == nil ? Mapache(setup: setup) : DemoCore(setup: setup)
            places = Demo.screen == nil ? Store.load("places.json", over: Places()) : Demo.places
        #else
            core = Mapache(setup: setup)
            places = Store.load("places.json", over: Places())
        #endif
        options = Options.saved(over: .initial)
        dash = DashLink(core: core)
        voice = Voice(language: Self.language)
        status = core.status(nowMs: Clock.nowMs)
        permission = position.permission
        start()
    }

    private static var language: String {
        Bundle.main.preferredLocalizations.first?.hasPrefix("es") == true ? "es" : "en"
    }

    private static func setup() -> Setup {
        Setup(
            seed: Data((0..<32).map { _ in UInt8.random(in: .min ... .max) }),
            mapFolder: Store.maps.path(percentEncoded: false),
            saved: Store.load("core.json"), language: language)
    }

    /// From `init`, because Siri or a shortcut may be the first to need the engine.
    private func start() {
        let version = Bundle.main.infoDictionary?["CFBundleShortVersionString"] ?? "?"
        log("app", "start, version \(version), iOS \(UIDevice.current.systemVersion)")
        core.setOptions(options: options)
        applyUnits()
        // The settings write the choice of units there.
        NotificationCenter.default.addObserver(
            forName: UserDefaults.didChangeNotification, object: nil, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.applyUnits() }
        }
        sharePlaces()
        conditions.onChange = { [weak self] in
            self?.isLowPower = ProcessInfo.processInfo.isLowPowerModeEnabled
            self?.refreshesInBackground = Refresh.isAllowed
            self?.readAgain()
        }
        conditions.start()
        dash.onPresence = { [weak self] in
            self?.bikeSeen = .now
            self?.stayAwake(seconds: 20)
            self?.resumeTrip()
            self?.tick()
        }
        position.onLocation = { [weak self] in self?.located($0) }
        position.onWake = { [weak self] in self?.wake($0) }
        position.onPermission = { [weak self] in
            self?.permission = $0
            self?.seesWholePosition = self?.position.isPrecise ?? true
            self?.watchBluetooth()
        }
        connectionWatch.start { [weak self] in
            self?.connection = $0
            self?.core.setConnection(connection: $0)
        }
        dash.start()
        Task { await Signature.warnBeforeEnd() }
    }

    /// Something happened that may mean that the motorcycle is there: look for it for a while.
    func wake(_ reason: String) {
        log("app", "awake: \(reason)")
        stayAwake(seconds: 20)
        tick()
    }

    /// Waits for the dash, for as long as iOS lets a shortcut run.
    func waitForDash() async -> Bool {
        shortcutRan = .now
        wake("shortcut")
        for _ in 0..<40 where !dash.isPresent {
            try? await Task.sleep(for: .milliseconds(500))
        }
        return dash.isPresent
    }

    /// The picture on the dash. Drawing it may take a few milliseconds, so not on the main thread.
    nonisolated func preview() async -> UIImage? {
        guard let jpeg = core.preview(nowMs: Clock.nowMs) else { return nil }
        return UIImage(data: jpeg)?.preparingForDisplay()
    }

    /// Another number means that ``overview()`` has news. `nil` while nobody can see a map.
    var overviewNews: UInt64? { isVisible ? status.overviewRevision : nil }

    nonisolated func overview() async -> Overview {
        core.overview()
    }

    /// What a turn and a camera sound like, to set the volume of the helmet before leaving.
    func trySound() {
        voice.beep()
        let example = String(localized: "In 200 metres, turn right")
        voice.speak([Spoken(text: example, language: nil)])
    }

    func askPermission() {
        position.askPermission()
    }

    // MARK: The rider

    /// Answers arrive in ``searchResults()``. An empty text forgets the last search.
    func search(_ text: String) {
        core.search(text: text)
        work()
    }

    func searchNow(_ text: String) {
        core.searchSubmit(text: text)
        work()
    }

    func searchResults() -> SearchResults {
        core.searchResults()
    }

    func go(to place: PlaceInfo) {
        places.remember(place)
        core.go(nowMs: Clock.nowMs, place: place)
        departed()
    }

    @discardableResult
    func go(toLink text: String) -> Bool {
        let understood = core.goToLink(nowMs: Clock.nowMs, text: text)
        log("link in", understood ? "understood" : "not understood, \(text.count) characters")
        (linkProblem, linkAnswer) = (understood ? nil : .notUnderstood, nil)
        if understood { departed() }
        return understood
    }

    /// For Siri and shortcuts, which say how it ended: waits a little to know where the link leads.
    func follow(link: String) async -> LinkProblem? {
        guard go(toLink: link) else {
            linkProblem = nil
            return .notUnderstood
        }
        for _ in 0..<30 where status.openingLink && linkAnswer == nil {
            try? await Task.sleep(for: .milliseconds(500))
        }
        // Several places stay, for the screen to offer them.
        if linkProblem != .severalPlaces { linkProblem = nil }
        return linkAnswer
    }

    /// A link that was copied in another app. Looking for one does not bring up the notice of iOS.
    func hasCopiedLink() async -> Bool {
        let found = try? await UIPasteboard.general.detectedPatterns(
            for: [\.probableWebURL, \.links])
        return found?.isEmpty == false
    }

    func goToCopiedLink() {
        let board = UIPasteboard.general
        go(toLink: board.string ?? board.url?.absoluteString ?? "")
    }

    /// `routesId` tells which list the rider was looking at: it may have changed since.
    func choose(route index: Int, of routesId: UInt32) {
        core.chooseRoute(routesId: routesId, index: UInt8(clamping: index))
        tick()
    }

    func stopTrip() {
        if let trip = status.trip, trip.phase != .arrived {
            endedTrip = trip.destination
            forgetting?.cancel()
            forgetting = Task {
                try? await Task.sleep(for: .seconds(8))
                if !Task.isCancelled { endedTrip = nil }
            }
        }
        core.stop()
        tick()
    }

    func undoStop() {
        if let endedTrip { go(to: endedTrip) }
    }

    func pairBike() {
        dash.pair()
    }

    /// `mapache://go?to=home`, `?to=work`, `?ll=49.61,6.13&name=...` or `?q=` and a link or text.
    func open(_ url: URL) {
        let items = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems ?? []
        let values = Dictionary(items.map { ($0.name, $0.value ?? "") }) { first, _ in first }
        if url.host() == "stop" {
            stopTrip()
        } else if let name = values["to"] {
            let saved = name == "home" ? places.home : name == "work" ? places.work : nil
            isPlaceMissing = saved == nil
            if let saved { go(to: saved) }
        } else if let numbers = values["ll"]?.split(separator: ",").compactMap({ Double($0) }),
            numbers.count == 2, abs(numbers[0]) <= 90, abs(numbers[1]) <= 180
        {
            let name = values["name"] ?? values["ll"] ?? ""
            go(to: PlaceInfo(name: name, detail: "", latitude: numbers[0], longitude: numbers[1]))
        } else {
            go(toLink: values["q"] ?? "")
        }
    }

    // MARK: The map to download

    func showRegions() {
        core.showRegions()
        work()
    }

    /// Looks at every file, so not on the main thread.
    nonisolated func regions() async -> [Region] {
        core.regions()
    }

    /// There is no room on the phone for the map.
    var isStorageFull: Bool { core.isStorageFull() }

    var isDownloadStuck: Bool { core.isDownloadStuck(nowMs: Clock.nowMs) }

    func download(region: Region) {
        log("map", "download \(region.id), \(region.kept) of \(region.count) pieces are here")
        core.downloadRegion(id: region.id)
        work()
    }

    /// What is here stays.
    func cancel(region: Region) {
        log("map", "cancel \(region.id)")
        core.cancelRegion(id: region.id)
    }

    func remove(region: Region) {
        log("map", "remove \(region.id)")
        core.removeRegion(id: region.id)
    }

    // MARK: Keeping the core going

    private func departed() {
        forgetting?.cancel()
        endedTrip = nil
        stayAwake(seconds: 20)
        tick()
    }

    private func located(_ location: CLLocation) {
        if !hasLoggedPlace {
            hasLoggedPlace = true
            log("position", "first one, within \(Int(location.horizontalAccuracy)) m")
        }
        core.located(location: Location(location))
        work()
    }

    private func tick() {
        let now = Clock.nowMs
        dash.look()
        work()
        status = core.status(nowMs: now)
        keepTrip()

        position.turn(on: status.wantsPosition && permission != .notDetermined)
        UIApplication.shared.isIdleTimerDisabled =
            isVisible && dash.isPresent && conditions.isPlugged

        if status.wantsPosition || now < awakeUntil {
            guard timer == nil else { return }
            let timer = Timer(timeInterval: 1, repeats: true) { [weak self] _ in
                MainActor.assumeIsolated { self?.tick() }
            }
            timer.tolerance = 0.1
            RunLoop.main.add(timer, forMode: .common)
            self.timer = timer
        } else {
            log("app", "asleep")
            timer?.invalidate()
            timer = nil
            allowSleep()
        }
    }

    /// Hands out the requests and carries out the effects that are waiting in the core.
    private func work() {
        while let call = core.nextCall(nowMs: Clock.nowMs) {
            Task {
                let answer = await network.perform(call)
                core.answered(nowMs: Clock.nowMs, id: call.id, answer: answer)
                work()
            }
        }
        while let effect = core.nextEffect() {
            switch effect {
            case .speak(let parts):
                log(LogFile.speech, parts.map(\.text).joined())
                voice.speak(parts)
            case .chime:
                log("voice", "beep")
                voice.beep()
            case .save(let data):
                Store.save(data, as: "core.json")
            case .remember(let place):
                places.remember(place)
            case .linkFailed(let reason):
                log("link in", "failed: \(reason)")
                (linkProblem, linkAnswer) = (reason, reason)
            case .log(let line):
                log("core", line)
            }
        }
    }

    /// iOS may end the app during a stop. The trip then goes on when the motorcycle is back or the
    /// rider opens the app, and not when iOS starts it because somebody walks away.
    private func resumeTrip() {
        #if DEBUG
            guard Demo.screen == nil else { return }
        #endif
        guard status.trip == nil, dash.isPresent || isVisible,
            let trip: UnfinishedTrip = Store.load(UnfinishedTrip.file)
        else { return }
        guard abs(trip.date.timeIntervalSinceNow) < UnfinishedTrip.lifetime else {
            return Store.remove(UnfinishedTrip.file)
        }
        unfinished = trip
        core.resume(nowMs: Clock.nowMs, place: trip.destination)
        log("app", "goes on with the trip of before")
    }

    /// The app was started before the first unlock of the phone, and now its files may be open.
    private func readAgain() {
        guard Store.hasUnread else { return }
        let setup = Self.setup()
        places = Store.load("places.json", over: places)
        options = Options.saved(over: options)
        let _: UnfinishedTrip? = Store.load(UnfinishedTrip.file)
        guard !Store.hasUnread else { return }
        core.readAgain(setup: setup)
        applyUnits()
        // If there is a trip by now, it takes the place of the one in the file.
        unfinished = nil
        resumeTrip()
        tick()
    }

    private func keepTrip() {
        #if DEBUG
            guard Demo.screen == nil else { return }
        #endif
        guard let destination = status.trip?.destination else {
            if unfinished != nil { Store.remove(UnfinishedTrip.file) }
            unfinished = nil
            return
        }
        // Written again now and then, so that a long ride does not grow old.
        let isKept = unfinished.map {
            $0.destination == destination && $0.date.timeIntervalSinceNow > -600
        }
        guard isKept != true else { return }
        let trip = UnfinishedTrip(destination: destination, date: .now)
        unfinished = trip
        Store.save(trip, as: UnfinishedTrip.file)
    }

    private func sharePlaces() {
        core.setSavedPlaces(
            places: SavedPlaces(
                home: places.home, work: places.work, favourites: places.favourites))
    }

    private func applyUnits() {
        let units = UnitChoice.chosen.units
        if options.units != units { options.units = units }
    }

    /// Only with somebody looking and after the question about the position, one at a time.
    private func watchBluetooth() {
        #if DEBUG
            guard Demo.screen == nil else { return }
        #endif
        guard bluetoothWatch == nil, isVisible, permission != .notDetermined else { return }
        bluetoothWatch = BluetoothWatch { [weak self] in self?.bluetooth = $0 }
    }

    /// Asks iOS for time, until the GPS keeps the app running or nothing turns up.
    private func stayAwake(seconds: UInt64) {
        awakeUntil = max(awakeUntil, Clock.nowMs + seconds * 1000)
        guard background == .invalid else { return }
        background = UIApplication.shared.beginBackgroundTask(withName: "Looking for the dash") {
            [weak self] in
            MainActor.assumeIsolated { self?.allowSleep() }
        }
    }

    private func allowSleep() {
        guard background != .invalid else { return }
        UIApplication.shared.endBackgroundTask(background)
        background = .invalid
    }

    private func log(_ topic: String, _ text: String) {
        LogFile.shared.add(topic, text)
    }
}
