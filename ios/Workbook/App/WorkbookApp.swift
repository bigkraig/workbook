import SwiftUI
import TestFlightUpdates

@main
struct WorkbookApp: App {
    @State private var settings = AppSettings()
    @State private var navigator = Navigator()

    var body: some Scene {
        WindowGroup {
            RootView()
                .testFlightUpdates()
                .environment(settings)
                .environment(navigator)
                .tint(Theme.brass)
                .preferredColorScheme(.light)
                .task { Diagnostics.shared.start(baseURL: settings.baseURL) }
        }
    }
}
