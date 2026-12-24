#if DEBUG
    import Foundation

    /// Invented states for the screenshots. Start the app with `-screen trip` or another screen.
    enum Demo {
        static let screen = UserDefaults.standard.string(forKey: "screen")
        static let query = "Oriente"
        static let station = PlaceInfo(
            name: "Estação do Oriente", detail: "Avenida Dom João II, Lisboa",
            latitude: 38.7678, longitude: -9.0990)
        static let places = Places(
            home: PlaceInfo(
                name: "Rua Augusta 100", detail: "Lisboa", latitude: 38.7105, longitude: -9.1372),
            work: PlaceInfo(
                name: "Cais do Sodré", detail: "Lisboa", latitude: 38.7061, longitude: -9.1443),
            favourites: [
                PlaceInfo(
                    name: "Cabo da Roca", detail: "Colares, Portugal",
                    latitude: 38.7804, longitude: -9.4989),
                PlaceInfo(
                    name: "Trollstigen", detail: "Åndalsnes, Norway",
                    latitude: 62.4530, longitude: 7.6640),
            ],
            recents: [
                station,
                PlaceInfo(
                    name: "Passo dello Stelvio", detail: "Bormio, Italy",
                    latitude: 46.5286, longitude: 10.4530),
            ])

        static let overview = Overview(
            routes: [
                RouteLine(
                    durationS: 1020, chosen: true, points: river,
                    slow: [
                        SlowStretch(isJam: false, points: Array(river[8...10])),
                        SlowStretch(isJam: true, points: Array(river[10...11])),
                    ],
                    label: nil),
                RouteLine(durationS: 1200, chosen: false, points: hill, slow: [], label: hill[14]),
            ],
            sections: [],
            alerts: [
                AlertSign(id: 1, kind: .camera, name: "Radar de 50", position: river[7]),
                AlertSign(id: 2, kind: .police, name: "Policía", position: river[13]),
                AlertSign(id: 3, kind: .roadWorks, name: "Obras", position: river[16]),
            ])

        private static let river = line(
            """
            38.71384,-9.13972 38.70904,-9.13792 38.70963,-9.13548 38.70871,-9.13516 38.70871,-9.13351
            38.70762,-9.13312 38.70911,-9.12974 38.71296,-9.12316 38.72971,-9.10649 38.73283,-9.10447
            38.73829,-9.10266 38.74364,-9.09938 38.74498,-9.10336 38.74774,-9.10497 38.74977,-9.10491
            38.75452,-9.10296 38.76833,-9.10420 38.76850,-9.09694 38.76776,-9.09727 38.76781,-9.09837
            """)
        private static let hill = line(
            """
            38.71384,-9.13972 38.71319,-9.13887 38.71491,-9.13925 38.71521,-9.13806 38.71670,-9.13715
            38.71711,-9.13612 38.71532,-9.13709 38.71501,-9.13634 38.71663,-9.13555 38.73663,-9.13385
            38.73762,-9.12638 38.73943,-9.12389 38.74058,-9.12348 38.74062,-9.12073 38.74119,-9.11918
            38.74286,-9.11751 38.74548,-9.11747 38.74715,-9.11817 38.74785,-9.11578 38.74922,-9.11525
            38.74990,-9.11247 38.74977,-9.10491 38.75452,-9.10296 38.76840,-9.10418 38.76850,-9.09694
            38.76776,-9.09727 38.76781,-9.09837
            """)

        private static func line(_ points: String) -> [Coordinate] {
            points.split(whereSeparator: \.isWhitespace).map { point in
                let numbers = point.split(separator: ",").compactMap { Double($0) }
                return Coordinate(latitude: numbers[0], longitude: numbers[1])
            }
        }
    }

    final class DemoCore: Mapache, @unchecked Sendable {
        private static let trip = Trip(
            destination: Demo.station, phase: .onTheWay, remainingM: 10_200, remainingS: 1020,
            arrivalUnixS: Int64(Date.now.timeIntervalSince1970) + 1020,
            next: "En 300 m, a la derecha por Rua da Alfândega.", hasTraffic: true, routesId: 1,
            routes: [
                RouteChoice(
                    summary: "Av. Infante Dom Henrique", lengthM: 10_200, durationS: 1020,
                    extraS: 0, chosen: true),
                RouteChoice(
                    summary: "Av. Almirante Reis", lengthM: 10_000, durationS: 1200, extraS: 180,
                    chosen: false),
            ])

        override func status(nowMs: UInt64) -> Status {
            var status = super.status(nowMs: nowMs)
            // Whether the services answer on that day is not what is photographed.
            status.map = .complete
            status.waze = .working
            status.traffic = .working
            switch Demo.screen {
            case "showing":
                status.dash = .showing
                status.alert = "Radar de 50 a 400 m"
            case "trip":
                status.dash = .showing
                status.trip = Self.trip
            case "offline":
                status.map = .roadsOnly
                status.waze = .failing
                status.traffic = .failing
            default:
                break
            }
            return status
        }

        override func overview() -> Overview {
            Demo.screen == "trip" ? Demo.overview : super.overview()
        }

        override func searchResults() -> SearchResults {
            let isFailing = Demo.screen == "search-failing"
            let stop = PlaceInfo(
                name: "Oriente, Metro", detail: "Parque das Nações, Lisboa",
                latitude: 38.7675, longitude: -9.0995)
            return SearchResults(
                text: isFailing ? "" : Demo.query, places: isFailing ? [] : [Demo.station, stop],
                searching: false, failed: isFailing)
        }
    }
#endif
