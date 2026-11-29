import SwiftUI

/// The presentation remote: a big Next button (tap, Double Tap, or the crown forward), a
/// smaller Back button (or the crown backward) and the switch to the mouse pad.
struct RemoteView: View {
    @EnvironmentObject private var remote: RemoteCentral
    @AppStorage("crown.enabled") private var crownEnabled = true
    @FocusState private var crownFocused: Bool
    @State private var crown = 0.0
    @State private var crownStep = 0

    var body: some View {
        VStack(spacing: 6) {
            Button {
                remote.next()
            } label: {
                VStack(spacing: 2) {
                    Image(systemName: "chevron.right")
                        .font(.system(size: 46, weight: .bold))
                    Text("Next")
                        .font(.title3.weight(.bold))
                    LinkStateLabel()
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            .buttonStyle(PadButtonStyle(fill: Color.accentColor.opacity(remote.link == .ready ? 0.22 : 0.1), foreground: .accentColor))
            // Double Tap (watchOS 11+, wrist raised) presses this button.
            .handGestureShortcut(.primaryAction)
            .accessibilityLabel("Next slide")

            HStack(spacing: 6) {
                Button {
                    remote.previous()
                } label: {
                    Label("Back", systemImage: "chevron.left")
                        .font(.body.weight(.semibold))
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
                .buttonStyle(PadButtonStyle(fill: Color.gray.opacity(0.3), foreground: .primary))
                .accessibilityLabel("Previous slide")

                Button {
                    remote.mode = .mouse
                } label: {
                    Image(systemName: "cursorarrow.rays")
                        .font(.title3)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
                .buttonStyle(PadButtonStyle(fill: Color.gray.opacity(0.3), foreground: .primary))
                .frame(width: 52)
                .accessibilityLabel("Mouse pad")
            }
            .frame(height: 48)
        }
        .padding(.horizontal, 4)
        .padding(.bottom, 4)
        .ignoresSafeArea(.container, edges: .bottom)
        .overlay(alignment: .top) {
            WarningBanner()
        }
        .focusable(crownEnabled)
        .focused($crownFocused)
        .digitalCrownRotation($crown, from: -100_000, through: 100_000, by: 1, sensitivity: .low, isContinuous: true, isHapticFeedbackEnabled: true)
        .onChange(of: crown) { _, value in
            // One detent = one slide. The low sensitivity keeps a brushing sleeve from
            // skipping slides.
            let step = Int(value.rounded())
            guard crownEnabled, step != crownStep else { return }
            if step > crownStep {
                remote.next()
            } else {
                remote.previous()
            }
            crownStep = step
        }
        .onAppear {
            crownFocused = crownEnabled
            crownStep = Int(crown.rounded())
        }
        .toolbar {
            ToolbarItem(placement: .topBarLeading) {
                StatusLink()
            }
        }
    }
}

/// Large rounded pads that darken while pressed.
struct PadButtonStyle: ButtonStyle {
    var fill: Color
    var foreground: Color

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .foregroundStyle(foreground)
            .background(fill.opacity(configuration.isPressed ? 0.6 : 1), in: RoundedRectangle(cornerRadius: 22, style: .continuous))
            .contentShape(RoundedRectangle(cornerRadius: 22, style: .continuous))
    }
}
