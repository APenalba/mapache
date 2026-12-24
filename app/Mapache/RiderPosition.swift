import CoreLocation

/// The GPS, on only while somebody uses it, and the cheap location services that wake the app up
/// when the motorcycle could not.
@MainActor
final class RiderPosition: NSObject, @preconcurrency CLLocationManagerDelegate {
    var onLocation: (CLLocation) -> Void = { _ in }
    var onWake: (String) -> Void = { _ in }
    var onPermission: (CLAuthorizationStatus) -> Void = { _ in }

    private(set) var isOn = false
    private let manager = CLLocationManager()
    private var wantsAlways = false
    private var last: CLLocation?
    /// Middle of the circle whose edge wakes the app up.
    private var circle: CLLocation?

    override init() {
        super.init()
        manager.delegate = self
        manager.desiredAccuracy = kCLLocationAccuracyBestForNavigation
        manager.activityType = .automotiveNavigation
        manager.pausesLocationUpdatesAutomatically = false
        manager.allowsBackgroundLocationUpdates = true
    }

    var permission: CLAuthorizationStatus { manager.authorizationStatus }
    var isPrecise: Bool { manager.accuracyAuthorization == .fullAccuracy }

    /// iOS only offers "Always" after "While using", so there are two questions in a row.
    func askPermission() {
        if permission == .notDetermined {
            wantsAlways = true
            manager.requestWhenInUseAuthorization()
        } else {
            manager.requestAlwaysAuthorization()
        }
    }

    func turn(on: Bool) {
        guard on != isOn else { return }
        isOn = on
        LogFile.shared.add("position", on ? "on" : "off")
        if on {
            manager.startUpdatingLocation()
        } else {
            manager.stopUpdatingLocation()
            watch(radius: 100)
        }
    }

    /// Leaving a circle around here starts the app, even if iOS closed it.
    private func watch(radius: CLLocationDistance) {
        guard permission == .authorizedAlways, let last else { return }
        circle = last
        // The name makes it take the place of the one before.
        manager.startMonitoring(
            for: CLCircularRegion(center: last.coordinate, radius: radius, identifier: "parked"))
    }

    /// While riding the circle comes along, always with the motorcycle well inside: should the app
    /// end now, the edge is still ahead.
    private func moveCircle() {
        guard let last, circle.map({ last.distance(from: $0) > 500 }) ?? true else { return }
        watch(radius: 1000)
    }

    func locationManagerDidChangeAuthorization(_ manager: CLLocationManager) {
        LogFile.shared.add("position", "permission \(permission.name), precise \(isPrecise)")
        if permission == .authorizedAlways {
            manager.startMonitoringSignificantLocationChanges()
            manager.startMonitoringVisits()
        } else if permission == .authorizedWhenInUse, wantsAlways {
            manager.requestAlwaysAuthorization()
        }
        wantsAlways = false
        onPermission(permission)
    }

    func locationManager(_ manager: CLLocationManager, didUpdateLocations locations: [CLLocation]) {
        guard isOn else {
            onWake("moved")
            return
        }
        // A worse one would put the arrow in another street, and nobody could tell.
        for location in locations where (0...200).contains(location.horizontalAccuracy) {
            last = location
            onLocation(location)
        }
        moveCircle()
    }

    func locationManager(_ manager: CLLocationManager, didVisit visit: CLVisit) {
        onWake("arrived somewhere or left")
    }

    func locationManager(_ manager: CLLocationManager, didEnterRegion region: CLRegion) {
        onWake("back in the circle")
    }

    func locationManager(_ manager: CLLocationManager, didExitRegion region: CLRegion) {
        onWake("left the circle")
    }

    func locationManager(_ manager: CLLocationManager, didFailWithError error: Error) {
        LogFile.shared.add("position", "failed: \(error.localizedDescription)")
    }
}

extension Location {
    init(_ location: CLLocation) {
        self.init(
            timeMs: Clock.ms(at: location.timestamp),
            latitude: location.coordinate.latitude,
            longitude: location.coordinate.longitude,
            accuracyM: Float(location.horizontalAccuracy),
            speedMps: location.speed >= 0 ? Float(location.speed) : nil,
            courseDeg: location.course >= 0 ? Float(location.course) : nil,
            unixS: Int64(location.timestamp.timeIntervalSince1970),
            utcOffsetS: Int32(TimeZone.current.secondsFromGMT(for: location.timestamp)))
    }
}

extension CLAuthorizationStatus {
    var name: String {
        switch self {
        case .notDetermined: "not asked"
        case .restricted: "restricted"
        case .denied: "denied"
        case .authorizedAlways: "always"
        case .authorizedWhenInUse: "while using"
        @unknown default: "unknown"
        }
    }
}
