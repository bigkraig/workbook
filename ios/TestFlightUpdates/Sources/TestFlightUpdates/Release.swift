import Foundation

struct Release: Decodable {
    let bundleID: String
    let appID: String
    let version: String
    let build: String
    let minimumOS: String
    let expires: String

    // Compare numbers component by component, treating 1.2 and 1.2.0 as equal.
    private static func components(_ string: String) -> [UInt64]? {
        let parts = string.split(separator: ".", omittingEmptySubsequences: false)
        guard (1...3).contains(parts.count) else { return nil }
        var result = [UInt64](repeating: 0, count: 3)
        for (index, part) in parts.enumerated() {
            guard part.allSatisfy({ $0.isASCII && $0.isNumber }), let value = UInt64(part) else { return nil }
            result[index] = value
        }
        return result
    }

    func updateURL(for bundle: String, installedVersion: String, installedBuild: String,
                   os: OperatingSystemVersion, now: Date) -> URL? {
        guard bundleID == bundle, let id = UInt64(appID), id > 0, String(id) == appID,
              let expiration = ISO8601DateFormatter().date(from: expires), expiration > now,
              let minimum = Self.components(minimumOS),
              ![os.majorVersion, os.minorVersion, os.patchVersion].map(UInt64.init).lexicographicallyPrecedes(minimum),
              let version = Self.components(version), let installed = Self.components(installedVersion),
              let build = Self.components(build), let current = Self.components(installedBuild),
              (installed + current).lexicographicallyPrecedes(version + build)
        else { return nil }
        return URL(string: "https://beta.itunes.apple.com/v1/app/\(id)")
    }
}

struct CheckSchedule {
    private var lastCheck: Date?

    mutating func begin(at now: Date, deferredUntil: TimeInterval) -> Bool {
        guard now.timeIntervalSince1970 >= deferredUntil else { return false }
        if let lastCheck, (0..<900).contains(now.timeIntervalSince(lastCheck)) { return false }
        lastCheck = now
        return true
    }

    static func remindAfter(_ date: Date) -> TimeInterval {
        date.timeIntervalSince1970 + 24 * 60 * 60
    }
}
