import MapKit
import SwiftUI

/// The map with the dash above it and everything to tap within reach of the thumb.
struct MainScreen: View {
    @Environment(Engine.self) private var engine
    @Environment(\.accessibilityReduceMotion) private var isStill
    @AppStorage("welcomed") private var isWelcomed = false
    @State private var sheet: Sheet?
    /// Until a sheet is gone for good: a message that comes up meanwhile would get lost.
    @State private var isCovered = false
    @State private var drawing = TripDrawing()
    @State private var position = MapCameraPosition.userLocation(fallback: .automatic)
    @State private var focus = Focus.rider
    @State private var detail = TripMapContent.Detail.far
    /// Where the rider held a finger.
    @State private var picked: PlaceInfo?
    /// The panel has just changed under the finger.
    @State private var isSettling = false
    /// Below the panel. Phones with a home button leave none of their own.
    @State private var margin: CGFloat = 0

    enum Sheet: Identifiable {
        case search(SearchScreen.Purpose), settings(SettingsPage?)

        var id: String { "\(self)" }
    }

    private enum Focus { case trip, rider }

    var body: some View {
        map
            .overlay(alignment: .top) {
                Notices { show(.settings($0)) }
                    .padding(.horizontal, 16)
                    .padding(.top, 8)
            }
            .overlay(alignment: .bottom) { overPanel.padding(12) }
            .safeAreaInset(edge: .top, spacing: 0) {
                DashCard { show(.settings(.connection)) }.padding(.horizontal, 12)
            }
            .safeAreaInset(edge: .bottom, spacing: 0) {
                PanelFrame { panel }
                    .allowsHitTesting(!isSettling)
                    .padding(.horizontal, 12)
                    .padding(.bottom, margin)
            }
            .onGeometryChange(for: CGFloat.self) { $0.safeAreaInsets.bottom } action: {
                margin = $0 == 0 ? 12 : 0
            }
            .onAppear { if trip != nil { look(at: .trip) } }
            .sheet(item: $sheet) {
                isCovered = false
            } content: { sheet in
                Group {
                    switch sheet {
                    case .search(let purpose): SearchScreen(purpose: purpose)
                    case .settings(let page): SettingsScreen(page: page)
                    }
                }
                .tint(.brand)
            }
            .fullScreenCover(isPresented: isWelcoming) { WelcomeScreen { isWelcomed = true } }
            .alert(linkTitle, isPresented: hasLinkProblem) {
            } message: {
                Text(linkHint)
            }
            .alert("Save that place in Mapache first.", isPresented: isPlaceMissing) {}
            .tint(.brand)
            .sensoryFeedback(.impact, trigger: engine.status.trip == nil)
            .sensoryFeedback(trigger: picked?.latitude) { _, held in held == nil ? nil : .selection }
            .onChange(of: engine.status.trip?.destination) { _, destination in
                settle()
                picked = nil
                if destination != nil { sheet = nil }
                move(to: destination == nil ? .rider : .trip)
            }
            // Also what happened before there was a screen.
            .onChange(of: engine.linkProblem, initial: true) { _, problem in
                if problem == .severalPlaces {
                    engine.linkProblem = nil
                    show(.search(.several))
                } else if problem != nil {
                    sheet = nil
                }
            }
            .onChange(of: engine.isPlaceMissing) { _, isMissing in if isMissing { sheet = nil } }
            .task(id: engine.overviewNews) {
                guard engine.overviewNews != nil else { return }
                drawing.show(await engine.overview())
                if focus == .trip, !position.positionedByUser { look(at: .trip) }
            }
            #if DEBUG
                .onAppear(perform: showDemo)
            #endif
    }

    #if DEBUG
        private func showDemo() {
            guard let screen = Demo.screen else { return }
            if screen == "trip" {
                // So that the picture of the dash has its route too.
                engine.go(to: Demo.station)
            } else if screen.hasPrefix("search") {
                show(.search(.go))
            } else if screen == "settings" {
                show(.settings(nil))
            } else if let page = SettingsPage(rawValue: screen) {
                show(.settings(page))
            }
        }
    #endif

    private var trip: Trip? { engine.status.trip }

    // MARK: The map

    private var map: some View {
        MapReader { map in
            Map(position: $position) {
                UserAnnotation()
                TripMapContent(
                    drawing: drawing, destination: trip?.destination, detail: detail,
                    extras: extras, choose: choose)
                if let picked {
                    Marker(picked.name, coordinate: CLLocationCoordinate2D(picked)).tint(.orange)
                }
            }
            // Fuel is the only place of others that matters on the way.
            .mapStyle(.standard(emphasis: .muted, pointsOfInterest: .including([.gasStation])))
            .mapControlVisibility(.hidden)
            .onMapCameraChange(frequency: .onEnd) { detail = .init(distance: $0.camera.distance) }
            .onTapGesture(coordinateSpace: .global) { choose(at: $0, on: map) }
            .gesture(HoldGesture { pick(at: $0, on: map) })
        }
    }

    /// None while the drawing is of another list than the panel.
    private var extras: [Int32] {
        guard let trip, trip.remainingS != nil, trip.routes.count == drawing.routes.count else {
            return []
        }
        return trip.routes.map(\.extraS)
    }

