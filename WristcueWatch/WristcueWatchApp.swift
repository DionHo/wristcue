import SwiftUI
import WristcueKit

/// First milestone: an app that proves the build, signing and TestFlight pipeline.
/// The Bluetooth remote replaces this screen in the next steps.
@main
struct WristcueWatchApp: App {
    var body: some Scene {
        WindowGroup {
            HelloView()
        }
    }
}

struct HelloView: View {
    private var version: String {
        let info = Bundle.main.infoDictionary
        let short = info?["CFBundleShortVersionString"] as? String ?? "?"
        let build = info?["CFBundleVersion"] as? String ?? "?"
        return "\(short) (\(build))"
    }

    var body: some View {
        ScrollView {
            VStack(spacing: 8) {
                Image(systemName: "chevron.right.circle.fill")
                    .font(.system(size: 44))
                    .foregroundStyle(.tint)
                Text("Slidecue")
                    .font(.headline)
                Text("The remote arrives in the next build.")
                    .font(.footnote)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
                Text("Version \(version)")
                    .font(.footnote)
                    .foregroundStyle(.tertiary)
                Text("Protocol \(Int(WristcueProtocol.version))")
                    .font(.footnote)
                    .foregroundStyle(.tertiary)
            }
            .frame(maxWidth: .infinity)
            .padding()
        }
    }
}
