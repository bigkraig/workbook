import Foundation

enum APIError: LocalizedError {
    /// The request was bounced to the Sign in with Apple gate.
    case notSignedIn
    /// Signed in, but not let in: the server's own words on why (not invited,
    /// or not an owner).
    case forbidden(String?)
    /// The server turned the request down and said why.
    case refused(String)
    case server(Int)
    case decoding

    var errorDescription: String? {
        switch self {
        case .notSignedIn: return "Sign in to continue."
        case .forbidden(let said): return said ?? "This Apple ID isn't allowed to use Workbook."
        case .refused(let said): return said
        case .server(let code): return "The server returned an error (\(code))."
        case .decoding: return "The server sent something unexpected."
        }
    }
}

/// Client for the Workbook REST API (`/v1/…`).
struct API {
    let settings: AppSettings

    private func url(_ path: String, query: [URLQueryItem] = []) -> URL {
        var components = URLComponents(url: settings.baseURL, resolvingAgainstBaseURL: false)!
        components.path = path
        if !query.isEmpty { components.queryItems = query }
        return components.url!
    }

    /// Fetch raw bytes. A response that isn't from our host (the gate
    /// redirected to Apple) or is HTML where data was expected means the
    /// session is missing or expired.
    func data(_ path: String, query: [URLQueryItem] = [], post body: Data? = nil, method: String? = nil) async throws -> (Data, String) {
        var request = URLRequest(url: url(path, query: query))
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        if let method { request.httpMethod = method }
        if let body {
            request.httpMethod = "POST"
            request.httpBody = body
            request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        }
        let method = request.httpMethod ?? "GET"
        let data: Data, response: URLResponse
        do {
            (data, response) = try await URLSession.shared.data(for: request)
        } catch {
            // A request that never got an answer is worth knowing about; one
            // that was cancelled (the screen went away) or made offline isn't.
            if let failure = error as? URLError,
               ![.cancelled, .notConnectedToInternet, .networkConnectionLost, .dataNotAllowed].contains(failure.code) {
                ClientEvents.report(ClientEvent(kind: .apiError, message: "\(method) got no answer (\(failure.code.rawValue))",
                                                route: ClientEvent.route(for: path)), to: settings.baseURL)
            }
            throw error
        }
        guard let http = response as? HTTPURLResponse else { throw APIError.decoding }
        let contentType = http.value(forHTTPHeaderField: "Content-Type") ?? ""
        let bounced = http.url?.host() != settings.baseURL.host()
        if bounced || http.statusCode == 401 {
            await MainActor.run { settings.needsLogin = true }
            throw APIError.notSignedIn
        }
        // The API explains a refusal in plain text.
        let said = contentType.hasPrefix("text/plain")
            ? String(data: data, encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines) : nil
        if http.statusCode == 403 {
            let said = said.flatMap { $0.isEmpty ? nil : $0 }
            // Refused content means this address isn't invited (managing the
            // list is refused for a different reason: not an owner).
            if !path.hasPrefix("/v1/invitations") {
                await MainActor.run { settings.notInvited = said ?? "This Apple ID isn't allowed to use Workbook." }
            }
            throw APIError.forbidden(said)
        }
        if http.statusCode == 400, let said, !said.isEmpty { throw APIError.refused(said) }
        guard (200..<300).contains(http.statusCode) else {
            if http.statusCode >= 500 {
                ClientEvents.report(ClientEvent(kind: .apiError, message: "\(method) → \(http.statusCode)",
                                                route: ClientEvent.route(for: path),
                                                requestID: http.value(forHTTPHeaderField: "X-Request-Id")),
                                    to: settings.baseURL)
            }
            throw APIError.server(http.statusCode)
        }
        return (data, contentType)
    }

    private func json<T: Decodable>(_ type: T.Type, _ path: String, query: [URLQueryItem] = [], post body: Data? = nil) async throws -> T {
        let (data, _) = try await data(path, query: query, post: body)
        do { return try JSONDecoder().decode(type, from: data) } catch { throw APIError.decoding }
    }

    // MARK: - Endpoints

    func vehicles() async throws -> [Vehicle] {
        try await json([Vehicle].self, "/v1/vehicles")
    }

