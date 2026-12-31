#if os(iOS)
import StoreKit
import SwiftUI

public extension View {
    /// Attach once to the main window's root view.
    func testFlightUpdates() -> some View {
        #if DEBUG || targetEnvironment(simulator)
        self
        #else
        modifier(TestFlightPrompt())
        #endif
    }
}

private struct TestFlightPrompt: ViewModifier {
    @Environment(\.scenePhase) private var phase
    @Environment(\.openURL) private var openURL
    @AppStorage("TestFlightUpdates.deferredUntil") private var deferredUntil = 0.0
    @State private var schedule = CheckSchedule()
    @State private var update: Update?

    private struct Update {
        let installed: String
        let latest: String
        let url: URL
    }

    func body(content: Content) -> some View {
        content
            .task(id: phase) {
                guard phase == .active, update == nil,
                      schedule.begin(at: .now, deferredUntil: deferredUntil) else { return }
                let result = try? await check()
                guard !Task.isCancelled else { return }
                update = result
            }
            .alert(Text("Update Available"),
                   isPresented: Binding(get: { update != nil }, set: { if !$0 { update = nil } }),
                   presenting: update) { offer in
                Button { openURL(offer.url) } label: { Text("Update Now") }
                Button(role: .cancel) {
                    deferredUntil = CheckSchedule.remindAfter(.now)
                } label: {
                    Text("Remind Me Later")
                }
            } message: { offer in
                Text("Installed build \(offer.installed). Build \(offer.latest) is available in TestFlight.")
            }
    }

    private func check() async throws -> Update? {
        // Locally signed releases can also use the sandbox. Exclude provisioned
        // apps before asking StoreKit for the verified distribution environment.
        let bundle = Bundle.main
        guard bundle.url(forResource: "embedded", withExtension: "mobileprovision") == nil,
              let id = bundle.bundleIdentifier,
              let version = bundle.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String,
              let build = bundle.object(forInfoDictionaryKey: "CFBundleVersion") as? String,
              case let .verified(transaction) = try await AppTransaction.shared,
              transaction.environment == .sandbox, transaction.bundleID == id,
              let url = URL(string: "https://birdstreetexotics.com/testflight/\(id).json")
        else { return nil }

        let request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 8)
        let (data, response) = try await URLSession.shared.data(for: request)
        guard (response as? HTTPURLResponse)?.statusCode == 200, response.url == url else { return nil }
        let release = try JSONDecoder().decode(Release.self, from: data)
        guard let link = release.updateURL(for: id, installedVersion: version, installedBuild: build,
                                           os: ProcessInfo.processInfo.operatingSystemVersion, now: .now)
        else { return nil }
        return Update(installed: build, latest: release.build, url: link)
    }
}
#endif
