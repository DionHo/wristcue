import SwiftUI
import WatchKit
import WristcueKit

/// A touchpad like a Windows precision touchpad: drag moves the pointer, a tap clicks,
/// tap-then-hold-and-move drags (left button held), two quick taps double-click. Right
/// click has its own button; the crown scrolls. Fast swipes carry further than slow ones,
/// and a finger that moves into the edge zone and rests there keeps the pointer going.
struct MousePadView: View {
    @EnvironmentObject private var remote: RemoteCentral
    @FocusState private var crownFocused: Bool
    @State private var crown = 0.0
    @State private var crownStep = 0
    @State private var gesture = TouchpadGesture()
    @State private var padSize = CGSize.zero

    var body: some View {
        VStack(spacing: 6) {
            pad
            HStack(spacing: 6) {
                Button {
                    remote.click(.right)
                } label: {
                    Text("Right click")
                        .font(.body.weight(.semibold))
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
                .buttonStyle(PadButtonStyle(fill: Color.gray.opacity(0.3), foreground: .primary))

                Button {
                    remote.mode = .slides
                } label: {
                    Image(systemName: "rectangle.on.rectangle")
                        .font(.title3)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
                .buttonStyle(PadButtonStyle(fill: Color.accentColor.opacity(0.22), foreground: .accentColor))
                .frame(width: 52)
                .accessibilityLabel("Back to slides")
            }
            .frame(height: 48)
        }
        .padding(.horizontal, 4)
        .padding(.bottom, 4)
        .ignoresSafeArea(.container, edges: .bottom)
        .overlay(alignment: .top) {
            WarningBanner()
        }
        .focusable()
        .focused($crownFocused)
        .digitalCrownRotation($crown, from: -100_000, through: 100_000, by: 1, sensitivity: .medium, isContinuous: true, isHapticFeedbackEnabled: true)
        .onChange(of: crown) { _, value in
            let step = Int(value.rounded())
            // Crown up (clockwise) scrolls up, like a wheel turned away from you.
            remote.scroll(step - crownStep)
            crownStep = step
        }
        .onAppear {
            crownFocused = true
            crownStep = Int(crown.rounded())
        }
        .toolbar {
            ToolbarItem(placement: .topBarLeading) {
                StatusLink()
            }
        }
    }

    private var pad: some View {
        RoundedRectangle(cornerRadius: 22, style: .continuous)
            .fill(Color.gray.opacity(0.18))
            .overlay {
                VStack(spacing: 2) {
                    Image(systemName: "hand.draw")
                        .font(.title3)
                    Text("Drag moves · tap clicks")
                        .font(.footnote)
                        .multilineTextAlignment(.center)
                    LinkStateLabel()
                }
                .foregroundStyle(.secondary)
                .allowsHitTesting(false)
            }
            .contentShape(Rectangle())
            .onGeometryChange(for: CGSize.self) { proxy in
                proxy.size
            } action: { size in
                padSize = size
            }
            .gesture(
                DragGesture(minimumDistance: 0, coordinateSpace: .local)
                    .onChanged { value in
                        gesture.changed(value, in: padSize, remote: remote)
                    }
                    .onEnded { value in
                        gesture.ended(value, remote: remote)
                    }
            )
            .accessibilityLabel("Touchpad")
    }
}

/// Turns one finger on the pad into pointer movement, clicks and drags.
///
/// A tap's click is held back for a moment. If the finger comes down again within that
/// time, the second touch decides: moving makes it a drag with the left button held, a
/// second tap makes a double-click, holding still gives back the single click. Without the
/// delay, a drag would start as click + press, which programs read as a double-click drag.
///
/// The pad is small, so two things make up for it (docs/RESEARCH.md, "Pointing on a small
/// touch surface"): the gain rises with finger speed (pointer acceleration), and the outer
/// band works like RubberEdge (Casiez et al. 2007): once the finger has moved into it, its
/// distance from the entry point sets a speed at which the pointer keeps moving, like a
/// rubber band. It starts at zero, so there is no jump, and moving the finger steers it.
struct TouchpadGesture {
    /// Movement below this (points) still counts as a tap.
    private static let tapSlop: Double = 6
    private static let tapDuration: TimeInterval = 0.3
    /// How long a tap waits for a second touch.
    private static let clickDelay: TimeInterval = 0.25

    /// Points on the watch to units for the PC (the PC's speed setting scales further),
    /// from slow to fast finger movement in points per second, with a smooth step between.
    private static let slowGain: Double = 1.6
    private static let fastGain: Double = 9
    private static let slowSpeed: Double = 40
    private static let fastSpeed: Double = 600

    /// Width of the edge zone inside the pad's border; everything beyond the border counts
    /// too. Narrow, because a fingertip's centre stays well away from where it touches.
    private static let edgeBand: Double = 6
    /// Distance from the entry point (points) that does nothing yet, against creeping.
    private static let edgeDeadZone: Double = 2
    /// Pointer speed per point of distance beyond the dead zone, in units per second.
    private static let edgeRate: Double = 21
    private static let edgeMaxDistance: Double = 26

    private var start: Date?
    private var last: CGPoint?
    private var lastTime: Date?
    private var speed: Double = 0
    private var travelled: Double = 0
    private var followsTap = false
    private var dragging = false
    private var lastTapEnd: Date?
    private var pendingClick: DispatchWorkItem?
    /// The edge zone only reacts to a finger that came from the middle, not to one put down
    /// at the edge.
    private var edgeArmed = false
    private var edgeAnchor: CGPoint?

    mutating func changed(_ value: DragGesture.Value, in size: CGSize, remote: RemoteCentral) {
        guard let previous = last, start != nil else {
            // Finger down.
            start = Date()
            last = value.location
            lastTime = value.time
            speed = 0
            travelled = 0
            edgeArmed = !Self.inEdge(value.location, size)
            edgeAnchor = nil
            if let click = pendingClick, let tapEnd = lastTapEnd, Date().timeIntervalSince(tapEnd) < Self.clickDelay {
                click.cancel()
                followsTap = true
            } else {
                followsTap = false
            }
            pendingClick = nil
            return
        }
        let dx = Double(value.location.x - previous.x)
        let dy = Double(value.location.y - previous.y)
        let dt = max(value.time.timeIntervalSince(lastTime ?? value.time), 1.0 / 120)
        lastTime = value.time
        // Smoothed, since touch events do not arrive at an even pace.
        speed = 0.6 * (hypot(dx, dy) / dt) + 0.4 * speed
        travelled += abs(dx) + abs(dy)
        last = value.location
        guard travelled > Self.tapSlop else { return }
        if followsTap, !dragging {
            dragging = true
            remote.press(.down)
        }
        let gain = Self.gain(at: speed)
        remote.move(dx: dx * gain, dy: dy * gain)
        followEdge(value.location, in: size, remote: remote)
    }

    mutating func ended(_ value: DragGesture.Value, remote: RemoteCentral) {
        defer {
            start = nil
            last = nil
            lastTime = nil
            travelled = 0
            followsTap = false
            edgeArmed = false
            edgeAnchor = nil
        }
        remote.setEdgeVelocity(dx: 0, dy: 0)
        if dragging {
            dragging = false
            lastTapEnd = nil
            remote.press(.up)
            return
        }
        let duration = start.map { Date().timeIntervalSince($0) } ?? 0
        let isTap = travelled <= Self.tapSlop && duration < Self.tapDuration
        if followsTap {
            // The first tap's click was held back; send it now, and a second one for a
            // second tap (double-click).
            remote.click()
            if isTap {
                remote.click()
            }
            lastTapEnd = nil
            return
        }
        guard isTap else { return }
        lastTapEnd = Date()
        let click = DispatchWorkItem { [weak remote] in
            remote?.click()
        }
        pendingClick = click
        DispatchQueue.main.asyncAfter(deadline: .now() + Self.clickDelay, execute: click)
    }

    private mutating func followEdge(_ point: CGPoint, in size: CGSize, remote: RemoteCentral) {
        guard Self.inEdge(point, size) else {
            edgeArmed = true
            if edgeAnchor != nil {
                edgeAnchor = nil
                remote.setEdgeVelocity(dx: 0, dy: 0)
            }
            return
        }
        guard edgeArmed else { return }
        guard let anchor = edgeAnchor else {
            edgeAnchor = point
            WKInterfaceDevice.current().play(.click)
            return
        }
        let ox = Double(point.x - anchor.x)
        let oy = Double(point.y - anchor.y)
        let distance = hypot(ox, oy)
        guard distance > Self.edgeDeadZone else {
            remote.setEdgeVelocity(dx: 0, dy: 0)
            return
        }
        let rate = Self.edgeRate * (min(distance, Self.edgeMaxDistance) - Self.edgeDeadZone)
        remote.setEdgeVelocity(dx: ox / distance * rate, dy: oy / distance * rate)
    }

    private static func gain(at speed: Double) -> Double {
        let t = min(max((speed - slowSpeed) / (fastSpeed - slowSpeed), 0), 1)
        return slowGain + (fastGain - slowGain) * t * t * (3 - 2 * t)
    }

    private static func inEdge(_ point: CGPoint, _ size: CGSize) -> Bool {
        let width = Double(size.width)
        let height = Double(size.height)
        guard width > 2 * edgeBand, height > 2 * edgeBand else { return false }
        let x = Double(point.x)
        let y = Double(point.y)
        return x < edgeBand || y < edgeBand || x > width - edgeBand || y > height - edgeBand
    }
}
