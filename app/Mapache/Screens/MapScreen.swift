import MapKit
import SwiftUI

/// The map to look at before leaving: the routes of the trip, or whatever is around the rider.
struct MapScreen: View {
    @Environment(Engine.self) private var engine
    @Environment(\.dismiss) private var dismiss
    @State private var drawing = TripDrawing()
    @State private var position = MapCameraPosition.automatic
    /// What the camera shows until the rider moves it.
    @State private var focus = Focus.rider
    @State private var detail = TripMapContent.Detail.far
    /// Where the rider held a finger.
    @State private var picked: PlaceInfo?

    private enum Focus { case trip, rider }

    var body: some View {
        MapReader { map in
            Map(position: $position) {
                UserAnnotation()
                TripMapContent(
                    drawing: drawing, destination: trip?.destination, detail: detail,
                    choose: { engine.choose(route: $0, of: engine.status.trip?.routesId ?? 0) })
                if let picked {
                    Marker(picked.name, coordinate: CLLocationCoordinate2D(picked)).tint(.orange)
                }
            }
            .mapStyle(.standard(emphasis: trip == nil ? .automatic : .muted))
            .mapControls { MapCompass() }
            .onMapCameraChange(frequency: .onEnd) {
                detail = .init(distance: $0.camera.distance)
            }
            .onTapGesture(coordinateSpace: .global) { choose(at: $0, on: map) }
            .gesture(HoldGesture { pick(at: $0, on: map) })
        }
        .overlay(alignment: .topLeading) {
            RoundButton("Close", symbol: "xmark") { dismiss() }.padding(.leading, 12)
        }
        .overlay(alignment: .bottomTrailing) { cameraButtons.padding(12) }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            panel
                .padding(16)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(.overMap, in: .rect(cornerRadius: 28, style: .continuous))
                .padding(.horizontal, 12)
        }
        .sensoryFeedback(trigger: picked?.latitude) { _, held in held == nil ? nil : .impact }
        .onAppear { look(at: trip == nil ? .rider : .trip) }
        .task(id: engine.overviewNews) {
            guard engine.overviewNews != nil else { return }
            drawing.show(await engine.overview())
            if focus == .trip, !position.positionedByUser { look(at: .trip) }
        }
    }

    private var trip: Trip? { engine.status.trip }

    private var cameraButtons: some View {
        VStack(spacing: 12) {
            if trip != nil {
                RoundButton(
                    "The whole route",
                    symbol: "point.topleft.down.to.point.bottomright.curvepath"
                ) {
                    withAnimation { look(at: .trip) }
                }
            }
            RoundButton("My position", symbol: "location.fill") {
                withAnimation { look(at: .rider) }
            }
        }
    }

    @ViewBuilder private var panel: some View {
        if let picked {
            PickedPlace(place: picked) {
                engine.go(to: picked)
                self.picked = nil
                withAnimation { look(at: .trip) }
            } cancel: {
                self.picked = nil
            }
        } else if let trip {
            VStack(alignment: .leading, spacing: 12) {
                Text(trip.destination.name).font(.title2.weight(.bold)).lineLimit(1)
                TripOutlook(trip: trip)
                if trip.routes.count > 1 { RouteCards(routes: trip.routes) }
            }
        } else {
            Label("Hold a finger on a place to go there", systemImage: "hand.tap")
                .font(.headline)
                .frame(minHeight: 32)
        }
    }

    private func look(at focus: Focus) {
        self.focus = focus
        position =
            switch focus {
            case .trip: drawing.frame.map(MapCameraPosition.rect) ?? .automatic
            case .rider: .userLocation(fallback: .automatic)
            }
    }

    private func choose(at point: CGPoint, on map: MapProxy) {
        // As wide as a finger, however far away the ground is.
        let side = CGPoint(x: point.x + 24, y: point.y)
        guard let place = map.convert(point, from: .global).map(MKMapPoint.init),
            let edge = map.convert(side, from: .global).map(MKMapPoint.init)
        else { return }
        let reach = hypot(edge.x - place.x, edge.y - place.y)
        if let route = drawing.alternative(at: place, within: reach) {
            engine.choose(route: route, of: engine.status.trip?.routesId ?? 0)
        }
    }

    private func pick(at point: CGPoint, on map: MapProxy) {
        guard let place = map.convert(point, from: .global) else { return }
        picked = PlaceInfo(
            name: String(localized: "Point on the map"), detail: "",
            latitude: place.latitude, longitude: place.longitude)
        Task {
            let location = CLLocation(latitude: place.latitude, longitude: place.longitude)
            let found = try? await CLGeocoder().reverseGeocodeLocation(location).first
            // The finger may already be somewhere else.
            guard let name = found?.name, picked?.latitude == place.latitude,
                picked?.longitude == place.longitude
            else { return }
            picked?.name = name
            picked?.detail = found?.locality ?? ""
        }
    }
}

private struct PickedPlace: View {
    let place: PlaceInfo
    let go: () -> Void
    let cancel: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .top) {
                VStack(alignment: .leading, spacing: 4) {
                    Text(place.name).font(.title2.weight(.bold)).lineLimit(2)
                    if !place.detail.isEmpty { Text(place.detail).foregroundStyle(.secondary) }
                }
                Spacer()
                RoundButton("Cancel", symbol: "xmark", action: cancel)
            }
            Button(action: go) {
                Text("Go here")
                    .font(.title2.weight(.bold))
                    .foregroundStyle(Color.onAccent)
                    .frame(maxWidth: .infinity, minHeight: 56)
            }
            .buttonStyle(.borderedProminent)
            .buttonBorderShape(.roundedRectangle(radius: 20))
        }
    }
}

extension ShapeStyle where Self == AnyShapeStyle {
    /// Without a shadow the buttons get lost on the light map of the day.
    fileprivate static var overMap: Self {
        AnyShapeStyle(Material.thick.shadow(.drop(color: .black.opacity(0.3), radius: 4, y: 1)))
    }
}

/// Big enough for gloves.
private struct RoundButton: View {
    let title: LocalizedStringKey
    let symbol: String
    let action: () -> Void

    init(_ title: LocalizedStringKey, symbol: String, action: @escaping () -> Void) {
        (self.title, self.symbol, self.action) = (title, symbol, action)
    }

    var body: some View {
        Button(action: action) {
            Image(systemName: symbol)
                .font(.title2.weight(.semibold))
                .frame(width: 56, height: 56)
                .background(.overMap, in: .circle)
                .contentShape(.circle)
        }
        .foregroundStyle(.primary)
        .accessibilityLabel(title)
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
