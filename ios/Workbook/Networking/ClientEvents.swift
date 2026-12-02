import Foundation
import MetricKit

// What the app tells the server about its own trouble (`POST /v1/client-events`):
// failed requests, and the crashes and hangs iOS hands over at the next launch.
// Nothing that names the phone or its owner: no device name, no identifiers.

struct ClientEvent: Encodable, Equatable {
    enum Kind: String, Encodable { case error, crash, hang, apiError = "api_error" }

    var client = "ios"
    var kind: Kind
    var message: String
    var stack: String?
    /// The path with its ids taken out (`/v1/workshop_literature/{id}`).
    var route: String?
    var app_version: String = ClientEvent.appVersion
    var os: String? = ClientEvent.osVersion
    var request_id: String?

    /// The server cuts a longer message or stack (and refuses a body over 16 KB).
    static let messageLimit = 2_000
    static let stackLimit = 8_000

    init(kind: Kind, message: String, stack: String? = nil, route: String? = nil, requestID: String? = nil) {
        self.kind = kind
        self.message = String(message.prefix(Self.messageLimit))
        self.stack = stack.map { String($0.prefix(Self.stackLimit)) }
        self.route = route
        self.request_id = requestID
    }

    /// Marketing version and build: "1.0 (202612021530)".
    static let appVersion: String = {
        let info = Bundle.main.infoDictionary
        let version = info?["CFBundleShortVersionString"] as? String ?? "0"
        guard let build = info?["CFBundleVersion"] as? String else { return version }
        return "\(version) (\(build))"
    }()

    /// "iOS 27.1" (with the patch number when there is one).
    static let osVersion: String = {
        let v = ProcessInfo.processInfo.operatingSystemVersion
        return "iOS \(v.majorVersion).\(v.minorVersion)" + (v.patchVersion > 0 ? ".\(v.patchVersion)" : "")
    }()

    /// A request path with everything that identifies a record replaced by
    /// `{id}`: numbers, document ids, encoded tool numbers, addresses. API path
    /// words are lowercase letters with underscores; anything else is data.
    static func route(for path: String) -> String {
        let bare = path.split(separator: "?", maxSplits: 1, omittingEmptySubsequences: false).first.map(String.init) ?? path
        return bare.split(separator: "/", omittingEmptySubsequences: false).map { part -> String in
            let s = String(part)
            if s.isEmpty { return s }
            if s.first == "v", s.count <= 3, s.dropFirst().allSatisfy(\.isNumber) { return s }   // the API version
            let word = s.allSatisfy { $0.isASCII && ($0.isLowercase || $0 == "-" || $0 == "_") }
            return word ? s : "{id}"
        }.joined(separator: "/")
    }

    /// MetricKit's call-stack tree cut down to what symbolication needs and to
    /// `limit` characters: the thread the crash or hang is attributed to (every
    /// thread when none is), each frame as "Binary+offset", outermost frames
    /// dropped first, and each binary's UUID once.
    static func trimmedCallStack(_ json: Data, limit: Int = stackLimit) -> String? {
        guard var root = (try? JSONSerialization.jsonObject(with: json)) as? [String: Any] else { return nil }
        if let inner = root["callStackTree"] as? [String: Any] { root = inner }
        guard let stacks = root["callStacks"] as? [[String: Any]], !stacks.isEmpty else { return nil }
        let attributed = stacks.filter { $0["threadAttributed"] as? Bool == true }
        var threads = (attributed.isEmpty ? stacks : attributed).map { stack -> [(binary: String, uuid: String?, offset: Int)] in
            var frames: [(String, String?, Int)] = []
            var level = stack["callStackRootFrames"] as? [[String: Any]] ?? []
            while let frame = level.first, frames.count < 512 {
                frames.append((frame["binaryName"] as? String ?? "?", frame["binaryUUID"] as? String,
                               (frame["offsetIntoBinaryTextSegment"] as? NSNumber)?.intValue ?? 0))
                level = frame["subFrames"] as? [[String: Any]] ?? []
            }
            return frames
        }
        var depth = threads.map(\.count).max() ?? 0
        while true {
            var binaries: [String: String] = [:]
            let out = threads.map { frames -> [String] in
                frames.prefix(depth).map { f in
                    if let uuid = f.uuid { binaries[f.binary] = uuid }
                    return "\(f.binary)+\(f.offset)"
                }
            }
            let object: [String: Any] = ["threads": out, "binaries": binaries]
            if let data = try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys]),
               let text = String(data: data, encoding: .utf8), text.count <= limit {
                return text
            }
            if depth > 1 { depth = depth * 3 / 4 } else if threads.count > 1 { threads.removeLast() } else { return nil }
        }
    }
}

enum ClientEvents {
    /// Tells the server about a problem. Returns at once; a report that can't
    /// be sent is dropped and never reported itself.
    static func report(_ event: ClientEvent, to baseURL: URL) {
        Task.detached(priority: .utility) { await deliver(event, to: baseURL) }
    }

    /// Sends one event and says whether the server took it.
    @discardableResult
    static func deliver(_ event: ClientEvent, to baseURL: URL) async -> Bool {
        var request = URLRequest(url: baseURL.appending(path: "v1").appending(path: "client-events"))
        request.httpMethod = "POST"
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        request.timeoutInterval = 20
        guard let body = try? JSONEncoder().encode(event), body.count <= 16 * 1024 else { return false }
        request.httpBody = body
        guard let (_, response) = try? await URLSession.shared.data(for: request) else { return false }
        return (200..<300).contains((response as? HTTPURLResponse)?.statusCode ?? 0)
    }
}

/// Receives the crash and hang reports iOS collected (delivered at a later
/// launch, at most once a day) and passes them on.
final class Diagnostics: NSObject, MXMetricManagerSubscriber {
    static let shared = Diagnostics()
    private var baseURL: URL?

    func start(baseURL: URL) {
        self.baseURL = baseURL
        MXMetricManager.shared.add(self)
    }

    func didReceive(_ payloads: [MXDiagnosticPayload]) {
        guard let baseURL else { return }
        for payload in payloads {
            for crash in payload.crashDiagnostics ?? [] {
                var what = [String]()
                if let type = crash.exceptionType { what.append("exception \(type)") }
                if let code = crash.exceptionCode { what.append("code \(code)") }
                if let signal = crash.signal { what.append("signal \(signal)") }
                if let reason = crash.terminationReason { what.append(reason) }
                let message = "Crash in \(crash.applicationVersion): " + (what.isEmpty ? "no details" : what.joined(separator: ", "))
                ClientEvents.report(ClientEvent(kind: .crash, message: message,
                                                stack: ClientEvent.trimmedCallStack(crash.callStackTree.jsonRepresentation())),
                                    to: baseURL)
            }
            for hang in payload.hangDiagnostics ?? [] {
                let seconds = hang.hangDuration.converted(to: .seconds).value
                let message = "Hang in \(hang.applicationVersion): \(String(format: "%.1f", seconds)) s"
                ClientEvents.report(ClientEvent(kind: .hang, message: message,
                                                stack: ClientEvent.trimmedCallStack(hang.callStackTree.jsonRepresentation())),
                                    to: baseURL)
            }
        }
    }
}
