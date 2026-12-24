import MapKit
import SwiftUI

extension Color {
    /// The route has the same colours by day and by night: the dark edge makes it stand out.
    static let route = Color(red: 0x5C / 255, green: 0xE0 / 255, blue: 0xB8 / 255)
    static let routeEdge = Color(red: 0x0F / 255, green: 0x1E / 255, blue: 0x24 / 255)
}

/// What the core knows of the trip, as lines for MapKit.
struct TripDrawing {
    struct Route: Identifiable {
        let id: Int
        let isChosen: Bool
        let line: MKPolyline
        let label: CLLocationCoordinate2D?
    }

    struct Stroke: Identifiable {
        let line: MKPolyline
        let colour: Color
        var width: CGFloat = 7
        var dash: [CGFloat] = []

        var id: ObjectIdentifier { ObjectIdentifier(line) }
    }

    private(set) var routes: [Route] = []
    /// From the bottom to the top.
    private(set) var roads: [Stroke] = []
    /// What goes over the chosen route.
    private(set) var marks: [Stroke] = []
    private(set) var alerts: [AlertSign] = []
    private var shown = Overview(routes: [], sections: [], alerts: [])

    /// The reports of Waze change much more often than the routes, which would flicker.
    mutating func show(_ overview: Overview) {
        alerts = overview.alerts
        guard (overview.routes, overview.sections) != (shown.routes, shown.sections) else { return }
        shown = overview
        routes = overview.routes.enumerated().map { index, route in
            Route(
                id: index, isChosen: route.chosen,
                line: polyline(route.points),
                label: route.label.map(CLLocationCoordinate2D.init))
        }
        roads = routes.filter { !$0.isChosen }.map {
            Stroke(line: $0.line, colour: Color(.systemGray), width: 6)
        }
        marks = []
        for route in overview.routes where route.chosen {
            roads.append(Stroke(line: polyline(route.points), colour: .routeEdge, width: 11))
            roads.append(Stroke(line: polyline(route.points), colour: .route))
            marks += route.slow.map {
                // Red and orange look alike in the sun: the jam is also wider.
                Stroke(
                    line: polyline($0.points), colour: $0.isJam ? .ending : .orange,
                    width: $0.isJam ? 11 : 7)
            }
        }
        marks += overview.sections.map {
            Stroke(line: polyline($0), colour: .routeEdge, width: 3, dash: [3, 7])
        }
    }

    /// All the routes with some room around them.
    var frame: MKMapRect? {
        guard let first = routes.first?.line.boundingMapRect else { return nil }
        let all = routes.reduce(first) { $0.union($1.line.boundingMapRect) }
        let margin = max(all.width, all.height) * 0.12
        return all.insetBy(dx: -margin, dy: -margin)
    }

    /// The alternative under a finger. Where it shares the road with the chosen route there is none.
    func alternative(at place: MKMapPoint, within reach: Double) -> Int? {
        let distances = routes.map { (route: $0, distance: $0.line.distance(to: place)) }
        let chosen = distances.first { $0.route.isChosen }?.distance ?? .infinity
        let nearest = distances.filter { !$0.route.isChosen }.min { $0.distance < $1.distance }
        guard let nearest, nearest.distance < reach, nearest.distance + reach / 4 < chosen else {
            return nil
        }
        return nearest.route.id
    }
}

/// The routes, the destination and the signs.
struct TripMapContent: MapContent {
    let drawing: TripDrawing
    let destination: PlaceInfo?
    var detail = Detail.far
    /// What each route would add, in the order of the drawing.
    var extras: [Int32] = []
    var choose: (Int) -> Void = { _ in }

    /// From far away the signs would hide the route.
    enum Detail {
        case far, near, close

        init(distance: Double) {
            self = distance > 40_000 ? .far : distance > 6000 ? .near : .close
        }
    }

    var body: some MapContent {
        ForEach(drawing.roads) { road in
            MapPolyline(road.line)
                .stroke(road.colour, style: road.style)
                .mapOverlayLevel(level: .aboveRoads)
        }
        // On a level of their own, or MapKit may leave them under the route.
        ForEach(drawing.marks) { mark in
            MapPolyline(mark.line)
                .stroke(mark.colour, style: mark.style)
                .mapOverlayLevel(level: .aboveLabels)
        }
        ForEach(drawing.alerts, id: \.id) { sign in
            Annotation(sign.name, coordinate: CLLocationCoordinate2D(sign.position)) {
                SignView(sign: sign, isSmall: detail == .far)
            }
            .annotationTitles(detail == .close ? .automatic : .hidden)
        }
        ForEach(drawing.routes.filter { !$0.isChosen }) { route in
            if let label = route.label, extras.indices.contains(route.id) {
                Annotation("", coordinate: label) {
                    Button { choose(route.id) } label: { TimeLabel(extraS: extras[route.id]) }
                        .buttonStyle(.plain)
                }
            }
        }
        if let destination {
            Marker(
                destination.name, systemImage: "flag.checkered",
                coordinate: CLLocationCoordinate2D(destination)
            )
            .tint(Color.brand)
        }
    }
}

