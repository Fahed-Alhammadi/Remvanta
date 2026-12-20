import AppKit
import Observation

/// Everything the windows show. Lives on the main actor; the core's events arrive here.
@MainActor
@Observable
final class AppModel {
    static let shared = AppModel()

    private(set) var state = CoreState()
    private(set) var loaded = false
    private(set) var devices: [Device] = []
    private(set) var devicesLoaded = false
    private(set) var requests: [SessionRequest] = []
    private(set) var sessions: [UUID: SessionInfo] = [:]
    /// The last thing that went wrong, shown where the person is looking.
    var error: CoreError?
    /// The last error of each session, by session, for its window.
    var sessionErrors: [UUID: SessionError] = [:]
    /// True between "Sign in" and the browser coming back.
    private(set) var signingIn = false
    /// True while a one-click "Add this Mac" or a code is being checked.
    private(set) var enrolling = false
    /// Set when the server says only an admin can add a device without a code.
    private(set) var needsEnrollmentCode = false
    private(set) var coreFailed = false
    /// True once this Mac was added with the pasted line in this run of the app.
    private(set) var joined = false

    /// Called when a session this Mac controls gets its first state, to open its window.
    var onControllerSession: ((UUID) -> Void)?
    var onRequestsChanged: (() -> Void)?
    var onHostSessionsChanged: (() -> Void)?

    @ObservationIgnored private var engine: Engine?

    var hostSessions: [SessionInfo] { sessions.values.filter { $0.isHost && $0.state != "ended" }.sorted { $0.id.uuidString < $1.id.uuidString } }
    var otherDevices: [Device] { devices.filter { $0.id != state.deviceID } }

    func start() {
        guard engine == nil else { return }
        engine = Engine { event in
            // JSON objects are not Sendable; they are only read after the hop.
            nonisolated(unsafe) let event = event
            DispatchQueue.main.async { MainActor.assumeIsolated { AppModel.shared.handle(event) } }
        }
        coreFailed = engine == nil
    }

    func stop() {
        engine?.stop()
        engine = nil
    }

    // ---------------------------------------------------------------- commands

    func setServer(_ url: String) { engine?.send(["cmd": "set_server", "url": url]) }

    /// Adds this Mac with the one line the console shows. `joined` lets the window open on
    /// This Mac afterwards, where the permissions it still needs are.
    func join(line: String, unattended: Bool, name: String = "") {
        joined = true
        engine?.send(["cmd": "join", "line": line, "name": name, "unattended": unattended])
    }

    func signIn() {
        signingIn = true
        engine?.send(["cmd": "sign_in"])
    }

    func signOut() {
        devices = []
        devicesLoaded = false
        engine?.send(["cmd": "sign_out"])
    }

    func addThisMac(name: String) {
        enrolling = true
        engine?.send(["cmd": "add_this_device", "name": name])
    }

    func enroll(code: String, name: String) {
        enrolling = true
        engine?.send(["cmd": "enroll", "code": code, "name": name])
    }

    func forgetServer() {
        devices = []
        devicesLoaded = false
        engine?.send(["cmd": "forget_server"])
    }

    func removeThisMac() { engine?.send(["cmd": "unenroll"]) }

    func refreshDevices() {
        guard state.signedIn, state.enrolled else { return }
        engine?.send(["cmd": "devices"])
    }

    func connect(to device: Device, control: Bool, clipboard: Bool = false, files: Bool = false, audio: Bool = false, unattended: Bool = false) {
        let capabilities = ["view"] + (control ? ["control"] : []) + (clipboard ? ["clipboard"] : []) + (files ? ["files"] : []) + (audio ? ["audio"] : [])
        engine?.send(["cmd": "connect", "device_id": device.id.uuidString.lowercased(), "capabilities": capabilities, "unattended": unattended])
    }

    func sendFile(_ url: URL, in session: UUID) {
        engine?.send(["cmd": "file_send", "session_id": session.uuidString.lowercased(), "path": url.path])
    }

    func acceptFile(_ transfer: String, in session: UUID) {
        engine?.send(["cmd": "file_accept", "session_id": session.uuidString.lowercased(), "transfer_id": transfer])
    }

    /// Stops a transfer, or declines an offered file.
    func cancelFile(_ transfer: String, in session: UUID) {
        engine?.send(["cmd": "file_cancel", "session_id": session.uuidString.lowercased(), "transfer_id": transfer])
    }

    func forgetFinishedFiles(in session: UUID) {
        sessions[session]?.transfers.removeAll { !$0.isOpen }
        sessions[session]?.fileNote = ""
    }

    /// Controller: stop or resume playing the other computer's sound on this Mac.
    func setMuted(_ session: UUID, muted: Bool) {
        engine?.send(["cmd": "audio_mute", "session_id": session.uuidString.lowercased(), "muted": muted])
        if var info = sessions[session] {
            info.muted = muted
            sessions[session] = info
        }
    }

