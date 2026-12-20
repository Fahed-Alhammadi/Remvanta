import Combine
import SwiftUI

enum Pane: String, Hashable, CaseIterable {
    case devices, thisMac, settings

    var title: String {
        switch self {
        case .devices: "Devices"
        case .thisMac: "This Mac"
        case .settings: "Settings"
        }
    }

    var symbol: String {
        switch self {
        case .devices: "rectangle.on.rectangle"
        case .thisMac: "desktopcomputer"
        case .settings: "gearshape"
        }
    }
}

struct MainWindow: View {
    @Bindable var model: AppModel
    @State private var pane: Pane? = .devices

    var body: some View {
        Group {
            if model.coreFailed {
                ContentUnavailableView("Remvanta could not start", systemImage: "exclamationmark.triangle",
                                       description: Text("A part of the app is missing or does not match this version. Install Remvanta again."))
            } else if !model.loaded {
                ProgressView().controlSize(.large)
            } else if model.state.server.isEmpty {
                ServerSetup(model: model)
            } else {
                NavigationSplitView {
                    List(Pane.allCases, id: \.self, selection: $pane) { item in
                        Label(item.title, systemImage: item.symbol)
                    }
                    .navigationSplitViewColumnWidth(min: 170, ideal: 190, max: 240)
                    .safeAreaInset(edge: .bottom) { ConnectionFooter(model: model) }
                } detail: {
                    switch pane ?? .devices {
                    case .devices: DevicesPane(model: model, pane: $pane)
                    case .thisMac: ThisMacPane(model: model)
                    case .settings: SettingsPane(model: model)
                    }
                }
            }
        }
        .frame(minWidth: 760, minHeight: 480)
        // Just added with the pasted line: show This Mac, where the permissions it needs are.
        .onChange(of: model.state.enrolled) { if model.joined && model.state.enrolled { pane = .thisMac } }
        #if DEBUG
        .onAppear { if let start = ProcessInfo.processInfo.environment["REMVANTA_OPEN_PANE"].flatMap(Pane.init(rawValue:)) { pane = start } }
        #endif
    }
}

/// Says, at the bottom of the sidebar, which server this is and whether it is reachable.
private struct ConnectionFooter: View {
    let model: AppModel

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(model.state.organization.isEmpty ? "Remvanta" : model.state.organization).font(.callout.weight(.medium)).lineLimit(1)
            if model.state.enrolled {
                StatusLabel(text: model.state.online ? "Connected to your server" : "Server not reachable", kind: model.state.online ? .good : .bad)
                    .font(.caption)
            } else {
                Text(URL(string: model.state.server)?.host() ?? model.state.server).font(.caption).foregroundStyle(.secondary).lineLimit(1)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
    }
}

/// First run: add this Mac with the one line from the console, or only name the server.
struct ServerSetup: View {
    @Bindable var model: AppModel
    @State private var text = ""
    @State private var unattended = true
    @State private var checking = false
    @FocusState private var focused: Bool

    /// The line from the console has the server's address, a # and a one-time code.
    private var isLine: Bool { text.contains("#") }

