import AppKit
import SwiftUI

/// The window of a session this Mac controls.
struct SessionView: View {
    let model: AppModel
    let sessionID: UUID
    let close: () -> Void
    @State private var comparing = false

    private var session: SessionInfo? { model.sessions[sessionID] }

    var body: some View {
        ZStack {
            Color.black
            if let session {
                switch session.state {
                case "connected", "reconnecting":
                    RemoteScreen(session: sessionID, controls: session.canControl && session.state == "connected")
                    if session.state == "reconnecting" { notice("Reconnecting…", detail: "The connection was interrupted. Remvanta is trying again.", busy: true) }
                case "ended":
                    ended(session)
                case "requested":
                    notice("Waiting for approval", detail: "The person at \(session.peerName.isEmpty ? "the other computer" : session.peerName) has been asked.", busy: true)
                default:
                    notice("Connecting securely…", detail: "Checking the other device's identity before anything is shared.", busy: true)
                }
            } else {
                notice("Starting…", detail: "", busy: true)
            }
        }
        .frame(minWidth: 640, minHeight: 400)
        .toolbar {
            ToolbarItem(placement: .navigation) {
                if let session, session.state == "connected" || session.state == "reconnecting" {
                    HStack(spacing: 10) {
                        Label(session.trustText, systemImage: session.trust == "verified" ? "lock.shield.fill" : "lock.fill")
                            .labelStyle(.titleAndIcon)
                            .foregroundStyle(session.trust == "verified" ? Color.green : Color.primary)
                        if !session.routeText.isEmpty { Text(session.routeText).foregroundStyle(.secondary) }
                        Text(session.canControl ? "View and control" : "View only").foregroundStyle(.secondary)
                        if !session.clipboardNote.isEmpty { Text(session.clipboardNote).foregroundStyle(.secondary) }
                    }
                    .font(.callout)
                    .accessibilityElement(children: .combine)
                }
            }
            ToolbarItemGroup(placement: .primaryAction) {
                if let session, session.state == "connected", session.trust != "verified" {
                    Button("Compare Codes…") { comparing = true }.help("Check that nobody is between the two computers")
                }
                if let session, session.state == "connected", session.canUseClipboard {
                    Menu("Clipboard") {
                        Button("Send This Mac's Clipboard Text") { model.clipboardSend(sessionID) }
                        Button("Get the Clipboard Text of \(session.peerName.isEmpty ? "the Other Computer" : session.peerName)") { model.clipboardFetch(sessionID) }
                    }
                    .help("Text moves only when you choose it here. At most 64 KB, text only.")
                }
                if let session, session.state != "ended" {
                    Button("End Session") { model.end(sessionID) }.help("Stop this session")
                }
            }
        }
        .sheet(isPresented: $comparing) {
            if let session { CompareCodes(model: model, session: session) }
        }
    }

    private func notice(_ title: String, detail: String, busy: Bool) -> some View {
        VStack(spacing: 12) {
            if busy { ProgressView().controlSize(.large).tint(.white) }
            Text(title).font(.title3.weight(.semibold)).foregroundStyle(.white)
            if !detail.isEmpty { Text(detail).foregroundStyle(.white.opacity(0.75)).multilineTextAlignment(.center).frame(maxWidth: 380) }
        }
        .padding(28)
        .background(.black.opacity(0.6), in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        .accessibilityElement(children: .combine)
    }

    private func ended(_ session: SessionInfo) -> some View {
        VStack(spacing: 14) {
            let failed = ["peer_unverified", "connection_failed", "permission_missing", "lease_expired"].contains(session.reason)
            Image(systemName: failed ? "exclamationmark.triangle.fill" : "checkmark.circle")
                .font(.system(size: 34)).foregroundStyle(failed ? Color.orange : Color.white.opacity(0.8)).accessibilityHidden(true)
            Text(session.endText).font(.title3.weight(.semibold)).foregroundStyle(.white).multilineTextAlignment(.center).frame(maxWidth: 420)
            if session.reason == "peer_unverified" {
                Text("The other device did not prove it is the one your server enrolled, or its key changed since you last connected. Nothing was shared.")
                    .foregroundStyle(.white.opacity(0.75)).multilineTextAlignment(.center).frame(maxWidth: 420)
            }
            Button("Close", action: close).keyboardShortcut(.defaultAction).controlSize(.large)
        }
        .padding(30)
    }
}

/// Two people read the same code to each other. If it matches, this Mac remembers it.
private struct CompareCodes: View {
    let model: AppModel
    let session: SessionInfo
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Compare codes with \(session.peerName)").font(.title3.weight(.semibold))
            Text("Ask the person at \(session.peerName) to open Remvanta, choose This Mac, and read out the verification code. It should be exactly this:")
                .fixedSize(horizontal: false, vertical: true)
            Text(session.verificationCode)
                .font(.system(.title2, design: .monospaced).weight(.semibold))
                .textSelection(.enabled)
                .frame(maxWidth: .infinity).padding(.vertical, 14)
                .background(.quaternary, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                .accessibilityLabel("Verification code \(session.verificationCode.map(String.init).joined(separator: " "))")
            Text("The connection is already encrypted. Comparing the code proves that the encryption ends at \(session.peerName) and nowhere else. You only need to do it once for each device.")
                .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            if session.keyProtection == "software" {
                Text("\(session.peerName) keeps its device key in a file that only its user account can read, not in secure hardware.")
                    .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
            HStack {
                Button("They Do Not Match", role: .destructive) {
                    model.end(session.id)
                    dismiss()
                }
                .help("Ends the session")
                Spacer()
                Button("Not Now", role: .cancel) { dismiss() }.keyboardShortcut(.cancelAction)
                Button("The Codes Match") {
                    if let peer = session.peerDeviceID { model.verify(peer) }
                    dismiss()
                }
                .buttonStyle(.borderedProminent)
            }
        }
        .padding(22)
        .frame(width: 480)
    }
}

/// Opens one window for each session this Mac controls, and ends the session when its
/// window is closed.
@MainActor
final class SessionWindows: NSObject, NSWindowDelegate {
    static let shared = SessionWindows()
    private var windows: [UUID: NSWindow] = [:]

    func open(_ session: UUID) {
        if let window = windows[session] {
            window.makeKeyAndOrderFront(nil)
            return
        }
        let model = AppModel.shared
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1100, height: 720),
                              styleMask: [.titled, .closable, .miniaturizable, .resizable, .unifiedTitleAndToolbar], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        // A session never comes back by itself after the app was closed.
        window.isRestorable = false
        window.title = model.sessions[session]?.peerName ?? "Session"
        window.identifier = NSUserInterfaceItemIdentifier(session.uuidString)
        window.contentViewController = NSHostingController(rootView: SessionView(model: model, sessionID: session) { [weak window] in window?.close() })
        window.setContentSize(NSSize(width: 1100, height: 720))
        window.toolbarStyle = .unified
        window.delegate = self
        window.center()
        windows[session] = window
        window.makeKeyAndOrderFront(nil)
        NSApp.activate()
    }

    func rename(_ session: UUID, to name: String) {
        if !name.isEmpty { windows[session]?.title = name }
    }

    func windowWillClose(_ notification: Notification) {
        guard let window = notification.object as? NSWindow, let id = window.identifier.flatMap({ UUID(uuidString: $0.rawValue) }) else { return }
        let model = AppModel.shared
        if let session = model.sessions[id], session.state != "ended" { model.end(id) }
        model.forget(id)
        windows.removeValue(forKey: id)
        if model.error?.sessionID == id { model.error = nil }
    }
}