    /// Controller: watch another screen of the other computer.
    func selectDisplay(_ session: UUID, id: String) {
        engine?.send(["cmd": "display_select", "session_id": session.uuidString.lowercased(), "display_id": id])
    }

    /// Clipboard text moves only when the person chooses one of these.
    func clipboardSend(_ session: UUID) { engine?.send(["cmd": "clipboard_send", "session_id": session.uuidString.lowercased()]) }
    func clipboardFetch(_ session: UUID) { engine?.send(["cmd": "clipboard_fetch", "session_id": session.uuidString.lowercased()]) }

    func decide(_ request: SessionRequest, approve: Bool, capabilities: [String]) {
        engine?.send(["cmd": "decide", "session_id": request.id.uuidString.lowercased(), "approve": approve, "capabilities": capabilities])
        requests.removeAll { $0.id == request.id }
        onRequestsChanged?()
    }

    func end(_ session: UUID) { engine?.send(["cmd": "end", "session_id": session.uuidString.lowercased()]) }

    func endAllHostSessions() { hostSessions.forEach { end($0.id) } }

    func verify(_ device: UUID) { engine?.send(["cmd": "verify_peer", "device_id": device.uuidString.lowercased()]) }

    func setHosting(_ enabled: Bool) { engine?.send(["cmd": "set_hosting", "enabled": enabled]) }

    func setUnattended(_ enabled: Bool) { engine?.send(["cmd": "set_unattended", "enabled": enabled]) }

    func input(_ session: UUID, _ event: [String: Any]) {
        engine?.send(["cmd": "input", "session_id": session.uuidString.lowercased(), "input": event])
    }

    func forget(_ session: UUID) {
        sessions.removeValue(forKey: session)
        sessionErrors.removeValue(forKey: session)
    }

    // ---------------------------------------------------------------- events

    private func decode<T: Decodable>(_ type: T.Type, _ object: Any) -> T? {
        guard let data = try? JSONSerialization.data(withJSONObject: object) else { return nil }
        return try? JSONDecoder().decode(type, from: data)
    }