    var body: some View {
        VStack(spacing: 18) {
            Image("Mark").resizable().frame(width: 72, height: 72).accessibilityHidden(true)
            VStack(spacing: 6) {
                Text("Add this Mac to Remvanta").font(.title2.weight(.semibold))
                Text("In your Remvanta console choose Add a computer, copy the line it shows and paste it here.")
                    .foregroundStyle(.secondary).multilineTextAlignment(.center).frame(maxWidth: 440)
            }
            VStack(alignment: .leading, spacing: 8) {
                Text("Line from the console").font(.callout.weight(.medium))
                TextField("https://remote.example.com#ABCD-EFGH-2345-QRST-UVWX", text: $text)
                    .textFieldStyle(.roundedBorder).focused($focused).onSubmit(submit)
                    .autocorrectionDisabled()
                    .accessibilityLabel("Line from the console")
                Toggle("People in this Mac's group can connect when nobody is here", isOn: $unattended)
                    .disabled(!isLine && !text.isEmpty)
                Text("You can change this later under This Mac. To only use other computers from this Mac, type just the server's address.")
                    .font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
            .frame(maxWidth: 440)
            ErrorBanner(model: model).frame(maxWidth: 440)
            Button(action: submit) {
                if checking { ProgressView().controlSize(.small) } else { Text(isLine || text.isEmpty ? "Add this Mac" : "Continue") }
            }
            .buttonStyle(.borderedProminent).controlSize(.large).keyboardShortcut(.defaultAction)
            .disabled(text.trimmingCharacters(in: .whitespaces).isEmpty || checking)
        }
        .padding(40)
        .onAppear { focused = true }
        .onChange(of: model.error) { checking = false }
    }

    private func submit() {
        var entered = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !entered.isEmpty else { return }
        model.error = nil
        checking = true
        if isLine {
            model.join(line: entered, unattended: unattended)
        } else {
            if !entered.contains("://") { entered = "https://" + entered }
            model.setServer(entered)
        }
    }
}

// ------------------------------------------------------------------ devices

struct DevicesPane: View {
    @Bindable var model: AppModel
    @Binding var pane: Pane?
    @State private var chosen: Device?
    private let refresh = Timer.publish(every: 10, on: .main, in: .common).autoconnect()

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ErrorBanner(model: model).padding([.horizontal, .top], 16)
            content
        }
        .navigationTitle("Devices")
        .toolbar {
            ToolbarItem {
                Button { model.refreshDevices() } label: { Label("Refresh", systemImage: "arrow.clockwise") }
                    .disabled(!(model.state.signedIn && model.state.enrolled))
                    .help("Refresh the list")
            }
        }
        .onAppear { model.refreshDevices() }
        .onReceive(refresh) { _ in model.refreshDevices() }
        .sheet(item: $chosen) { device in ConnectSheet(model: model, device: device) }
    }

    @ViewBuilder private var content: some View {
        if !model.state.signedIn {
            ContentUnavailableView {
                Label("Sign in to see your devices", systemImage: "person.crop.circle")
            } description: {
                Text("Sign-in happens in your browser, on your server's own page.")
            } actions: {
                Button(model.signingIn ? "Waiting for your browser…" : "Sign in") { model.signIn() }
                    .buttonStyle(.borderedProminent).disabled(model.signingIn)
                if model.signingIn { Button("Open the page again") { model.signIn() }.buttonStyle(.link) }
            }
        } else if !model.state.enrolled {
            ContentUnavailableView {
                Label("Add this Mac first", systemImage: "desktopcomputer")
            } description: {
                Text("Sessions start from an enrolled app, so your server knows which computer is asking.")
            } actions: {
                Button("Add this Mac") { pane = .thisMac }.buttonStyle(.borderedProminent)
            }
        } else if !model.devicesLoaded {
            ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
        } else if model.otherDevices.isEmpty {
            ContentUnavailableView("No other devices yet", systemImage: "rectangle.on.rectangle",
                                   description: Text("Install Remvanta on another computer and add it to your server. It will appear here."))
        } else {
            List(model.otherDevices) { device in
                HStack(spacing: 12) {
                    Image(systemName: device.symbol).font(.title2).frame(width: 34).foregroundStyle(.secondary).accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(device.name).font(.body.weight(.medium))
                        StatusLabel(text: device.statusText, kind: device.isOnline ? .good : (device.status == "OFFLINE" ? .off : .waiting))
                    }
                    Spacer()
                    Button("Connect") { chosen = device }
                        .disabled(!device.isOnline)
                        .help(device.isOnline ? "Ask to connect to \(device.name)" : "\(device.name) is not available right now")
                }
                .padding(.vertical, 6)
                .accessibilityElement(children: .combine)
                .accessibilityAction(named: "Connect") { if device.isOnline { chosen = device } }
            }
        }
    }
}

