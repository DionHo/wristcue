import SwiftUI
import WristcueKit

enum Route: Hashable {
    case computers
    case diagnostics
    case tips
}

private struct OpenComputersKey: EnvironmentKey {
    static var defaultValue: () -> Void { {} }
}

extension EnvironmentValues {
    /// Opens the computer list and the settings (held mode button).
    var openComputers: () -> Void {
        get { self[OpenComputersKey.self] }
        set { self[OpenComputersKey.self] = newValue }
    }
}

/// Decides which top-level screen is shown: a Bluetooth problem, the welcome screen, the
/// pairing flow, or the remote (slides or mouse pad).
struct RootView: View {
    @EnvironmentObject private var remote: RemoteCentral
    @Environment(\.scenePhase) private var scenePhase
    @State private var path: [Route] =
        UserDefaults.standard.string(forKey: "SlidecueDemo") == "computers" ? [.computers] : []

    var body: some View {
        NavigationStack(path: $path) {
            content
                .environment(\.openComputers, {
                    if path.last != .computers {
                        path.append(.computers)
                    }
                })
                .navigationDestination(for: Route.self) { route in
                    switch route {
                    case .computers:
                        ComputersView(path: $path)
                    case .diagnostics:
                        DiagnosticsView(log: remote.diagnostics)
                    case .tips:
                        TipsView()
                    }
                }
        }
        // `initial` covers a launch that never reaches the screen.
        .onChange(of: scenePhase, initial: true) { _, newPhase in
            switch newPhase {
            case .active:
                remote.noteScene("active")
                remote.setAppActive(true)
            case .background:
                remote.noteScene("background")
                remote.setAppActive(false)
            default:
                remote.noteScene("inactive")
                // Inactive is the wrist-down, dimmed state: the app is still frontmost and
                // keeps the link. It also passes through here on the way to or from the
                // background, which must not change anything.
                break
            }
        }
        .onChange(of: remote.pairing == nil) { _, _ in
            path.removeAll()
        }
    }

    @ViewBuilder
    private var content: some View {
        switch remote.bluetooth {
        case .poweredOff:
            NoticeView(symbol: "bolt.slash.fill", title: "Bluetooth is off", message: "Turn on Bluetooth in the Settings app on your watch.")
        case .unauthorized:
            NoticeView(symbol: "hand.raised.fill", title: "Bluetooth not allowed", message: "Allow Bluetooth for Slidecue under Settings › Privacy & Security › Bluetooth.")
        case .unsupported:
            NoticeView(symbol: "exclamationmark.triangle.fill", title: "Not supported", message: "This watch cannot connect to Bluetooth accessories.")
        case .unknown, .ready:
            if remote.pairing != nil {
                PairingView()
            } else if remote.computers.isEmpty {
                WelcomeView()
            } else if remote.link == .unknownToComputer {
                UnknownToComputerView()
            } else {
                switch remote.mode {
                case .slides: RemoteView()
                case .mouse: MousePadView()
                case .keys: KeysView()
                }
            }
        }
    }
}

struct NoticeView: View {
    let symbol: String
    let title: LocalizedStringKey
    let message: LocalizedStringKey

    var body: some View {
        ScrollView {
            VStack(spacing: 8) {
                Image(systemName: symbol)
                    .font(.largeTitle)
                    .foregroundStyle(.tint)
                Text(title)
                    .font(.headline)
                    .multilineTextAlignment(.center)
                Text(message)
                    .font(.footnote)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
            }
            .frame(maxWidth: .infinity)
            .padding()
        }
    }
}

/// First start: nothing paired yet.
struct WelcomeView: View {
    @EnvironmentObject private var remote: RemoteCentral

    var body: some View {
        ScrollView {
            VStack(spacing: 10) {
                Image(systemName: "chevron.right.2")
                    .font(.system(size: 34, weight: .bold))
                    .foregroundStyle(.tint)
                Text("No computer paired yet")
                    .font(.headline)
                    .multilineTextAlignment(.center)
                Button {
                    remote.startPairing()
                } label: {
                    Label("Pair computer", systemImage: "plus")
                }
                .tint(.accentColor)
                Text("On the computer: Slidecue › Pair watch.")
                    .font(.footnote)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
            }
            .frame(maxWidth: .infinity)
            .padding(.horizontal, 4)
        }
    }
}