    func vehicleImagePath(_ vehicle: Vehicle) -> String {
        "/v1/vehicles/\(vehicle.year)/\(vehicle.vehicle)/illustrations"
    }

    func rootNode(_ vehicle: Vehicle) async throws -> TreeNode {
        try await json(TreeNode.self, "/v1/vehicle_component_tree/\(vehicle.year)/\(vehicle.vehicle)")
    }

    func node(_ id: Int) async throws -> TreeNode {
        try await json(TreeNode.self, "/v1/vehicle_component_tree/nodes/\(id)")
    }

    func documents(node id: Int) async throws -> [DocumentSummary] {
        try await json([DocumentSummary].self, "/v1/vehicle_component_tree/nodes/\(id)/documents")
    }

    func search(_ vehicle: Vehicle, query: String) async throws -> [DocumentSummary] {
        try await json([DocumentSummary].self, "/v1/vehicles/\(vehicle.year)/\(vehicle.vehicle)/documents/search",
                       query: [URLQueryItem(name: "q", value: query)])
    }

    /// Documents a cross-reference points at (by labor-operation number).
    func resolve(_ ref: NestedRef, vehicle: Vehicle) async throws -> [DocumentSummary] {
        let body = try JSONSerialization.data(withJSONObject: [
            "year": vehicle.year, "vehicle": vehicle.vehicle,
            "aposNumber": ref.aposNumber, "documentType": "RL",
        ])
        return try await json([DocumentSummary].self, "/v1/workshop_literature/search", post: body)
    }

    func document(_ hkapId: String) async throws -> WorkshopDocument {
        let (data, _) = try await data("/v1/workshop_literature/\(hkapId)")
        guard let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            throw APIError.decoding
        }
        return WorkshopDocument(json: object)
    }

    // MARK: - Access

    /// Who the signed-in person is to this server. Nil from a server that
    /// doesn't say (an older one).
    func me() async -> Me? {
        try? await json(Me.self, "/v1/me")
    }

    func people() async throws -> People {
        try await json(People.self, "/v1/invitations")
    }

    func invite(email: String, note: String) async throws {
        let body = try JSONSerialization.data(withJSONObject: ["email": email, "note": note])
        _ = try await data("/v1/invitations", post: body)
    }

    func removeInvitation(_ email: String) async throws {
        // The address is one path segment; URLComponents escapes what needs it.
        do { _ = try await data("/v1/invitations/\(email)", method: "DELETE") }
        catch APIError.server(404) { /* already gone */ }
    }

    func translations() async throws -> [String: String] {
        try await json([String: String].self, "/v1/content/translations")
    }

    func tool(_ number: String, vehicle: Vehicle) async throws -> ToolData {
        let id = Data(number.utf8).base64EncodedString()
        return try await json(ToolData.self, "/v1/content/tool_data/\(vehicle.year)/\(vehicle.vehicle)/\(id)")
    }

    func toolImagePath(_ number: String) -> String {
        "/v1/content/tool_image/\(Data(number.utf8).base64EncodedString())"
    }

    func figurePath(_ key: String) -> String {
        "/v1/content/workshop_image/\(key)/large"
    }

    func mediaPath(_ id: String) -> String {
        "/v1/content/media/\(id)"
    }
}

/// In-memory cache for illustrations, tool photos and PDFs, keyed by API path.
actor MediaStore {
    static let shared = MediaStore()
    private var cache: [String: (Data, String)] = [:]
    private var order: [String] = []
    private var inFlight: [String: Task<(Data, String), Error>] = [:]

    func load(_ path: String, api: API) async throws -> (data: Data, contentType: String) {
        if let hit = cache[path] { return hit }
        if let task = inFlight[path] { return try await task.value }
        let task = Task { try await api.data(path) }
        inFlight[path] = task
        defer { inFlight[path] = nil }
        let value = try await task.value
        cache[path] = value
        order.append(path)
        // Keep the most recent ~60 items; workshop SVGs run 200 KB+ each.
        if order.count > 60 { cache[order.removeFirst()] = nil }
        return value
    }

    func clear() {
        cache.removeAll()
        order.removeAll()
    }
}