extension TripDrawing.Stroke {
    fileprivate var style: StrokeStyle {
        StrokeStyle(
            lineWidth: width, lineCap: dash.isEmpty ? .round : .butt, lineJoin: .round, dash: dash)
    }
}

/// What an alternative adds, as on its card.
private struct TimeLabel: View {
    let extraS: Int32

    var body: some View {
        Text(TripFormat.difference(extraS))
            .font(.subheadline.weight(.bold).monospacedDigit())
            .padding(.horizontal, 10)
            .padding(.vertical, 6)
            .background(Color(.systemBackground), in: .capsule)
            .shadow(radius: 2)
    }
}

/// A camera or a report of Waze. A tap says its name.
private struct SignView: View {
    @State private var isNamed = false
    let sign: AlertSign
    let isSmall: Bool

    var body: some View {
        Button {
            isNamed.toggle()
        } label: {
            ZStack {
                shape.fill(look.colour)
                shape.stroke(.white, lineWidth: isSmall ? 1.5 : 2)
                if !isSmall {
                    Image(systemName: look.symbol)
                        .font(.system(size: 13, weight: .bold))
                        .foregroundStyle(.white)
                }
            }
            .frame(width: isSmall ? 13 : 28, height: isSmall ? 13 : 28)
            .padding(8)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .overlay(alignment: .top) {
            if isNamed {
                Text(sign.name)
                    .font(.footnote.weight(.semibold))
                    .foregroundStyle(.white)
                    .padding(.horizontal, 10)
                    .padding(.vertical, 5)
                    .background(Color.ink, in: .capsule)
                    .fixedSize()
                    .offset(y: -22)
            }
        }
        .accessibilityLabel(sign.name)
    }

    /// Cameras are round, police square and trouble on the road a diamond, also without colours.
    private var shape: AnyShape {
        switch sign.kind {
        case .camera, .averageSpeed: AnyShape(.circle)
        case .police: AnyShape(.rect(cornerRadius: isSmall ? 3 : 8))
        default: AnyShape(RoundedRectangle(cornerRadius: isSmall ? 2 : 5).rotation(.degrees(45)))
        }
    }

    private var look: (symbol: String, colour: Color) {
        let amber = Color(red: 0.72, green: 0.38, blue: 0)
        return switch sign.kind {
        case .camera: ("camera.fill", .red)
        case .averageSpeed: ("speedometer", .red)
        case .police: ("shield.fill", .blue)
        case .accident: ("car.fill", amber)
        case .jam: ("car.2.fill", amber)
        case .roadClosed: ("minus", .red)
        case .roadWorks: ("cone.fill", amber)
        case .hazard: ("exclamationmark", amber)
        }
    }
}

extension CLLocationCoordinate2D {
    init(_ place: Coordinate) {
        self.init(latitude: place.latitude, longitude: place.longitude)
    }

    init(_ place: PlaceInfo) {
        self.init(latitude: place.latitude, longitude: place.longitude)
    }
}

private func polyline(_ points: [Coordinate]) -> MKPolyline {
    let points = points.map(CLLocationCoordinate2D.init)
    return MKPolyline(coordinates: points, count: points.count)
}

extension MKPolyline {
    /// In map points, which are as good as pixels for comparing.
    fileprivate func distance(to place: MKMapPoint) -> Double {
        let line = UnsafeBufferPointer(start: points(), count: pointCount)
        return zip(line, line.dropFirst()).reduce(.infinity) { nearest, ends in
            let (from, to) = ends
            let (dx, dy) = (to.x - from.x, to.y - from.y)
            let length = max(dx * dx + dy * dy, .leastNormalMagnitude)
            let part = ((place.x - from.x) * dx + (place.y - from.y) * dy) / length
            let along = min(max(part, 0), 1)
            return min(
                nearest, hypot(place.x - from.x - dx * along, place.y - from.y - dy * along))
        }
    }
}
