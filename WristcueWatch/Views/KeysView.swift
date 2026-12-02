import SwiftUI
import WristcueKit

/// Arrow keys around Enter, Backspace at the bottom left and the mode switch at the bottom
/// right: for menus, dialogs, lists and players on the PC. Double Tap presses Enter; the
/// crown sends up and down (unless switched off, like next/back on the slides screen).
struct KeysView: View {
    @EnvironmentObject private var remote: RemoteCentral
    @AppStorage("crown.enabled") private var crownEnabled = true
    @FocusState private var crownFocused: Bool
    @State private var crown = 0.0
    @State private var crownStep = 0

    var body: some View {
        // Three equal columns, so the arrows line up as a cross around Enter.
        RemoteScreen(showsLabel: false) {
            VStack(spacing: 6) {
                HStack(spacing: 6) {
                    // Low in the cell: its top lies under the display's rounded corner.
                    StatusLabel(compact: true)
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom)
                        .padding(.bottom, 6)
                        .allowsHitTesting(false)
                    key(.up, symbol: "chevron.up", label: "Up")
                    Color.clear
                }
                HStack(spacing: 6) {
                    key(.left, symbol: "chevron.left", label: "Left")
                    Button {
                        guard SwipeGuard.shared.allowsTap else { return }
                        remote.key(.enter)
                    } label: {
                        VStack(spacing: 0) {
                            Image(systemName: "return")
                                .font(.title2.weight(.bold))
                            if remote.link != .ready {
                                Image(systemName: "antenna.radiowaves.left.and.right")
                                    .font(.caption2)
                                    .foregroundStyle(.secondary)
                            }
                        }
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                    }
                    .buttonStyle(PadButtonStyle(fill: Color.accentColor.opacity(remote.link == .ready ? 0.22 : 0.1), foreground: .accentColor))
                    // Double Tap (watchOS 11+, wrist raised) presses this button.
                    .handGestureShortcut(.primaryAction)
                    .accessibilityLabel("Enter")
                    key(.right, symbol: "chevron.right", label: "Right")
                }
                HStack(spacing: 6) {
                    key(.backspace, symbol: "delete.left", label: "Backspace")
                    key(.down, symbol: "chevron.down", label: "Down")
                    ModeButton()
                }
                .frame(height: 48)
            }
            .contentShape(Rectangle())
            .swipeLeftOpensComputers()
        }
        .focusable(crownEnabled)
        .focused($crownFocused)
        .digitalCrownRotation($crown, from: -100_000, through: 100_000, by: 1, sensitivity: .low, isContinuous: true, isHapticFeedbackEnabled: true)
        .onChange(of: crown) { _, value in
            // One detent = one key. Turning up moves down a list, like next on the slides.
            let step = Int(value.rounded())
            guard crownEnabled, step != crownStep else { return }
            remote.key(step > crownStep ? .down : .up)
            crownStep = step
        }
        .onAppear {
            crownFocused = crownEnabled
            crownStep = Int(crown.rounded())
        }
    }

    private func key(_ code: KeyCode, symbol: String, label: LocalizedStringKey) -> some View {
        Button {
            guard SwipeGuard.shared.allowsTap else { return }
            remote.key(code)
        } label: {
            Image(systemName: symbol)
                .font(.title3.weight(.semibold))
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .buttonStyle(PadButtonStyle(fill: Color.gray.opacity(0.3), foreground: .primary))
        .accessibilityLabel(label)
    }
}
