import Foundation

/// What the core says about this installation.
struct CoreState: Decodable, Equatable, Sendable {
    var server = ""
    var organization = ""
    var enrolled = false
    var deviceID: UUID?
    var deviceName = ""
    var verificationCode = ""
    var signedIn = false
    var user: Person?
    var online = false
    var hosting = false
    /// This Mac may be reached while nobody is here to answer. Off unless turned on here.
    var unattended = false

    enum CodingKeys: String, CodingKey {
        case server, organization, enrolled, user, online, hosting, unattended
        case deviceID = "device_id", deviceName = "device_name", verificationCode = "verification_code", signedIn = "signed_in"
    }
}

struct Person: Decodable, Equatable, Sendable {
    var id: UUID
    var username: String
    var displayName: String?
    var email: String?
    var role: String

    var name: String { (displayName?.isEmpty == false ? displayName : nil) ?? username }
    var isAdmin: Bool { role == "owner" || role == "admin" }

    enum CodingKeys: String, CodingKey {
        case id, username, email, role
        case displayName = "display_name"
    }
}

struct Device: Decodable, Identifiable, Equatable, Sendable {
    var id: UUID
    var name: String
    var platform: String
    var status: String
    var osVersion: String?
    var verificationCode: String
    var capabilities: [String]
    /// Someone at that computer turned unattended access on there.
    var unattendedEnabled: Bool?

    enum CodingKeys: String, CodingKey {
        case id, name, platform, status, capabilities
        case osVersion = "os_version", verificationCode = "verification_code", unattendedEnabled = "unattended_enabled"
    }

    var isOnline: Bool { status == "ONLINE" }

    /// The status in words, never by colour alone.
    var statusText: String {
        switch status {
        case "ONLINE": "Online"
        case "BUSY": "In a session"
        case "NEEDS_PERMISSION": "Needs permission on that device"
        case "UPDATE_REQUIRED": "Needs an update"
        default: "Offline"
        }
    }

    var symbol: String {
        switch platform {
        case "macos": "desktopcomputer"
        case "windows": "pc"
        default: "display"
        }
    }
}

/// Someone asks to see this Mac. Nothing is shared until the person here answers.
struct SessionRequest: Identifiable, Equatable, Sendable {
    var id: UUID
    var userName: String
    var controllerName: String
    var capabilities: [String]
    var expiresAt: Date
}

struct SessionInfo: Identifiable, Equatable, Sendable {
    var id: UUID
    var role = ""
    var state = ""
    var peerDeviceID: UUID?
    var peerName = ""
    var verificationCode = ""
    var trust = ""
    var keyProtection = ""
    var capabilities: [String] = []
    var route = ""
    var reason = ""
    var width = 0
    var height = 0
    /// Nobody at the host approved this session; its own switch allowed it.
    var unattended = false
    /// What the last clipboard transfer did, in words. Never the text itself.
    var clipboardNote = ""

    var isHost: Bool { role == "host" }
    var canControl: Bool { capabilities.contains("control") }
    var canUseClipboard: Bool { capabilities.contains("clipboard") }

    /// The three states the product shows, in words.
    var trustText: String {
        switch (state, trust) {
        case ("connected", "verified"), ("reconnecting", "verified"): "Encrypted · Verified"
        case ("connected", _), ("reconnecting", _): "Encrypted · Not yet verified"
        default: "Not connected"
        }
    }

    var routeText: String {
        switch route {
        case "direct": "Direct connection"
        case "relay": "Through your server's relay"
        default: ""
        }
    }

    /// Why a session ended, for the person who was in it.
    var endText: String {
        switch reason {
        case "ended_here", "ended_by_controller", "ended_by_host", "ended", "app_closed": "The session ended."
        case "declined", "denied": "The request was declined."
        case "approval_timeout", "expired": "Nobody answered the request in time."
        case "peer_unverified": "Identity could not be verified. Connection stopped."
        case "unattended_refused": "That computer refused a connection that nobody there approved."
        case "permission_missing": "The remote computer needs permission to share its screen."
        case "connection_failed": "Could not establish a secure connection."
        case "connection_lost": "The connection was lost."
        case "lease_expired": "The connection to your server was lost, so the session was stopped."
        case "revoked", "device_revoked", "policy_changed", "access_removed": "Access was removed, so the session was stopped."
        case "max_duration": "The session reached its time limit."
        default: "The session ended (\(reason.replacingOccurrences(of: "_", with: " ")))."
        }
    }
}

struct CoreError: Identifiable, Equatable, Sendable {
    let id = UUID()
    var code: String
    var message: String
    var sessionID: UUID?
}

enum ClipboardNote {
    /// The core's `clipboard` event in words, for the side that sees it.
    static func text(direction: String, error: String, peer: String) -> String {
        let other = peer.isEmpty ? "the other computer" : peer
        switch error {
        case "":
            switch direction {
            case "sent": return "Your clipboard text is now on \(other)."
            case "received": return "The clipboard text of \(other) is now on this Mac."
            case "written": return "\(other) put text on this Mac's clipboard."
            case "read": return "\(other) took the text on this Mac's clipboard."
            default: return ""
            }
        case "not_allowed": return "This session may not use the clipboard."
        case "empty": return "This Mac's clipboard has no text."
        case "not_text": return "The clipboard of \(other) has no text."
        case "too_large": return "The text is too long. 64 KB is the most."
        case "busy": return "Wait a moment and try again."
        default: return "The clipboard text could not be passed."
        }
    }
}

enum Capability {
    static func label(_ name: String) -> String {
        switch name {
        case "view": "See the screen"
        case "control": "Use the mouse and keyboard"
        case "clipboard": "Share the clipboard"
        case "files": "Send and receive files"
        case "audio": "Hear the sound"
        case "restart": "Restart the computer"
        default: name
        }
    }
}
