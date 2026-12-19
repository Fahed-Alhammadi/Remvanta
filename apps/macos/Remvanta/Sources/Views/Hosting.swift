import AppKit
import Combine
import SwiftUI

/// The question a person at this Mac answers before anything is shared.
struct ConsentView: View {
    let model: AppModel
    let request: SessionRequest
    @State private var allowControl = false
    @State private var allowClipboard = false
    @State private var allowFiles = false
    @State private var allowAudio = false
    @State private var now = Date()
    @AccessibilityFocusState private var focusOnTitle: Bool
    private let tick = Timer.publish(every: 1, on: .main, in: .common).autoconnect()

    private var asksControl: Bool { request.capabilities.contains("control") }
    private var asksClipboard: Bool { request.capabilities.contains("clipboard") }
    private var asksFiles: Bool { request.capabilities.contains("files") }
    private var asksAudio: Bool { request.capabilities.contains("audio") }
    private var allowed: [String] {
        ["view"] + (allowControl ? ["control"] : []) + (allowClipboard ? ["clipboard"] : []) + (allowFiles ? ["files"] : []) + (allowAudio ? ["audio"] : [])
    }
    private var secondsLeft: Int { max(0, Int(request.expiresAt.timeIntervalSince(now).rounded(.up))) }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack(alignment: .top, spacing: 14) {
                Image("Mark").resizable().frame(width: 44, height: 44).accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 4) {
                    Text("\(request.userName) wants to see this Mac")
                        .font(.title3.weight(.semibold)).fixedSize(horizontal: false, vertical: true)
                        .accessibilityFocused($focusOnTitle).accessibilityAddTraits(.isHeader)
                    Text(request.fromBrowser ? "From a web browser, “\(request.controllerName)”. A browser can only watch."
                         : "From the device “\(request.controllerName)”").foregroundStyle(.secondary)
                }
            }
            VStack(alignment: .leading, spacing: 8) {
                Label("They will see everything on this Mac's screen.", systemImage: "eye")
                if asksControl {
                    Toggle(isOn: $allowControl) {
                        Text("Also let them use the mouse and keyboard")
                        Text("Leave this off to let them watch only.").font(.callout).foregroundStyle(.secondary)
                    }
                    .toggleStyle(.checkbox)
                }
                if asksClipboard {
                    Toggle(isOn: $allowClipboard) {
                        Text("Also let them use the clipboard")
                        Text("They can put text on this Mac's clipboard and take the text that is on it, each time they choose to.").font(.callout).foregroundStyle(.secondary)
                    }
                    .toggleStyle(.checkbox)
                }
                if asksFiles {
                    Toggle(isOn: $allowFiles) {
                        Text("Also let them send files to this Mac")
                        Text("Files go to the Remvanta folder in Downloads and never replace a file. They cannot take files from this Mac; you can send them one from the banner.")
                            .font(.callout).foregroundStyle(.secondary)
                    }
                    .toggleStyle(.checkbox)
                }
                if asksAudio {
                    Toggle(isOn: $allowAudio) {
                        Text("Also let them hear this Mac's sound")
                        Text("They hear what this Mac plays, for as long as the session lasts. The microphone is not used. macOS may ask you to allow recording of system audio.")
                            .font(.callout).foregroundStyle(.secondary)
                    }
                    .toggleStyle(.checkbox)
                }
            }
            Text("A banner stays on screen while they are connected, and you can stop at any time.")
                .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            HStack {
                Text(secondsLeft > 0 ? "This request ends in \(secondsLeft) s" : "This request has ended")
                    .font(.callout).foregroundStyle(.secondary).monospacedDigit()
                Spacer()
                // Declining is the default: Return and Escape both decline.
                Button("Decline") { model.decide(request, approve: false, capabilities: []) }.keyboardShortcut(.defaultAction)
                Button("Allow") { model.decide(request, approve: true, capabilities: allowed) }
                    .disabled(secondsLeft == 0)
            }
        }
        .padding(22)
        .frame(width: 460)
        .onReceive(tick) { now = $0 }
        .onAppear { focusOnTitle = true }
        .onExitCommand { model.decide(request, approve: false, capabilities: []) }
    }
}

/// The system's file chooser. The person picks each file that leaves this Mac.
@MainActor
enum FilePicker {
    static func send(in session: UUID, model: AppModel) {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        panel.prompt = "Send"
        panel.message = "Choose a file to send. 1 GB is the most."
        NSApp.activate(ignoringOtherApps: true)
        guard panel.runModal() == .OK, let url = panel.url else { return }
        model.sendFile(url, in: session)
    }
}

/// Shown the whole time someone is connected to this Mac. It cannot be hidden.
struct HostBanner: View {
    let model: AppModel

