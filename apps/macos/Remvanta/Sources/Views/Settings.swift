import AppKit
import SwiftUI

struct SettingsPane: View {
    @Bindable var model: AppModel
    @ObservedObject private var updater = Updater.shared
    @AppStorage("automaticUpdates") private var automaticUpdates = true
    @State private var startAtLogin = LoginItem.wanted
    @State private var path: [SettingsPage] = []

    enum SettingsPage: Hashable { case account, about }

    var body: some View {
        NavigationStack(path: $path) {
            Form {
                Section {
                    NavigationLink(value: SettingsPage.account) { AccountCard(model: model) }
                }
                Section {
                    LabeledContent {
                        StatusLabel(text: model.state.online ? "Connected" : (model.state.enrolled ? "Not reachable" : "This Mac is not added yet"),
                                    kind: model.state.online ? .good : .off)
                    } label: {
                        Label { Text("Server") } icon: { TileIcon(symbol: "server.rack", color: .blue) }
                        Text(model.state.server).foregroundStyle(.secondary).textSelection(.enabled)
                    }
                }
                if LoginItem.supported {
                    Section {
                        Toggle(isOn: $startAtLogin) {
                            Label { Text("Start Remvanta when I sign in to this Mac") } icon: { TileIcon(symbol: "power", color: .orange) }
                            Text("So this Mac can be reached again after a restart, once you are signed in. It starts in the menu bar, without a window. It works once this Mac is added to your server.")
                                .foregroundStyle(.secondary)
                        }
                        .onChange(of: startAtLogin) { _, on in LoginItem.set(on, enrolled: model.state.enrolled) }
                    }
                }
                if updater.isAvailable {
                    Section {
                        Toggle(isOn: $automaticUpdates) {
                            Label { Text("Update automatically") } icon: { TileIcon(symbol: "arrow.down.circle", color: .green) }
                            Text("Looks for a new version once a day and downloads it in the background. Remvanta never restarts by itself.")
                                .foregroundStyle(.secondary)
                        }
                        .onChange(of: automaticUpdates) { _, on in updater.setAutomatic(on) }
                        LabeledContent {
                            if updater.readyVersion != nil {
                                Button("Restart to Update") { updater.install() }.buttonStyle(.borderedProminent)
                            } else {
                                Button("Check for Updates…") { updater.check() }
                            }
                        } label: {
                            Text(updater.readyVersion.map { "Version \($0) is ready" } ?? "Version \(Engine.appVersion)")
                        }
                    }
                }
                if let log = model.state.logFile, !log.isEmpty {
                    Section {
                        Button {
                            NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: log)])
                        } label: {
                            Label { Text("Show Log File") } icon: { TileIcon(symbol: "doc.text.magnifyingglass", color: .orange) }
                        }
                        .buttonStyle(.plain)
                    } footer: {
                        Text("The log says what happened and why. It holds no passwords, keys or anything you typed.")
                    }
                }
                Section {
                    NavigationLink(value: SettingsPage.about) {
                        Label { Text("About Remvanta") } icon: { TileIcon(symbol: "info.circle", color: .gray) }
                    }
                }
            }
            .formStyle(.grouped)
            .navigationTitle("Settings")
            .navigationDestination(for: SettingsPage.self) { page in
                switch page {
                case .account: AccountPage(model: model)
                case .about: AboutPage()
                }
            }
        }
        #if DEBUG
        .onAppear { if ProcessInfo.processInfo.environment["REMVANTA_OPEN_PAGE"] == "about" { path = [.about] } }
        #endif
    }
}

private struct AccountCard: View {
    let model: AppModel

    var body: some View {
        HStack(spacing: 12) {
            let name = model.state.user?.name ?? ""
            ZStack {
                Circle().fill(Brand.graphite)
                if name.isEmpty {
                    Image(systemName: "person.fill").foregroundStyle(.white)
                } else {
                    Text(String(name.prefix(1)).uppercased()).font(.title3.weight(.semibold)).foregroundStyle(.white)
                }
            }
            .frame(width: 44, height: 44).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(name.isEmpty ? "Not signed in" : name).font(.body.weight(.medium))
                if let email = model.state.user?.email, !email.isEmpty { Text(email).font(.callout).foregroundStyle(.secondary) }
                Text(URL(string: model.state.server)?.host() ?? model.state.server).font(.callout).foregroundStyle(.secondary)
            }
        }
        .padding(.vertical, 4)
        .accessibilityElement(children: .combine)
        .accessibilityHint("Opens your account")
    }
}