    private var overPanel: some View {
        HStack(alignment: .bottom) {
            if let ended = engine.endedTrip, trip == nil {
                Button { engine.undoStop() } label: {
                    HStack(spacing: 12) {
                        Text("Route ended")
                        Text("Undo").foregroundStyle(Color.brand)
                    }
                    .font(.headline)
                    .padding(.horizontal, 18)
                    .frame(minHeight: 56)
                    .floating(in: .capsule)
                }
                .buttonStyle(.press)
                .foregroundStyle(.primary)
                .accessibilityHint(ended.name)
                .allowsHitTesting(!isSettling)
                .transition(.opacity)
            }
            Spacer(minLength: 8)
            if trip != nil, focus == .rider || position.positionedByUser {
                RoundButton(
                    "The whole route", symbol: "point.topleft.down.to.point.bottomright.curvepath"
                ) { move(to: .trip) }
            } else {
                RoundButton("My position", symbol: "location.fill") { move(to: .rider) }
            }
        }
        .animation(.default, value: engine.endedTrip)
    }

    private func move(to focus: Focus) {
        withAnimation(isStill ? nil : .default) { look(at: focus) }
    }

    private func look(at focus: Focus) {
        self.focus = focus
        position =
            switch focus {
            case .trip:
                drawing.frame.map(MapCameraPosition.rect) ?? .userLocation(fallback: .automatic)
            case .rider: .userLocation(fallback: .automatic)
            }
    }

    private func choose(_ index: Int) {
        guard let trip, trip.routes.indices.contains(index), !trip.routes[index].chosen else {
            return
        }
        engine.choose(route: index, of: trip.routesId)
    }

    private func choose(at point: CGPoint, on map: MapProxy) {
        // As wide as a finger, however far away the ground is.
        let side = CGPoint(x: point.x + 24, y: point.y)
        guard let place = map.convert(point, from: .global).map(MKMapPoint.init),
            let edge = map.convert(side, from: .global).map(MKMapPoint.init)
        else { return }
        let reach = hypot(edge.x - place.x, edge.y - place.y)
        if let route = drawing.alternative(at: place, within: reach) { choose(route) }
    }

    private func pick(at point: CGPoint, on map: MapProxy) {
        guard let place = map.convert(point, from: .global) else { return }
        // Two points without a name must not look the same in the lists.
        let numbers = String(format: "%.4f, %.4f", place.latitude, place.longitude)
        let spot = PlaceInfo(
            name: String(localized: "Point on the map"), detail: numbers,
            latitude: place.latitude, longitude: place.longitude)
        picked = spot
        Task {
            let location = CLLocation(latitude: place.latitude, longitude: place.longitude)
            let found = try? await CLGeocoder().reverseGeocodeLocation(location).first
            guard let name = found?.name else { return }
            var named = spot
            (named.name, named.detail) = (name, found?.locality ?? "")
            // The rider may have left for it, or saved it, before its name came.
            if picked == spot { picked = named }
            engine.places.replace(spot, with: named)
        }
    }

    // MARK: The panel

    @ViewBuilder private var panel: some View {
        if let picked {
            PickedPlace(place: picked) {
                engine.go(to: picked)
            } cancel: {
                settle()
                self.picked = nil
            }
        } else if let trip {
            TripPanel(trip: trip) { show(.search(.go)) }
        } else {
            HomePanel(
                search: { show(.search($0)) }, settings: { show(.settings(nil)) })
        }
    }

    private func show(_ sheet: Sheet) {
        isCovered = true
        self.sheet = sheet
    }

    /// The second half of a double tap must not hit what has just appeared there.
    private func settle() {
        isSettling = true
        Task {
            try? await Task.sleep(for: .milliseconds(600))
            isSettling = false
        }
    }

    // MARK: Messages

    private var isWelcoming: Binding<Bool> {
        #if DEBUG
            let isWanted = Demo.screen == nil ? !isWelcomed : Demo.screen == "welcome"
        #else
            let isWanted = !isWelcomed
        #endif
        return Binding { isWanted } set: { _ in }
    }

    private var hasLinkProblem: Binding<Bool> {
        Binding {
            engine.linkProblem != nil && !isCovered
        } set: { isShown in
            if !isShown { engine.linkProblem = nil }
        }
    }

    private var isPlaceMissing: Binding<Bool> {
        Binding {
            engine.isPlaceMissing && !isCovered
        } set: { isShown in
            if !isShown { engine.isPlaceMissing = false }
        }
    }

    private var linkTitle: LocalizedStringKey {
        engine.linkProblem == .noConnection
            ? "No signal to open the link" : "Mapache cannot find a place in that link"
    }

    private var linkHint: LocalizedStringKey {
        engine.linkProblem == .noConnection
            ? "The link is fine. Try again when there is signal."
            : "Copy the link of a place in Google Maps, Apple Maps or Waze and try again."
    }
}

/// SwiftUI's own long press does not say where it was, and gets in the way of moving the map.
private struct HoldGesture: UIGestureRecognizerRepresentable {
    let held: (CGPoint) -> Void

    func makeUIGestureRecognizer(context: Context) -> UILongPressGestureRecognizer {
        UILongPressGestureRecognizer()
    }

    func handleUIGestureRecognizerAction(
        _ recognizer: UILongPressGestureRecognizer, context: Context
    ) {
        if recognizer.state == .began { held(context.converter.location(in: .global)) }
    }
}