    var body: some View {
        let sessions = model.hostSessions
        HStack(spacing: 12) {
            Image(systemName: "dot.radiowaves.left.and.right").font(.title3).foregroundStyle(.red).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 1) {
                Text(title(sessions)).font(.callout.weight(.semibold))
                Text(detail(sessions)).font(.caption).foregroundStyle(.secondary)
            }
            if let first = sessions.first, first.state == "connected", first.canPassFiles {
                Button("Send File…") { FilePicker.send(in: first.id, model: model) }
                    .help("Offer a file to the person who is connected. They choose whether to take it.")
            }
            Button("Stop") { model.endAllHostSessions() }
                .buttonStyle(.borderedProminent).tint(.red)
                .accessibilityLabel("Stop sharing this Mac")
        }
        .padding(.horizontal, 14).padding(.vertical, 9)
        .background(.regularMaterial, in: Capsule())
        .overlay(Capsule().strokeBorder(.red.opacity(0.6), lineWidth: 1))
        .padding(6)
        .fixedSize()
    }

    private func title(_ sessions: [SessionInfo]) -> String {
        guard let first = sessions.first else { return "" }
        let name = first.peerName.isEmpty ? "Someone" : first.peerName
        switch first.state {
        case "connected": return first.canControl ? "\(name) is controlling this Mac" : "\(name) is viewing this Mac"
        case "reconnecting": return "\(name) is reconnecting"
        default: return "\(name) is connecting"
        }
    }

    private func detail(_ sessions: [SessionInfo]) -> String {
        guard let first = sessions.first else { return "" }
        if !first.fileNote.isEmpty { return first.fileNote }
        if let file = first.transfers.last { return "\(file.name): \(file.receiving && file.state == "done" ? "saved in the Remvanta folder in Downloads" : file.statusText)" }
        if !first.clipboardNote.isEmpty { return first.clipboardNote }
        return [first.unattended ? "Unattended: nobody here was asked" : "", first.trustText, first.routeText, first.canUseClipboard ? "Clipboard allowed" : "",
                first.canPassFiles ? "Files allowed" : "", first.canHear ? "They hear this Mac's sound" : ""]
            .filter { !$0.isEmpty }.joined(separator: ", ")
    }
}

/// Owns the two things that appear on a Mac that is being asked or shared: the question
/// and the banner.
@MainActor
final class HostingPresenter {
    static let shared = HostingPresenter()
    private var consent: NSPanel?
    private var shownRequest: UUID?
    private var banner: NSPanel?

    func requestsChanged() {
        let model = AppModel.shared
        guard let request = model.requests.first else {
            consent?.close()
            consent = nil
            shownRequest = nil
            return
        }
        if shownRequest == request.id { return }
        consent?.close()
        let panel = NSPanel(contentRect: .zero, styleMask: [.titled, .fullSizeContentView], backing: .buffered, defer: false)
        panel.title = "Connection request"
        panel.titleVisibility = .hidden
        panel.titlebarAppearsTransparent = true
        panel.isFloatingPanel = true
        panel.level = .modalPanel
        panel.hidesOnDeactivate = false
        panel.isReleasedWhenClosed = false
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
        panel.contentViewController = NSHostingController(rootView: ConsentView(model: model, request: request))
        panel.center()
        consent = panel
        shownRequest = request.id
        NSApp.activate()
        panel.makeKeyAndOrderFront(nil)
        NSApp.requestUserAttention(.criticalRequest)
        NSSound(named: "Glass")?.play()
    }

    func hostSessionsChanged() {
        let model = AppModel.shared
        if model.hostSessions.isEmpty {
            banner?.close()
            banner = nil
            return
        }
        if banner == nil {
            let panel = NSPanel(contentRect: .zero, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
            panel.isFloatingPanel = true
            panel.level = .statusBar
            panel.backgroundColor = .clear
            panel.isOpaque = false
            panel.hasShadow = true
            panel.hidesOnDeactivate = false
            panel.isReleasedWhenClosed = false
            panel.isMovableByWindowBackground = true
            panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary]
            panel.setAccessibilityLabel("Remvanta sharing banner")
            panel.contentViewController = NSHostingController(rootView: HostBanner(model: model))
            banner = panel
        }
        guard let banner, let screen = NSScreen.main else { return }
        banner.layoutIfNeeded()
        let size = banner.contentViewController?.view.fittingSize ?? banner.frame.size
        let area = screen.visibleFrame
        banner.setFrame(NSRect(x: area.midX - size.width / 2, y: area.maxY - size.height - 8, width: size.width, height: size.height), display: true)
        banner.orderFrontRegardless()
    }
}
