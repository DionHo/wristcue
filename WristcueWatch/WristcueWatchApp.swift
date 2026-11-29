import SwiftUI

@main
struct WristcueWatchApp: App {
    @StateObject private var remote = RemoteCentral()

    var body: some Scene {
        WindowGroup {
            RootView()
                .environmentObject(remote)
        }
    }
}
