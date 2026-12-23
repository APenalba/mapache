#if DEBUG
    import Foundation

    /// Invented states for the screenshots. Start the app with `-screen trip` or another screen.
    enum Demo {
        static let screen = UserDefaults.standard.string(forKey: "screen")
        static let query = "Philharmonie"
        static let hall = PlaceInfo(
            name: "Philharmonie", detail: "1 Place de l'Europe, Luxembourg",
            latitude: 49.6186, longitude: 6.1418)
        static let places = Places(
            home: PlaceInfo(name: "Gare", detail: "", latitude: 49.6, longitude: 6.1341),
            favourites: [
                PlaceInfo(
                    name: "Müllerthal", detail: "Waldbillig, Luxembourg",
                    latitude: 49.7889, longitude: 6.2903)
            ],
            recents: [
                hall,
                PlaceInfo(
                    name: "Château de Vianden", detail: "Montée du Château, Vianden",
                    latitude: 49.9350, longitude: 6.2023),
            ])
    }

    final class DemoCore: Mapache, @unchecked Sendable {
        override func status(nowMs: UInt64) -> Status {
            var status = super.status(nowMs: nowMs)
            switch Demo.screen {
            case "trip":
                status.dash = .showing
                status.alert = "Radar de 50 a 400 m"
                status.trip = Trip(
                    destination: Demo.hall, calculating: false, failed: false, remainingM: 6400,
                    remainingS: 720, arrivalUnixS: Int64(Date.now.timeIntervalSince1970) + 720,
                    next: "En 300 m, a la derecha por Rue de Hollerich.",
                    routes: [
                        RouteChoice(
                            summary: "Avenue de la Gare", lengthM: 6400, durationS: 720, chosen: true),
                        RouteChoice(summary: "A4", lengthM: 9100, durationS: 780, chosen: false),
                    ])
            case "test":
                status.dash = .showing
                status.test = TestStep(
                    number: 21, count: 27,
                    text: "¿Se lee «Rue de Test» en la barra de abajo de la pantalla de la moto?",
                    question: true, remainingS: 17, isOver: false, findings: [])
            default:
                break
            }
            return status
        }

        override func searchResults() -> SearchResults {
            SearchResults(
                text: Demo.query,
                places: [
                    Demo.hall,
                    PlaceInfo(
                        name: "Philharmonie, arrêt de tram", detail: "Kirchberg, Luxembourg",
                        latitude: 49.6194, longitude: 6.1433),
                ],
                searching: false, failed: false)
        }
    }
#endif
