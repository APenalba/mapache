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
    /// The last link that arrived was not understood.
    var linkFailed = false
    var places: Places {
        didSet {
            Store.save(places, as: "places.json")
            sharePlaces()
            TrazadaShortcuts.updateAppShortcutParameters()
        }
    }
    var options: Options {
        didSet {
            Store.save(options, as: "options.json")
            core.setOptions(options: options)
            log("options", "\(options)")
        }
    }
    /// Whether the dash draws the turns, in the layout that the guided test found.
    var hasNativeTurns: Bool {
        get { options.nativeTurns != nil }
        set { options.nativeTurns = newValue ? turnLayout : nil }
    }
    var isVisible = false {
        didSet {
            guard isVisible != oldValue else { return }
            log("app", isVisible ? "on screen" : "off screen")
            if isVisible { stayAwake(seconds: 5) }
            tick()
        }
    }

    @ObservationIgnored private let core: Trazada
    @ObservationIgnored private let dash: DashLink
    @ObservationIgnored private let position = RiderPosition()
    @ObservationIgnored private let network = Network()
    @ObservationIgnored private let voice: Voice
    @ObservationIgnored private let conditions = PhoneConditions()
    @ObservationIgnored private var timer: Timer?
    @ObservationIgnored private var background = UIBackgroundTaskIdentifier.invalid
    /// When the position was last of use to somebody.
    @ObservationIgnored private var usedAt: UInt64?
    @ObservationIgnored private var awakeUntil: UInt64 = 0
    @ObservationIgnored private var speed = 0.0
    @ObservationIgnored private var hasLoggedPlace = false
    @ObservationIgnored private var unfinished: UnfinishedTrip?
    private var turnLayout: UInt8 {
        get { UInt8(clamping: UserDefaults.standard.integer(forKey: "turnLayout")) }
        set { UserDefaults.standard.set(Int(newValue), forKey: "turnLayout") }
    }

    private init() {
        let language = Bundle.main.preferredLocalizations.first?.hasPrefix("es") == true ? "es" : "en"
        let setup = Setup(
            seed: Data((0..<32).map { _ in UInt8.random(in: .min ... .max) }),
            mapPath: Bundle.main.path(forResource: "luxembourg", ofType: "pack"),
            mapFolder: Store.maps.path(percentEncoded: false),
            saved: Store.load("core.json"), language: language)
        #if DEBUG
            core = Demo.screen == nil ? Trazada(setup: setup) : DemoCore(setup: setup)
            places = Demo.screen == nil ? Store.load("places.json") ?? Places() : Demo.places
        #else
            core = Trazada(setup: setup)
            places = Store.load("places.json") ?? Places()
        #endif
        options = Store.load("options.json") ?? .initial
        dash = DashLink(core: core)
        voice = Voice(language: language)
        status = core.status(nowMs: Clock.nowMs)
        permission = position.permission
        start()
    }

    /// From `init`, because Siri or a shortcut may be the first to need the engine.
    private func start() {
        let version = Bundle.main.infoDictionary?["CFBundleShortVersionString"] ?? "?"
        log("app", "start, version \(version), iOS \(UIDevice.current.systemVersion)")
        core.setOptions(options: options)
        sharePlaces()
        resumeTrip()
        conditions.start()
        dash.onPresence = { [weak self] in
            self?.stayAwake(seconds: 20)
            self?.tick()
        }
        position.onLocation = { [weak self] in self?.located($0) }
        position.onWake = { [weak self] in self?.wake($0) }
        position.onPermission = { [weak self] in
            self?.permission = $0
            self?.seesWholePosition = self?.position.isPrecise ?? true
        }
        dash.start()
    }

    /// Something happened that may mean that the motorcycle is there: look for it for a while.
    func wake(_ reason: String) {
        log("app", "awake: \(reason)")
        stayAwake(seconds: 20)
        tick()
    }

    /// Waits for the dash, for as long as iOS lets a shortcut run.
    func waitForDash() async -> Bool {
        wake("shortcut")
        for _ in 0..<40 where !dash.isPresent {
            try? await Task.sleep(for: .milliseconds(500))
        }
        return dash.isPresent
    }

    /// The picture on the dash. Drawing it may take a few milliseconds, so not on the main thread.
    nonisolated func preview() async -> UIImage? {
        guard let jpeg = await core.preview(nowMs: Clock.nowMs) else { return nil }
        return UIImage(data: jpeg)?.preparingForDisplay()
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
        linkFailed = !understood
        if understood { departed() }
        return understood
    }

    func choose(route index: Int) {
        core.chooseRoute(index: UInt8(clamping: index))
        tick()
    }

    func stopTrip() {
        core.stop()
        tick()
    }

    /// `trazada://go?to=home`, `?to=work`, `?ll=49.61,6.13&name=...` or `?q=` and a link or text.
    func open(_ url: URL) {
        let items = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems ?? []
        let values = Dictionary(items.map { ($0.name, $0.value ?? "") }) { first, _ in first }
        if url.host() == "stop" {
            stopTrip()
        } else if values["to"] == "home", let home = places.home {
            go(to: home)
        } else if values["to"] == "work", let work = places.work {
            go(to: work)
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
        await core.regions()
    }

    var isDownloadStuck: Bool { core.isDownloadStuck(nowMs: Clock.nowMs) }

    func download(region: Region) {
        log("map", "download \(region.id), \(region.kept) of \(region.count) pieces are here")
        core.downloadRegion(id: region.id)
        work()
    }

    func remove(region: Region) {
        log("map", "remove \(region.id)")
        core.removeRegion(id: region.id)
    }

    func startTest() {
        core.startTest(nowMs: Clock.nowMs)
        tick()
    }

    func answerTest(_ yes: Bool) {
        core.answerTest(nowMs: Clock.nowMs, yes: yes)
        tick()
    }

    func stopTest() {
        core.stopTest()
        tick()
    }

    // MARK: Keeping the core going

    private func departed() {
        usedAt = Clock.nowMs
        stayAwake(seconds: 20)
        tick()
    }

    private func located(_ location: CLLocation) {
        if !hasLoggedPlace {
            hasLoggedPlace = true
            log("position", "first one, within \(Int(location.horizontalAccuracy)) m")
        }
        speed = location.speed
        core.located(location: Location(location))
        work()
    }

    private func tick() {
        let now = Clock.nowMs
        dash.look()
        work()
        status = core.status(nowMs: now)
        keepTrip()

        let isRiding = status.trip != nil && speed > 3
        if dash.isPresent || isVisible || isRiding { usedAt = now }
        // Without the motorcycle the GPS goes off soon. A trip waits for a refuelling stop.
        let patience: UInt64 = status.trip == nil ? 60_000 : 600_000
        let isNeeded = usedAt.map { now < $0 + patience } ?? false
        position.turn(on: isNeeded && permission != .notDetermined)
        if !position.isOn { speed = 0 }

        UIApplication.shared.isIdleTimerDisabled =
            isVisible && (status.test != nil || (dash.isPresent && conditions.isPlugged))

        if isNeeded || now < awakeUntil {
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
                log("voice", parts.map(\.text).joined())
                voice.speak(parts)
            case .chime:
                voice.chime()
            case .save(let data):
                Store.save(data, as: "core.json")
            case .remember(let place):
                places.remember(place)
            case .linkFailed:
                linkFailed = true
            case .adopt(let found):
                turnLayout = found.nativeTurns ?? turnLayout
                options = found
            case .log(let line):
                log("core", line)
            }
        }
    }

    /// iOS may end the app during a stop. The trip then goes on when the motorcycle is back.
    private func resumeTrip() {
        #if DEBUG
            guard Demo.screen == nil else { return }
        #endif
        guard let trip: UnfinishedTrip = Store.load(UnfinishedTrip.file) else { return }
        guard abs(trip.date.timeIntervalSinceNow) < UnfinishedTrip.lifetime else {
            return Store.remove(UnfinishedTrip.file)
        }
        unfinished = trip
        core.go(nowMs: Clock.nowMs, place: trip.destination)
        log("app", "goes on with the trip of before")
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