    private func handle(_ event: [String: Any]) {
        switch event["event"] as? String {
        case "state":
            guard let new = decode(CoreState.self, event) else { return }
            let wasReady = state.signedIn && state.enrolled && state.online
            if new.enrolled { enrolling = false; needsEnrollmentCode = false }
            if new.signedIn && new.user != nil { signingIn = false }
            state = new
            loaded = true
            LoginItem.apply(enrolled: new.enrolled)
            if !wasReady && new.signedIn && new.enrolled && new.online { refreshDevices() }
        case "sign_in_url":
            if let text = event["url"] as? String, let url = URL(string: text) { NSWorkspace.shared.open(url) }
        case "devices":
            devices = (decode([Device].self, event["items"] ?? []) ?? []).sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
            devicesLoaded = true
        case "session_requested":
            guard let id = (event["session_id"] as? String).flatMap(UUID.init(uuidString:)) else { return }
            let expires = (event["expires_at"] as? String).flatMap { ISO8601DateFormatter().date(from: $0) } ?? Date().addingTimeInterval(60)
            requests.removeAll { $0.id == id }
            requests.append(SessionRequest(id: id, userName: event["user_name"] as? String ?? "", controllerName: event["controller_name"] as? String ?? "",
                                           fromBrowser: event["controller_platform"] as? String == "browser",
                                           capabilities: event["capabilities"] as? [String] ?? [], expiresAt: expires))
            onRequestsChanged?()
        case "session":
            guard let id = (event["session_id"] as? String).flatMap(UUID.init(uuidString:)) else { return }
            let known = sessions[id]
            var info = known ?? SessionInfo(id: id)
            // An "ended" event for a session that never got as far as roles has empty fields.
            if let role = event["role"] as? String, !role.isEmpty { info.role = role }
            info.state = event["state"] as? String ?? info.state
            if let peer = (event["peer_device_id"] as? String).flatMap(UUID.init(uuidString:)) { info.peerDeviceID = peer }
            if let name = event["peer_name"] as? String, !name.isEmpty { info.peerName = name }
            if let code = event["verification_code"] as? String, !code.isEmpty { info.verificationCode = code }
            if let trust = event["trust"] as? String, !trust.isEmpty { info.trust = trust }
            if let protection = event["key_protection"] as? String, !protection.isEmpty { info.keyProtection = protection }
            if let capabilities = event["capabilities"] as? [String], !capabilities.isEmpty { info.capabilities = capabilities }
            info.route = event["route"] as? String ?? info.route
            let reason = event["reason"] as? String ?? ""
            // The first specific reason stays: a later, plainer word for the same end must not hide it.
            info.reason = known?.state == "ended" ? SessionInfo.keptReason(known: info.reason, new: reason) : reason
            info.unattended = event["unattended"] as? Bool ?? info.unattended
            if let width = event["width"] as? Int, width > 0 { info.width = width; info.height = event["height"] as? Int ?? 0 }
            let wasHost = known?.isHost == true
            if info.state == "ended" {
                // Only an error that came with the end explains it. An older one does not.
                if let last = sessionErrors[id], info.isHost || Date().timeIntervalSince(last.at) > 15 { sessionErrors.removeValue(forKey: id) }
                requests.removeAll { $0.id == id }
                onRequestsChanged?()
                // A host has no window for the session: nothing is left to show.
                if info.isHost || info.role.isEmpty && known == nil { sessions.removeValue(forKey: id) } else { sessions[id] = info }
            } else {
                sessions[id] = info
            }
            if known == nil && info.role == "controller" && info.state != "ended" { onControllerSession?(id) }
            if info.isHost || wasHost { onHostSessionsChanged?() }
        case "file":
            guard let id = (event["session_id"] as? String).flatMap(UUID.init(uuidString:)), var info = sessions[id] else { return }
            let transferID = event["transfer_id"] as? String ?? ""
            let state = event["state"] as? String ?? ""
            let name = event["name"] as? String ?? ""
            if transferID.isEmpty {
                // It could not even be offered.
                info.fileNote = "\(name.isEmpty ? "The file" : name): \(FileTransfer.errorText(event["error"] as? String ?? ""))"
            } else {
                var transfer = info.transfers.first { $0.id == transferID } ?? FileTransfer(id: transferID)
                let before = transfer.state
                transfer.receiving = event["direction"] as? String == "receiving"
                transfer.name = name
                transfer.size = (event["size"] as? NSNumber)?.int64Value ?? 0
                transfer.done = (event["done"] as? NSNumber)?.int64Value ?? 0
                transfer.state = state
                transfer.error = event["error"] as? String ?? ""
                transfer.path = event["path"] as? String ?? ""
                if let index = info.transfers.firstIndex(where: { $0.id == transferID }) { info.transfers[index] = transfer } else { info.transfers.append(transfer) }
                info.fileNote = ""
                if before != state && state != "active" {
                    NSAccessibility.post(element: NSApp as Any, notification: .announcementRequested,
                                         userInfo: [.announcement: "\(name): \(transfer.statusText)", .priority: NSAccessibilityPriorityLevel.medium.rawValue])
                }
            }
            sessions[id] = info
            if info.isHost { onHostSessionsChanged?() }
        case "displays":
            guard let id = (event["session_id"] as? String).flatMap(UUID.init(uuidString:)), var info = sessions[id] else { return }
            let list = event["displays"] as? [[String: Any]] ?? []
            info.displays = list.enumerated().compactMap { place, item in
                (item["id"] as? String).map { RemoteDisplay(id: $0, name: item["name"] as? String ?? "", place: place + 1) }
            }
            let before = info.currentDisplay
            info.currentDisplay = event["current"] as? String ?? ""
            sessions[id] = info
            if !before.isEmpty, before != info.currentDisplay, let shown = info.displays.first(where: { $0.id == info.currentDisplay }) {
                NSAccessibility.post(element: NSApp as Any, notification: .announcementRequested,
                                     userInfo: [.announcement: "Now showing \(shown.label)", .priority: NSAccessibilityPriorityLevel.medium.rawValue])
            }
        case "clipboard":
            guard let id = (event["session_id"] as? String).flatMap(UUID.init(uuidString:)), var info = sessions[id] else { return }
            info.clipboardNote = ClipboardNote.text(direction: event["direction"] as? String ?? "", error: event["error"] as? String ?? "", peer: info.peerName)
            sessions[id] = info
            NSAccessibility.post(element: NSApp as Any, notification: .announcementRequested,
                                 userInfo: [.announcement: info.clipboardNote, .priority: NSAccessibilityPriorityLevel.medium.rawValue])
            if info.isHost { onHostSessionsChanged?() }
        case "error":
            let code = event["code"] as? String ?? "ERROR"
            signingIn = false
            if enrolling {
                enrolling = false
                // Only an owner or admin may add a device without a code.
                if code == "FORBIDDEN" || code == "ACCESS_DENIED" { needsEnrollmentCode = true; return }
            }
            if code == "SIGNED_OUT" { return }
            let new = CoreError(code: code, message: event["message"] as? String ?? "Something went wrong.",
                                sessionID: (event["session_id"] as? String).flatMap(UUID.init(uuidString:)))
            error = new
            // An error that belongs to a session is shown in that session's window.
            if let id = new.sessionID { sessionErrors[id] = SessionError(message: new.message, at: Date()) }
        default:
            break
        }
    }
}