/// What to ask for. The person at the other computer sees exactly this and may allow less.
private struct ConnectSheet: View {
    let model: AppModel
    let device: Device
    @State private var control = false
    @State private var unattended = false
    @State private var clipboard = false
    @State private var files = false
    @State private var audio = false
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("Connect to \(device.name)").font(.title3.weight(.semibold))
            Text(unattended
                ? "Nobody at \(device.name) is asked. A banner on its screen shows that you are connected."
                : "The person at \(device.name) is asked first. Nothing is shared until they allow it.")
                .foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            Picker("Ask to", selection: $control) {
                Text("See the screen").tag(false)
                if device.capabilities.contains("control") { Text("See the screen and use the mouse and keyboard").tag(true) }
            }
            .pickerStyle(.radioGroup).labelsHidden()
            if !device.capabilities.contains("control") {
                Text("\(device.name) does not offer control right now.").font(.callout).foregroundStyle(.secondary)
            }
            if device.capabilities.contains("clipboard") {
                Toggle(isOn: $clipboard) {
                    Text("Also ask to use the clipboard")
                    Text("Text moves only when you choose Send or Get in the session. Nothing is copied by itself.").font(.callout).foregroundStyle(.secondary)
                }
            }
            if device.capabilities.contains("files") {
                Toggle(isOn: $files) {
                    Text("Also ask to send files")
                    Text("You choose each file. Up to 1 GB each.").font(.callout).foregroundStyle(.secondary)
                }
            }
            if device.capabilities.contains("audio") {
                Toggle(isOn: $audio) {
                    Text("Also ask to hear its sound")
                    Text("What that computer plays comes out of this Mac's speakers. Its microphone is never used.").font(.callout).foregroundStyle(.secondary)
                }
            }
            // Offered only when someone at that computer turned it on there.
            if device.unattendedEnabled == true {
                Toggle("Connect without asking (unattended)", isOn: $unattended)
            }
            HStack {
                Spacer()
                Button("Cancel", role: .cancel) { dismiss() }.keyboardShortcut(.cancelAction)
                Button(unattended ? "Connect" : "Ask to connect") {
                    model.connect(to: device, control: control, clipboard: clipboard, files: files, audio: audio, unattended: unattended)
                    dismiss()
                }
                .buttonStyle(.borderedProminent).keyboardShortcut(.defaultAction)
            }
        }
        .padding(22)
        .frame(width: 430)
    }
}

// ------------------------------------------------------------------ this Mac

struct ThisMacPane: View {
    @Bindable var model: AppModel
    @State private var name = Host.current().localizedName ?? "Mac"
    @State private var code = ""
    @State private var confirmRemove = false
    @State private var confirmUnattended = false
    @State private var screenAllowed = remvanta_permission_screen() == 1
    @State private var controlAllowed = remvanta_permission_control() == 1
    @State private var copied = false
    private let poll = Timer.publish(every: 2, on: .main, in: .common).autoconnect()

    var body: some View {
        Form {
            if let error = model.error, error.sessionID == nil {
                Section { ErrorBanner(model: model) }
            }
            if model.state.enrolled { enrolled } else { notEnrolled }
        }
        .formStyle(.grouped)
        .navigationTitle("This Mac")
        .onReceive(poll) { _ in
            screenAllowed = remvanta_permission_screen() == 1
            controlAllowed = remvanta_permission_control() == 1
        }
        .confirmationDialog("Remove this Mac from your server?", isPresented: $confirmRemove) {
            Button("Remove this Mac", role: .destructive) { model.removeThisMac() }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("This Mac forgets its device key. To use it again, add it again. An admin can also revoke it in the web console.")
        }
    }

    @ViewBuilder private var notEnrolled: some View {
        Section {
            TextField("Name of this Mac", text: $name)
            if !model.state.signedIn {
                LabeledContent("Sign in to add this Mac yourself, or use a code from an admin.") {
                    Button(model.signingIn ? "Waiting for your browser…" : "Sign in") { model.signIn() }.disabled(model.signingIn)
                }
            } else if !model.needsEnrollmentCode && model.state.user?.isAdmin == true {
                LabeledContent("You are an admin of this server, so you can add this Mac now.") {
                    Button(model.enrolling ? "Adding…" : "Add this Mac") { model.addThisMac(name: name) }
                        .buttonStyle(.borderedProminent).disabled(model.enrolling || name.trimmingCharacters(in: .whitespaces).isEmpty)
                }
            }
        } header: {
            Text("Add this Mac to \(model.state.organization.isEmpty ? "your server" : model.state.organization)")
        } footer: {
            Text("Adding this Mac creates a device key that stays on this Mac. Your server uses it to recognise this computer.")
        }
        Section {
            TextField("Enrollment code", text: $code, prompt: Text("XXXX-XXXX-XXXX-XXXX-XXXX"))
                .font(.body.monospaced()).autocorrectionDisabled()
            LabeledContent("An admin creates a code in the web console under Devices. It works once.") {
                Button(model.enrolling ? "Adding…" : "Add with this code") { model.enroll(code: code, name: name) }
                    .disabled(model.enrolling || code.trimmingCharacters(in: .whitespaces).count < 20)
            }
        } header: {
            Text("Or use an enrollment code")
        }
    }