/// Everything about the account in one place.
private struct AccountPage: View {
    @Bindable var model: AppModel
    @State private var confirmChange = false

    var body: some View {
        Form {
            if let user = model.state.user {
                Section {
                    LabeledContent("Name", value: user.name)
                    LabeledContent("Username", value: user.username)
                    if let email = user.email, !email.isEmpty { LabeledContent("Email", value: email) }
                    LabeledContent("Role", value: user.role.capitalized)
                } footer: {
                    Text("Your password, two-step sign-in and passkeys are managed on your server's web page.")
                }
                Section {
                    Button("Open My Account in the Browser") {
                        if let url = URL(string: model.state.server + "/account") { NSWorkspace.shared.open(url) }
                    }
                }
                Section {
                    Button("Sign Out") { model.signOut() }
                } footer: {
                    Text("Signing out removes this app's access to your account. This Mac stays added to the server.")
                }
            } else {
                Section {
                    Button(model.signingIn ? "Waiting for your browser…" : "Sign In") { model.signIn() }.disabled(model.signingIn)
                } footer: {
                    Text("Sign-in happens in your browser, on your server's own page. This app never sees your password.")
                }
            }
            Section {
                LabeledContent("Server", value: model.state.server)
                Button("Use Another Server…", role: .destructive) { confirmChange = true }
            } footer: {
                Text("Accounts are created and deleted by the owner of your server, in its web console.")
            }
        }
        .formStyle(.grouped)
        .navigationTitle("Account")
        .confirmationDialog("Use another server?", isPresented: $confirmChange) {
            Button("Sign Out and Remove This Mac", role: .destructive) {
                model.forgetServer()
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("This signs you out and removes this Mac from the current server. You then enter the new server's address.")
        }
    }
}

// ------------------------------------------------------------------ about

/// Destinations that exist. A row whose destination is nil is not shown.
enum Links {
    static let help: URL? = URL(string: "https://github.com/Fahed-Alhammadi/Remvanta#readme")
    static let feedback: URL? = URL(string: "https://github.com/Fahed-Alhammadi/Remvanta/issues")
    static let website: URL? = URL(string: "https://fahed-alhammadi.github.io/Remvanta/")
    static let source: URL? = URL(string: "https://github.com/Fahed-Alhammadi/Remvanta")
    static let privacy: URL? = URL(string: "https://fahed-alhammadi.github.io/Remvanta/privacy.html")
}

struct AboutPage: View {
    @State private var copied = false

    var body: some View {
        ScrollView {
            VStack(spacing: 22) {
                panel
                let support = [row("Help and documentation", "questionmark.circle", Links.help), row("Send feedback", "bubble.left", Links.feedback)].compactMap { $0 }
                if !support.isEmpty { group("Support", support) }
                group("Project", [row("Official website", "globe", Links.website), row("Source code", "chevron.left.forwardslash.chevron.right", Links.source),
                                  AnyView(NavigationLink { LegalText(title: "What's new", file: "CHANGELOG", ext: "md") } label: { AboutRow(title: "What's new", symbol: "sparkles", detail: nil, external: false) })].compactMap { $0 })
                group("Legal", [row("Privacy policy", "hand.raised", Links.privacy),
                                AnyView(NavigationLink { LegalText(title: "Software license", file: "LICENSE", ext: "txt") } label: { AboutRow(title: "Software license", symbol: "doc.text", detail: "MIT", external: false) }),
                                AnyView(NavigationLink { LegalText(title: "Third-party licenses", file: "third-party", ext: "txt") } label: { AboutRow(title: "Third-party licenses", symbol: "shippingbox", detail: nil, external: false) })].compactMap { $0 })
                Text("© \(String(Calendar.current.component(.year, from: Date()))) Fahed Alhammadi").font(.footnote).foregroundStyle(.secondary)
            }
            .frame(maxWidth: 600)
            .padding(24)
            .frame(maxWidth: .infinity)
        }
        .navigationTitle("About Remvanta")
    }