/// The PC answered that it has no key for this watch (unpaired on the PC).
struct UnknownToComputerView: View {
    @EnvironmentObject private var remote: RemoteCentral

    var body: some View {
        ScrollView {
            VStack(spacing: 10) {
                Image(systemName: "link.badge.plus")
                    .font(.largeTitle)
                    .foregroundStyle(.orange)
                Text("The computer no longer knows this watch.")
                    .font(.headline)
                    .multilineTextAlignment(.center)
                if let name = remote.current?.name {
                    Text(verbatim: name)
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                }
                Text("Pair again to use it.")
                    .font(.footnote)
                    .foregroundStyle(.secondary)
                Button("Pair again") {
                    if let current = remote.current {
                        remote.forget(current)
                    }
                    remote.startPairing()
                }
                .tint(.accentColor)
                Button("Try again") {
                    remote.retryLink()
                }
            }
            .frame(maxWidth: .infinity)
            .padding(.horizontal, 4)
        }
    }
}

/// The computer's name with a coloured dot for the link. Only a label: the computer list
/// opens by holding the mode button.
struct StatusLabel: View {
    @EnvironmentObject private var remote: RemoteCentral
    /// The dot above the name, on up to two lines, for a narrow spot.
    var compact = false

    var body: some View {
        Group {
            if compact {
                VStack(spacing: 3) {
                    dot
                    Text(verbatim: name)
                        .font(.caption2.weight(.semibold))
                        .lineLimit(2)
                        .multilineTextAlignment(.center)
                        .minimumScaleFactor(0.7)
                }
            } else {
                HStack(spacing: 5) {
                    dot
                    Text(verbatim: name)
                        .font(.footnote.weight(.semibold))
                        .lineLimit(1)
                }
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(accessibilityText)
    }

    private var dot: some View {
        Circle()
            .fill(color)
            .frame(width: 7, height: 7)
    }

    private var name: String {
        remote.current?.name ?? "Slidecue"
    }

    private var color: Color {
        switch remote.link {
        case .ready: return .green
        case .unknownToComputer: return .red
        case .idle, .searching, .connecting, .authenticating: return .yellow
        }
    }

    private var accessibilityText: Text {
        switch remote.link {
        case .ready: return Text("Connected to \(remote.current?.name ?? "Slidecue")")
        default: return Text("Not connected")
        }
    }
}

/// A short hint when the PC reports a problem with the last command.
struct WarningBanner: View {
    @EnvironmentObject private var remote: RemoteCentral

    var body: some View {
        if let warning = remote.warning {
            Text(message(for: warning.status))
                .font(.footnote.weight(.semibold))
                .multilineTextAlignment(.center)
                .padding(.horizontal, 8)
                .padding(.vertical, 6)
                .frame(maxWidth: .infinity)
                .background(.orange.opacity(0.9), in: RoundedRectangle(cornerRadius: 12))
                .foregroundStyle(.black)
                .transition(.opacity)
        }
    }

    private func message(for status: CommandStatus) -> LocalizedStringKey {
        switch status {
        case .blocked: return "Target window runs as administrator – keys are blocked"
        case .permissionMissing: return "Permission missing on the computer – allow input in Slidecue"
        case .inputUnavailable: return "The computer cannot send key presses in this session"
        case .unsupported: return "The computer program is too old for this command"
        case .failed: return "The computer could not carry out the command"
        case .ok: return ""
        }
    }
}

/// Connection state shown in place of a dead button, so a press is never silently lost.
struct LinkStateLabel: View {
    @EnvironmentObject private var remote: RemoteCentral

    var body: some View {
        switch remote.link {
        case .ready:
            EmptyView()
        case .searching, .idle:
            Label("Looking for the computer …", systemImage: "antenna.radiowaves.left.and.right")
                .font(.footnote)
                .foregroundStyle(.secondary)
        case .connecting, .authenticating:
            Label("Connecting …", systemImage: "link")
                .font(.footnote)
                .foregroundStyle(.secondary)
        case .unknownToComputer:
            EmptyView()
        }
    }
}
