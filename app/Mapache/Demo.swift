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

        static let overview = Overview(
            routes: [
                RouteLine(
                    durationS: 660, chosen: true, points: west,
                    slow: [
                        SlowStretch(isJam: false, points: Array(west[14...17])),
                        SlowStretch(isJam: true, points: Array(west[17...19])),
                    ],
                    label: west[12]),
                RouteLine(durationS: 720, chosen: false, points: east, slow: [], label: east[25]),
            ],
            sections: [Array(west[25...27])],
            alerts: [
                AlertSign(id: 1, kind: .camera, name: "Radar de 50", position: west[5]),
                AlertSign(id: 2, kind: .averageSpeed, name: "Radar de tramo de 70", position: west[25]),
                AlertSign(id: 3, kind: .roadWorks, name: "Obras", position: west[20]),
            ])

        private static let west = line(
            """
            49.60045,6.13385 49.60038,6.13339 49.59824,6.13227 49.59813,6.13162 49.59817,6.13044
            49.59900,6.12276 49.59910,6.12253 49.59963,6.12225 49.59985,6.12189 49.59990,6.12148
            49.59984,6.11960 49.59994,6.11939 49.60023,6.11930 49.60244,6.12049 49.60332,6.12081
            49.60371,6.12074 49.60558,6.11980 49.60648,6.11986 49.60736,6.12171 49.61078,6.12007
            49.61141,6.12005 49.61214,6.12029 49.61468,6.12191 49.61507,6.12198 49.61523,6.12211
            49.61671,6.12545 49.61728,6.12883 49.61835,6.13601 49.61860,6.13887 49.61912,6.14136
            49.61857,6.14156
            """)
        private static let east = line(
            """
            49.60045,6.13385 49.60038,6.13339 49.59638,6.13131 49.59612,6.13136 49.59589,6.13157
            49.59540,6.13279 49.59529,6.13331 49.59630,6.13341 49.59749,6.13402 49.59798,6.13459
            49.59852,6.13546 49.59881,6.13579 49.60080,6.13689 49.60113,6.13698 49.60180,6.13697
            49.60281,6.13640 49.60301,6.13636 49.60433,6.13700 49.60441,6.13693 49.60490,6.13593
            49.60502,6.13582 49.60473,6.13418 49.60470,6.13373 49.60479,6.13351 49.60530,6.13363
            49.60689,6.13361 49.60740,6.13340 49.60817,6.13295 49.60908,6.13274 49.60977,6.13278
            49.61100,6.13307 49.61153,6.13310 49.61217,6.13301 49.61286,6.13270 49.61364,6.13200
            49.61453,6.13067 49.61461,6.13047 49.61459,6.13010 49.61376,6.12780 49.61669,6.12626
            49.61679,6.12628 49.61703,6.12674 49.61728,6.12883 49.61835,6.13601 49.61860,6.13887
            49.61912,6.14136 49.61857,6.14156
            """)

        private static func line(_ points: String) -> [Coordinate] {
            points.split(whereSeparator: \.isWhitespace).map { point in
                let numbers = point.split(separator: ",").compactMap { Double($0) }
                return Coordinate(latitude: numbers[0], longitude: numbers[1])
            }
        }
    }

    final class DemoCore: Mapache, @unchecked Sendable {
        override func status(nowMs: UInt64) -> Status {
            var status = super.status(nowMs: nowMs)
            switch Demo.screen {
            case "trip", "map":
                status.dash = .showing
                status.alert = "Radar de 50 a 400 m"
                status.trip = Trip(
                    destination: Demo.hall, calculating: false, failed: false, remainingM: 4700,
                    remainingS: 660, arrivalUnixS: Int64(Date.now.timeIntervalSince1970) + 660,
                    next: "En 300 m, a la derecha por Rue de Hollerich.",
                    routes: [
                        RouteChoice(
                            summary: "Route d'Esch", lengthM: 4700, durationS: 660, chosen: true),
                        RouteChoice(
                            summary: "Pont Viaduc", lengthM: 5000, durationS: 720, chosen: false),
                    ])
            case "test":
                status.dash = .showing
                status.test = TestStep(
                    number: 4, count: 9,
                    text: "Prueba 1. ¿Ves un giro a la derecha a 110 m, «Prueba 1»?",
                    question: true, remainingS: 17, isOver: false, findings: [])
            default:
                break
            }
            return status
        }

        override func overview() -> Overview {
            guard ["trip", "map"].contains(Demo.screen) else { return super.overview() }
            return Demo.overview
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