    @ViewBuilder private var enrolled: some View {
        Section {
            LabeledContent("Name", value: model.state.deviceName)
            LabeledContent("Server") { StatusLabel(text: model.state.online ? "Connected" : "Not reachable", kind: model.state.online ? .good : .bad) }
            LabeledContent("Verification code") {
                HStack(spacing: 8) {
                    Text(model.state.verificationCode).font(.body.monospaced()).textSelection(.enabled).fixedSize()
                    Button(copied ? "Copied" : "Copy") {
                        NSPasteboard.general.clearContents()
                        NSPasteboard.general.setString(model.state.verificationCode, forType: .string)
                        copied = true
                        NSAccessibility.post(element: NSApp as Any, notification: .announcementRequested,
                                             userInfo: [.announcement: "Verification code copied", .priority: NSAccessibilityPriorityLevel.medium.rawValue])
                    }
                    .buttonStyle(.link)
                }
            }
            LabeledContent("Device key") {
                Text(model.state.keyProtection == "hardware" ? "In the Secure Enclave" : "In a file on this Mac")
            }
        } footer: {
            Text("When someone connects to this Mac for the first time, they see this code. If you both see the same code, nobody is in between. \(model.state.keyProtection == "hardware" ? "The device key cannot be copied off this Mac." : "The device key is in a file that only your user account can read.")")
        }
        Section {
            Toggle("Allow requests to connect to this Mac", isOn: Binding(get: { model.state.hosting }, set: { on in
                model.setHosting(on)
                // Asked here, when the person turns sharing on, and nowhere else.
                if on && !screenAllowed { _ = remvanta_request_screen() }
            }))
            if model.state.hosting {
                permission("Screen Recording", allowed: screenAllowed, need: "Needed to share this Mac's screen.",
                           pane: "Privacy_ScreenCapture") { _ = remvanta_request_screen() }
                permission("Accessibility", allowed: controlAllowed, need: "Needed only if you let someone use the mouse and keyboard.",
                           pane: "Privacy_Accessibility") { _ = remvanta_request_control() }
            }
        } header: {
            Text("Sharing this Mac")
        } footer: {
            Text("Every request is shown on this Mac and you decide each time. While someone is connected, a banner stays on screen with a Stop button.")
        }
        if model.state.hosting {
            Section {
                Toggle("Allow connections when nobody is here", isOn: Binding(get: { model.state.unattended }, set: { on in
                    if on { confirmUnattended = true } else { model.setUnattended(false) }
                }))
            } header: {
                Text("Unattended access")
            } footer: {
                Text(model.state.unattended
                    ? "On. The people in this Mac's group on your server can connect without asking, from the app or a browser. Your server's policy must allow it too, and the person must have signed in with two steps in the last 7 days. The banner still shows. Turning this off ends such sessions at once."
                    : "Off. Every connection is asked on this Mac first. Only someone at this Mac can turn this on; your server's admin cannot.")
            }
            .confirmationDialog("Allow connections when nobody is here?", isPresented: $confirmUnattended) {
                Button("Allow unattended access") { model.setUnattended(true) }
                Button("Cancel", role: .cancel) {}
            } message: {
                Text("People your server allows can then see this Mac, and control it if the policy lets them, without anyone here saying yes. Who they are is decided by this Mac's group on your server.")
            }
        }
        Section {
            Button("Remove this Mac…", role: .destructive) { confirmRemove = true }
        }
    }

    private func permission(_ title: String, allowed: Bool, need: String, pane: String, ask: @escaping () -> Void) -> some View {
        LabeledContent {
            if allowed {
                StatusLabel(text: "Allowed", kind: .good)
            } else {
                HStack(spacing: 10) {
                    StatusLabel(text: "Not allowed", kind: .bad)
                    Button("Allow…") {
                        ask()
                        if let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?\(pane)") { NSWorkspace.shared.open(url) }
                    }
                }
            }
        } label: {
            Text(title)
            Text(allowed ? need : "\(need) Turn it on for Remvanta in System Settings, then come back.").font(.callout).foregroundStyle(.secondary)
        }
    }
}
