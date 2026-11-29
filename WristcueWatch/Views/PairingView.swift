import SwiftUI
import WristcueKit

/// Pairing: find a PC whose "Pair watch" window is open, show the code to type on the PC.
struct PairingView: View {
    @EnvironmentObject private var remote: RemoteCentral

    var body: some View {
        ScrollView {
            VStack(spacing: 8) {
                switch remote.pairing {
                case .searching, .none:
                    searching
                case let .exchanging(name):
                    header(name)
                    ProgressView()
                    Text("Exchanging keys …")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                case let .showingCode(name, code, attemptsLeft):
                    header(name)
                    Text(verbatim: formatPairingCode(code))
                        .font(.system(size: 36, weight: .bold, design: .rounded).monospacedDigit())
                        .foregroundStyle(.tint)
                        .accessibilityLabel(Text(verbatim: String(format: "%06d", code).map(String.init).joined(separator: " ")))
                    Text("Type this code on the computer")
                        .font(.headline)
                        .multilineTextAlignment(.center)
                    if let attemptsLeft {
                        Text("Wrong code on the computer – \(attemptsLeft) attempts left")
                            .font(.footnote)
                            .foregroundStyle(.orange)
                            .multilineTextAlignment(.center)
                    } else {
                        Label("Waiting for the computer …", systemImage: "hourglass")
                            .font(.footnote)
                            .foregroundStyle(.secondary)
                    }
                case let .paired(name):
                    Image(systemName: "checkmark.circle.fill")
                        .font(.system(size: 40))
                        .foregroundStyle(.green)
                    Text("Paired with")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                    Text(verbatim: name)
                        .font(.headline)
                case let .failed(failure):
                    Image(systemName: "xmark.circle.fill")
                        .font(.system(size: 36))
                        .foregroundStyle(.red)
                    Text(message(for: failure))
                        .font(.footnote)
                        .multilineTextAlignment(.center)
                    Button("Try again") {
                        remote.startPairing()
                    }
                    .tint(.accentColor)
                }
                if !isPaired {
                    Button("Cancel", role: .cancel) {
                        remote.cancelPairing()
                    }
                }
            }
            .frame(maxWidth: .infinity)
            .padding(.horizontal, 4)
        }
        // No navigation title: on a 40 mm watch it would push the code's hint off screen.
    }

    private var isPaired: Bool {
        if case .paired = remote.pairing { return true }
        return false
    }

    @ViewBuilder
    private var searching: some View {
        if remote.openComputers.count > 1 {
            Text("Choose your computer")
                .font(.headline)
            ForEach(remote.openComputers) { computer in
                Button {
                    remote.pair(with: computer)
                } label: {
                    Label {
                        Text(verbatim: computer.name)
                    } icon: {
                        Image(systemName: "desktopcomputer")
                    }
                }
            }
        } else {
            ProgressView()
            Text("Looking for a computer …")
                .font(.headline)
                .multilineTextAlignment(.center)
            Text("On the computer: Slidecue › Pair watch.")
                .font(.footnote)
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
        }
    }

    private func header(_ name: String) -> some View {
        VStack(spacing: 2) {
            Text("Pair with")
                .font(.footnote)
                .foregroundStyle(.secondary)
            Text(verbatim: name)
                .font(.headline)
                .lineLimit(2)
                .multilineTextAlignment(.center)
        }
    }

    private func message(for failure: PairingFailure) -> LocalizedStringKey {
        switch failure {
        case .wrongCode: return "The code was typed wrong three times. Start again on both devices."
        case .timeout: return "Pairing took too long."
        case .cancelledOnComputer: return "Pairing was cancelled on the computer."
        case .notOpen: return "The computer is not ready to pair. Choose Pair watch there first."
        case .busy: return "The computer is pairing with another watch."
        case .protocolError: return "Pairing failed: the answer from the computer did not check out."
        case .connectionLost: return "The connection was lost."
        }
    }
}
