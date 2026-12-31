import Foundation
import Testing
@testable import TestFlightUpdates

struct ReleaseTests {
    private let now = Date(timeIntervalSince1970: 1_800_000_000)

    private func offer(bundleID: String = "com.example.app", appID: String = "12345",
                       version: String = "1.2", build: String = "10", minimumOS: String = "17.1",
                       expires: String = "2027-03-01T00:00:00Z") throws -> String? {
        let json = try JSONEncoder().encode([
            "bundleID": bundleID, "appID": appID, "version": version, "build": build,
            "minimumOS": minimumOS, "expires": expires,
        ])
        let release = try JSONDecoder().decode(Release.self, from: json)
        return release.updateURL(for: "com.example.app", installedVersion: "1.2.0", installedBuild: "9",
                                 os: .init(majorVersion: 17, minorVersion: 1, patchVersion: 0),
                                 now: now)?.absoluteString
    }

    @Test func numericVersionsAndBuilds() throws {
        #expect(try offer() == "https://beta.itunes.apple.com/v1/app/12345")
        #expect(try offer(build: "202612310950") != nil)
        #expect(try offer(build: "9.0.1") != nil)
        #expect(try offer(build: "9.0") == nil)
        #expect(try offer(build: "8") == nil)
        #expect(try offer(version: "1.10", build: "1") != nil)
        #expect(try offer(version: "1.1", build: "999") == nil)
    }

    @Test func unavailableOrMalformedOffers() throws {
        #expect(try offer(bundleID: "com.example.other") == nil)
        #expect(try offer(appID: "12345/other") == nil)
        #expect(try offer(minimumOS: "17.1.1") == nil)
        #expect(try offer(expires: "2027-01-15T08:00:00Z") == nil)
        #expect(try offer(expires: "invalid") == nil)
        #expect(try offer(version: "1..3") == nil)
        #expect(try offer(build: "10-beta") == nil)
    }

    @Test func foregroundThrottleAndReminder() {
        var schedule = CheckSchedule()
        #expect(schedule.begin(at: now, deferredUntil: 0) == true)
        #expect(schedule.begin(at: now + 899, deferredUntil: 0) == false)
        #expect(schedule.begin(at: now + 900, deferredUntil: 0) == true)
        let until = CheckSchedule.remindAfter(now)
        var afterRelaunch = CheckSchedule()
        #expect(afterRelaunch.begin(at: now + 86_399, deferredUntil: until) == false)
        #expect(afterRelaunch.begin(at: now + 86_400, deferredUntil: until) == true)
    }
}
