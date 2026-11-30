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
            .gesture(
                // Global coordinates: the edge zone is measured from the display's edges.
                DragGesture(minimumDistance: 0, coordinateSpace: .global)
                    .onChanged { value in
                        gesture.changed(value, remote: remote)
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
/// touch surface"): the gain rises with finger speed (pointer acceleration), and a finger in
/// the outer band of the display keeps the pointer moving out across that edge, faster the
/// deeper it sits in the band (edge motion, as in touchpad drivers). Along the edge it works
/// like RubberEdge (Casiez et al. 2007): the distance moved since entering the band sets a
/// speed, so sliding the finger up or down the edge steers.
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

    /// Width of the edge zone along the display's edges (not the pad's): the pad leaves
    /// room around it, and a fingertip's centre stays well away from where it touches.
    private static let edgeBand: Double = 10
    /// Speed out across the edge, in units per second, from the band's inner border to the
    /// display's edge. It depends on where the finger is, not on how far it moved after
    /// entering: on the right edge a fingertip's centre barely gets further once inside, so
    /// a speed from the entry distance left the pointer standing there.
    private static let edgeSlowSpeed: Double = 35
    private static let edgeFastSpeed: Double = 65
    /// Steering along the edge: distance from the entry point (points) that does nothing
    /// yet, against creeping, then units per second per point, up to a maximum distance.
    private static let edgeDeadZone: Double = 2
    private static let edgeRate: Double = 5.25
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
    private var edgeAnchor: CGPoint?

    mutating func changed(_ value: DragGesture.Value, remote: RemoteCentral) {
        guard let previous = last, start != nil else {
            // Finger down.
            start = Date()
            last = value.location
            lastTime = value.time
            speed = 0
            travelled = 0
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
        followEdge(value.location, remote: remote)
    }

    mutating func ended(_ value: DragGesture.Value, remote: RemoteCentral) {
        defer {
            start = nil
            last = nil
            lastTime = nil
            travelled = 0
            followsTap = false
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

    private mutating func followEdge(_ point: CGPoint, remote: RemoteCentral) {
        // Every touch starts on the pad (the gesture only begins there), which is all the
        // edge zone asks for; it sits mostly outside the pad.
        guard let edge = Self.edge(at: point) else {
            if edgeAnchor != nil {
                edgeAnchor = nil
                remote.setEdgeVelocity(dx: 0, dy: 0)
            }
            return
        }
        let anchor: CGPoint
        if let existing = edgeAnchor {
            anchor = existing
        } else {
            anchor = point
            edgeAnchor = point
            WKInterfaceDevice.current().play(.click)
        }
        let dx = edge.x != 0 ? edge.x * Self.outwardSpeed(edge.depthX) : Self.steering(Double(point.x - anchor.x))
        let dy = edge.y != 0 ? edge.y * Self.outwardSpeed(edge.depthY) : Self.steering(Double(point.y - anchor.y))
        remote.setEdgeVelocity(dx: dx, dy: dy)
    }

    private static func outwardSpeed(_ depth: Double) -> Double {
        edgeSlowSpeed + (edgeFastSpeed - edgeSlowSpeed) * min(max(depth / edgeBand, 0), 1)
    }

    private static func steering(_ offset: Double) -> Double {
        let distance = min(abs(offset), edgeMaxDistance) - edgeDeadZone
        guard distance > 0 else { return 0 }
        return (offset < 0 ? -1 : 1) * edgeRate * distance
    }

    private static func gain(at speed: Double) -> Double {
        let t = min(max((speed - slowSpeed) / (fastSpeed - slowSpeed), 0), 1)
        return slowGain + (fastGain - slowGain) * t * t * (3 - 2 * t)
    }

    /// Which edges of the display `point` (global coordinates, which on the watch are the
    /// display's) is close to: the outward direction per axis (-1, 0 or 1) and how deep in
    /// the band it is (0 at the inner border, `edgeBand` at the display's edge and beyond).
    private static func edge(at point: CGPoint) -> (x: Double, y: Double, depthX: Double, depthY: Double)? {
        let screen = WKInterfaceDevice.current().screenBounds
        let width = Double(screen.width)
        let height = Double(screen.height)
        guard width > 2 * edgeBand, height > 2 * edgeBand else { return nil }
        let horizontal = axis(Double(point.x), size: width)
        let vertical = axis(Double(point.y), size: height)
        guard horizontal.direction != 0 || vertical.direction != 0 else { return nil }
        return (horizontal.direction, vertical.direction, horizontal.depth, vertical.depth)
    }

    private static func axis(_ value: Double, size: Double) -> (direction: Double, depth: Double) {
        if value < edgeBand {
            return (-1, min(edgeBand - value, edgeBand))
        }
        if value > size - edgeBand {
            return (1, min(value - (size - edgeBand), edgeBand))
        }
        return (0, 0)
    }
}
