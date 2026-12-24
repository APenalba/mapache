import Foundation
import Network

/// Carries out the requests of the core.
final class Network: Sendable {
    private let session: URLSession = {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.httpCookieStorage = nil
        configuration.httpShouldSetCookies = false
        configuration.urlCredentialStorage = nil
        configuration.urlCache = nil
        // Waze holds a request for up to 11 seconds when it has no news.
        configuration.timeoutIntervalForRequest = 15
        // Two megabytes of map on a bad connection take a while.
        configuration.timeoutIntervalForResource = 100
        return URLSession(configuration: configuration)
    }()

    func perform(_ call: HttpCall) async -> HttpAnswer {
        let nothing = HttpAnswer(status: 0, headers: [], body: Data(), url: call.url)
        guard let url = URL(string: call.url) else {
            LogFile.shared.add("network", "\(call.id) is not a valid address")
            return nothing
        }
        var request = URLRequest(url: url)
        request.httpMethod = call.body == nil ? "GET" : "POST"
        request.httpBody = call.body
        for header in call.headers {
            request.setValue(header.value, forHTTPHeaderField: header.name)
        }

        // Only the host is logged: the rest of the address may say where the rider goes.
        let start = Clock.nowMs
        let host = url.host() ?? "?"
        do {
            let redirects = call.followRedirects ? nil : StayHere()
            let (body, response) = try await session.data(for: request, delegate: redirects)
            guard let http = response as? HTTPURLResponse else { return nothing }
            LogFile.shared.add(
                "network",
                "\(call.id) \(host) \(http.statusCode), \(body.count) bytes, \(Clock.nowMs - start) ms")
            let headers = http.allHeaderFields.map { Header(name: "\($0.key)", value: "\($0.value)") }
            return HttpAnswer(
                status: UInt16(clamping: http.statusCode), headers: headers, body: body,
                url: http.url?.absoluteString ?? call.url)
        } catch {
            let code = (error as NSError).code
            LogFile.shared.add(
                "network", "\(call.id) \(host) failed (\(code)), \(Clock.nowMs - start) ms")
            return nothing
        }
    }
}

private final class StayHere: NSObject, URLSessionTaskDelegate {
    func urlSession(
        _ session: URLSession, task: URLSessionTask,
        willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest
    ) async -> URLRequest? {
        nil
    }
}

/// What there is to reach others with, now and whenever it changes.
final class ConnectionWatch: Sendable {
    private let monitor = NWPathMonitor()

    func start(_ report: @escaping @MainActor (Connection) -> Void) {
        monitor.pathUpdateHandler = { path in
            let connection: Connection =
                if path.status != .satisfied {
                    .offline
                } else if path.isExpensive || path.isConstrained {
                    .metered
                } else {
                    .free
                }
            Task { @MainActor in report(connection) }
        }
        monitor.start(queue: .main)
    }
}
