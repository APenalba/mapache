import Foundation
import Network

/// Carries out the requests of the core.
final class Network: Sendable {
    /// Waze holds a request for up to 11 seconds when it has no news.
    private let session = Network.makeSession(patience: 100)
    /// For the map: some megabytes on a bad connection take a while, and must not hold up the rest.
    private let mapSession = Network.makeSession(patience: 600)
    /// Pages behind a shared link can be of any size. Nothing that is of use comes near this: the
    /// largest piece of the map, Tokyo, has nine megabytes.
    private static let limit = 20_000_000

    private static func makeSession(patience: TimeInterval) -> URLSession {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.httpCookieStorage = nil
        configuration.httpShouldSetCookies = false
        configuration.urlCredentialStorage = nil
        configuration.urlCache = nil
        configuration.timeoutIntervalForRequest = 15
        configuration.timeoutIntervalForResource = patience
        return URLSession(configuration: configuration)
    }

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
            let answer = Task { [request] in try await load(request, delegate: redirects) }
            let limit = Task {
                guard let ms = call.timeoutMs else { return }
                try await Task.sleep(for: .milliseconds(ms))
                answer.cancel()
            }
            defer { limit.cancel() }
            let (body, response) = try await answer.value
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

    private func load(
        _ request: URLRequest, delegate: (any URLSessionTaskDelegate)?
    ) async throws -> (Data, URLResponse) {
        // Only the map is asked for by parts.
        let isMap = request.value(forHTTPHeaderField: "Range") != nil
        let (bytes, response) = try await (isMap ? mapSession : session)
            .bytes(for: request, delegate: delegate)
        // A server that ignores `Range` would send the whole file, hundreds of megabytes.
        if isMap, (response as? HTTPURLResponse)?.statusCode != 206 {
            bytes.task.cancel()
            return (Data(), response)
        }
        let length = max(0, Int(response.expectedContentLength))
        var body = Data(capacity: min(length, Self.limit))
        do {
            guard length <= Self.limit else { throw URLError(.dataLengthExceedsMaximum) }
            for try await byte in bytes {
                guard body.count < Self.limit else { throw URLError(.dataLengthExceedsMaximum) }
                body.append(byte)
            }
        } catch {
            bytes.task.cancel()
            throw error
        }
        return (body, response)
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
