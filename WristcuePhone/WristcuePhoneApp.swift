import SwiftUI

/// The iPhone side is only a container: App Store Connect and TestFlight deliver the
/// watch app inside an iOS app. Everything real happens in the watch app, which talks
/// to the computer on its own.
@main
struct WristcuePhoneApp: App {
    var body: some Scene {
        WindowGroup {
            HostInfoView()
        }
    }
}

struct HostInfoView: View {
    private var version: String {
        let info = Bundle.main.infoDictionary
        let short = info?["CFBundleShortVersionString"] as? String ?? "?"
        let build = info?["CFBundleVersion"] as? String ?? "?"
        return "\(short) (\(build))"
    }

    var body: some View {
        ScrollView {
            VStack(spacing: 20) {
                Image(systemName: "applewatch.radiowaves.left.and.right")
                    .font(.system(size: 64))
                    .foregroundStyle(.tint)
                    .padding(.top, 48)

                Text("Slidecue")
                    .font(.largeTitle.bold())

                Text("This app runs on your Apple Watch. It changes slides on your computer over Bluetooth, directly from the watch; the iPhone is not needed during a talk.")
                    .multilineTextAlignment(.center)
                    .foregroundStyle(.secondary)

                VStack(alignment: .leading, spacing: 14) {
                    Label("Start the Slidecue program on your Windows or Ubuntu computer and choose Pair watch.", systemImage: "1.circle.fill")
                    Label("Open Slidecue on the watch, tap Pair computer and pick your computer.", systemImage: "2.circle.fill")
                    Label("Type the six-digit code from the watch into the computer. From then on they find each other without a code.", systemImage: "3.circle.fill")
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding()
                .background(.quaternary, in: RoundedRectangle(cornerRadius: 16))

                Text("Version \(version)")
                    .font(.footnote)
                    .foregroundStyle(.tertiary)
            }
            .padding(24)
        }
    }
}

#Preview {
    HostInfoView()
}