    private var panel: some View {
        VStack(spacing: 10) {
            Image(nsImage: NSApp.applicationIconImage).resizable().frame(width: 84, height: 84).accessibilityHidden(true)
            Text("Remvanta").font(.system(size: 30, weight: .bold)).foregroundStyle(.white)
            Text("Your devices. Anywhere.").foregroundStyle(Brand.silver)
            Button {
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(Engine.appVersion, forType: .string)
                copied = true
                NSAccessibility.post(element: NSApp as Any, notification: .announcementRequested,
                                     userInfo: [.announcement: "Version copied", .priority: NSAccessibilityPriorityLevel.medium.rawValue])
                Task { try? await Task.sleep(for: .seconds(2)); copied = false }
            } label: {
                Text(copied ? "Copied" : "Version \(Engine.appVersion)")
                    .font(.callout.weight(.medium)).foregroundStyle(Brand.graphite)
                    .padding(.horizontal, 12).padding(.vertical, 5)
                    .background(Brand.silver, in: Capsule())
            }
            .buttonStyle(.plain)
            .help("Copy the version")
            .accessibilityHint("Copies the version")
            Text("Developed by Fahed Alhammadi").font(.footnote).foregroundStyle(Brand.silver)
        }
        .padding(.vertical, 26)
        .frame(maxWidth: .infinity)
        .background {
            ZStack {
                LinearGradient(colors: [Brand.graphite, Brand.graphiteRaised], startPoint: .topLeading, endPoint: .bottomTrailing)
                // The mark itself, large and faint, as the panel's motif.
                Image("Mark").resizable().scaledToFit().frame(width: 320).opacity(0.05).offset(x: 190, y: 40).accessibilityHidden(true)
            }
        }
        .clipShape(RoundedRectangle(cornerRadius: 24, style: .continuous))
    }

    private func row(_ title: String, _ symbol: String, _ url: URL?) -> AnyView? {
        guard let url else { return nil }
        return AnyView(Button { NSWorkspace.shared.open(url) } label: { AboutRow(title: title, symbol: symbol, detail: nil, external: true) }.buttonStyle(.plain))
    }

    private func group(_ title: String, _ rows: [AnyView]) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(title).font(.headline).padding(.leading, 4).accessibilityAddTraits(.isHeader)
            VStack(spacing: 0) {
                ForEach(Array(rows.enumerated()), id: \.offset) { index, row in
                    if index > 0 { Divider().padding(.leading, 44) }
                    row.buttonStyle(.plain)
                }
            }
            .background(.background.secondary, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
        }
    }
}

private struct AboutRow: View {
    let title: String
    let symbol: String
    let detail: String?
    let external: Bool

    var body: some View {
        HStack(spacing: 12) {
            Image(systemName: symbol).foregroundStyle(.tint).frame(width: 20).accessibilityHidden(true)
            Text(title)
            Spacer()
            if let detail { Text(detail).foregroundStyle(.secondary) }
            Image(systemName: external ? "arrow.up.right" : "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(.tertiary).accessibilityHidden(true)
        }
        .padding(.horizontal, 12)
        .frame(minHeight: 44)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
        .accessibilityHint(external ? "Opens in your browser" : "")
    }
}

/// A text that ships inside the app, so it can be read offline.
struct LegalText: View {
    let title: String
    let file: String
    let ext: String

    var body: some View {
        ScrollView {
            Text(text).font(.system(.callout, design: ext == "txt" ? .monospaced : .default)).textSelection(.enabled)
                .frame(maxWidth: 640, alignment: .leading).padding(24).frame(maxWidth: .infinity)
        }
        .navigationTitle(title)
    }

    private var text: String {
        guard let url = Bundle.main.url(forResource: file, withExtension: ext, subdirectory: "legal"), let text = try? String(contentsOf: url, encoding: .utf8) else {
            return "This text is missing from this build."
        }
        return text
    }
}
