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
        .safeAreaInset(edge: .bottom, spacing: 0) {
            if let session, !session.transfers.isEmpty || !session.fileNote.isEmpty { FileStrip(model: model, session: session) }
        }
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
                if let session, session.state == "connected", session.displays.count > 1 {
                    Menu("Screen") {
                        Picker("Screen", selection: Binding(get: { session.currentDisplay }, set: { model.selectDisplay(sessionID, id: $0) })) {
                            ForEach(session.displays) { display in Text(display.label).tag(display.id) }
                        }
                        .pickerStyle(.inline)
                        .labelsHidden()
                    }
                    .help("The other computer has more than one screen. Choose the one to show.")
                }
                if let session, session.state == "connected", session.canHear {
                    Toggle(isOn: Binding(get: { !session.muted }, set: { model.setMuted(sessionID, muted: !$0) })) {
                        Label(session.muted ? "Sound Off" : "Sound On", systemImage: session.muted ? "speaker.slash" : "speaker.wave.2")
                    }
                    .help(session.muted ? "Play the other computer's sound on this Mac" : "Stop playing the other computer's sound on this Mac")
                }
                if let session, session.state == "connected", session.canUseClipboard {
                    Menu("Clipboard") {
                        Button("Send This Mac's Clipboard Text") { model.clipboardSend(sessionID) }
                        Button("Get the Clipboard Text of \(session.peerName.isEmpty ? "the Other Computer" : session.peerName)") { model.clipboardFetch(sessionID) }
                    }
                    .help("Text moves only when you choose it here. At most 64 KB, text only.")
                }
                if let session, session.state == "connected", session.canPassFiles {
                    Button("Send File…") { FilePicker.send(in: sessionID, model: model) }
                        .help("Send a file to the other computer. It is saved in its Remvanta folder in Downloads.")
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
            let failed = !session.endedPlainly
            Image(systemName: failed ? "exclamationmark.triangle.fill" : "checkmark.circle")
                .font(.system(size: 34)).foregroundStyle(failed ? Color.orange : Color.white.opacity(0.8)).accessibilityHidden(true)
            Text(session.endText).font(.title3.weight(.semibold)).foregroundStyle(.white).multilineTextAlignment(.center).frame(maxWidth: 420)
            if session.reason == "peer_unverified" {
                Text("The other device did not prove it is the one your server enrolled, or its key changed since you last connected. Nothing was shared.")
                    .foregroundStyle(.white.opacity(0.75)).multilineTextAlignment(.center).frame(maxWidth: 420)
            }
            if failed, let detail = model.sessionErrors[session.id]?.message, detail != session.endText, session.reason != "peer_unverified" {
                Text(detail).foregroundStyle(.white.opacity(0.75)).multilineTextAlignment(.center).frame(maxWidth: 420)
            }
            Button("Close", action: close).keyboardShortcut(.defaultAction).controlSize(.large)
        }
        .padding(30)
    }
}

/// The files of this session, under the remote screen.
private struct FileStrip: View {
    let model: AppModel
    let session: SessionInfo

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            if !session.fileNote.isEmpty {
                Label(session.fileNote, systemImage: "exclamationmark.triangle").font(.callout)
            }
            ForEach(session.transfers) { file in
                HStack(spacing: 10) {
                    Image(systemName: file.receiving ? "arrow.down.doc" : "arrow.up.doc").foregroundStyle(.secondary).accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(file.name).lineLimit(1).truncationMode(.middle)
                        Text(file.state == "offered" && file.receiving ? "\(session.peerName) wants to send you this file (\(file.sizeText))" : file.statusText)
                            .font(.caption).foregroundStyle(.secondary)
                    }
                    if file.state == "active" && file.size > 0 {
                        ProgressView(value: Double(file.done), total: Double(file.size)).frame(width: 120)
                            .accessibilityLabel("Progress of \(file.name)")
                    }
                    Spacer()
                    if file.state == "offered" && file.receiving {
                        Button("Decline") { model.cancelFile(file.id, in: session.id) }
                        Button("Save") { model.acceptFile(file.id, in: session.id) }
                    } else if file.isOpen {
                        Button("Cancel") { model.cancelFile(file.id, in: session.id) }
                    } else if file.state == "done" && file.receiving && !file.path.isEmpty {
                        Button("Show in Finder") { NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: file.path)]) }
                    }
                }
                .accessibilityElement(children: .contain)
            }
            if session.transfers.contains(where: { !$0.isOpen }) || !session.fileNote.isEmpty {
                Button("Clear Finished") { model.forgetFinishedFiles(in: session.id) }.buttonStyle(.link).font(.callout)
            }
        }
        .padding(.horizontal, 14).padding(.vertical, 10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(.bar)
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
