import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Remvanta

// Settings: the account card on top, then plain rows, and About in its own last group.
StackView {
    id: stack
    initialItem: root
    Component.onCompleted: if (core.devOption("OPEN_PAGE") === "about") stack.push(aboutPage, {}, StackView.Immediate)

    readonly property var user: core.state.user || ({})
    readonly property string userName: user.display_name || user.username || ""
    readonly property string serverHost: (core.state.server || "").replace(/^https?:\/\//, "").replace(/[:\/].*$/, "")

    Component { id: aboutPage; AboutPage { onBack: stack.pop() } }

    // Where this app's own update stands, in words.
    readonly property string updateState: core.update.state || "idle"
    readonly property bool updateBusy: updateState === "checking" || updateState === "downloading" || updateState === "installed"
    readonly property string updateTitle: updateState === "checking" ? qsTr("Looking for a new version…")
        : updateState === "current" ? qsTr("Remvanta is up to date")
        : updateState === "downloading" ? qsTr("Downloading version %1…").arg(core.update.version)
        : updateState === "ready" ? qsTr("Version %1 is ready").arg(core.update.version)
        : updateState === "installed" ? qsTr("Starting again…")
        : updateState === "manual" ? qsTr("Version %1 is available").arg(core.update.version)
        : updateState === "failed" ? qsTr("Could not look for a new version")
        : qsTr("Updates")
    readonly property string updateDetail: updateState === "ready" ? qsTr("Restart Remvanta to finish. Sessions that are open will end.")
        : updateState === "manual" ? qsTr("This copy of Remvanta cannot replace itself. Get the new version from the download page.")
        : updateState === "failed" ? (core.update.error || "")
        : qsTr("This is version %1.").arg(core.appVersion)

    Component {
        id: root
        ScrollView {
            id: scroll
            contentWidth: availableWidth
            ColumnLayout {
                width: Math.min(scroll.availableWidth - 40, Theme.pageWidth)
                x: Math.max(20, (scroll.availableWidth - width) / 2)
                y: 20
                spacing: Theme.gap
                Label { text: qsTr("Settings"); font.pixelSize: 20; font.bold: true; Accessible.role: Accessible.Heading }
                Card {
                    ItemDelegate {
                        Layout.fillWidth: true
                        implicitHeight: 72
                        Accessible.name: (stack.userName || qsTr("Not signed in")) + ", " + stack.serverHost
                        Accessible.description: qsTr("Opens your account")
                        onClicked: stack.push(accountPage)
                        background: Rectangle {
                            radius: Theme.radius
                            color: parent.hovered || parent.visualFocus ? Qt.rgba(palette.windowText.r, palette.windowText.g, palette.windowText.b, 0.06) : "transparent"
                        }
                        contentItem: RowLayout {
                            spacing: Theme.gap
                            Rectangle {
                                Layout.preferredWidth: 44; Layout.preferredHeight: 44; Layout.fillWidth: false; Layout.leftMargin: 6
                                radius: 22; color: Theme.graphite
                                Label { textFormat: Text.PlainText; anchors.centerIn: parent; color: "white"; font.bold: true; font.pixelSize: 18; text: stack.userName ? stack.userName.charAt(0).toUpperCase() : "?" }
                            }
                            ColumnLayout {
                                Layout.fillWidth: true; spacing: 2
                                Label { textFormat: Text.PlainText; text: stack.userName || qsTr("Not signed in"); font.bold: true; Layout.fillWidth: true; elide: Text.ElideRight }
                                Label { text: stack.user.email || ""; visible: text !== ""; opacity: 0.7; Layout.fillWidth: true; elide: Text.ElideRight }
                                Label { text: stack.serverHost; opacity: 0.7; Layout.fillWidth: true; elide: Text.ElideRight }
                            }
                            Label { text: "›"; opacity: 0.5; font.pixelSize: 16; Accessible.ignored: true }
                        }
                    }
                }
                Card {
                    SettingRow {
                        title: qsTr("Server"); detail: core.state.server || ""; divider: false
                        StatusDot { text: core.state.online ? qsTr("Connected") : core.state.enrolled ? qsTr("Not reachable") : qsTr("This computer is not added yet"); kind: core.state.online ? "good" : "off" }
                    }
                }
                Card {
                    visible: core.autostartSupported
                    SettingRow {
                        title: qsTr("Start Remvanta when I sign in to this computer")
                        detail: qsTr("So this computer can be reached again after a restart, once you are signed in. It starts minimized. It works once this computer is added to your server.")
                        divider: false
                        Switch {
                            checked: core.autostart
                            Accessible.name: qsTr("Start Remvanta when I sign in to this computer")
                            onToggled: core.setAutostart(checked)
                        }
                    }
                }
                Card {
                    visible: core.updatesSupported
                    SettingRow {
                        title: qsTr("Update automatically")
                        detail: qsTr("Looks for a new version once a day and downloads it. Remvanta restarts only when you say so.")
                        Switch {
                            checked: core.update.automatic !== false
                            Accessible.name: qsTr("Update automatically")
                            onToggled: core.setAutomaticUpdates(checked)
                        }
                    }
                    SettingRow {
                        title: stack.updateTitle; detail: stack.updateDetail; divider: false
                        Button {
                            enabled: !stack.updateBusy
                            highlighted: stack.updateState === "ready"
                            text: stack.updateState === "ready" ? qsTr("Restart to update") : stack.updateState === "manual" ? qsTr("Open the download page") : qsTr("Check for updates")
                            onClicked: stack.updateState === "ready" ? core.restartToUpdate() : stack.updateState === "manual" ? core.openReleasePage() : core.checkForUpdates()
                        }
                    }
                }
                Card {
                    visible: (core.state.log_file || "") !== ""
                    SettingRow { title: qsTr("Show log file"); link: "page"; divider: false; onClicked: core.showFile(core.state.log_file) }
                }
                Card {
                    SettingRow { title: qsTr("About Remvanta"); link: "page"; divider: false; onClicked: stack.push(aboutPage) }
                }
            }
        }
    }

    // Everything about the account in one place.
    Component {
        id: accountPage
        ScrollView {
            id: scroll
            contentWidth: availableWidth
            ColumnLayout {
                width: Math.min(scroll.availableWidth - 40, Theme.pageWidth)
                x: Math.max(20, (scroll.availableWidth - width) / 2)
                y: 20
                spacing: Theme.gap
                RowLayout {
                    Button { text: "‹ " + qsTr("Settings"); flat: true; onClicked: stack.pop() }
                    Label { text: qsTr("Account"); font.pixelSize: 20; font.bold: true; Accessible.role: Accessible.Heading }
                }
                Card {
                    visible: core.state.signed_in
                    SettingRow { title: qsTr("Name"); value: stack.userName }
                    SettingRow { title: qsTr("Username"); value: stack.user.username || "" }
                    SettingRow { title: qsTr("Email"); value: stack.user.email || ""; visible: value !== "" }
                    SettingRow { title: qsTr("Role"); value: (stack.user.role || "").replace(/^./, c => c.toUpperCase()); divider: false }
                }
                Label {
                    visible: core.state.signed_in
                    Layout.fillWidth: true; wrapMode: Text.WordWrap; opacity: 0.7; font.pixelSize: 12
                    text: qsTr("Your password, two-step sign-in and passkeys are managed on your server's web page.")
                }
                Card {
                    visible: core.state.signed_in
                    SettingRow { title: qsTr("Open my account in the browser"); link: "browser"; onClicked: Qt.openUrlExternally(core.state.server + "/account") }
                    SettingRow { title: qsTr("Sign out"); detail: qsTr("Removes this app's access to your account. This computer stays added to the server."); link: "page"; divider: false; onClicked: core.signOut() }
                }
                Card {
                    visible: !core.state.signed_in
                    SettingRow {
                        title: core.signingIn ? qsTr("Waiting for your browser…") : qsTr("Sign in")
                        detail: qsTr("Sign-in happens in your browser, on your server's own page. This app never sees your password.")
                        link: "browser"; divider: false; enabled: !core.signingIn
                        onClicked: core.signIn()
                    }
                }
                Card {
                    SettingRow { title: qsTr("Server"); value: core.state.server || "" }
                    SettingRow { title: qsTr("Use another server…"); link: "page"; divider: false; onClicked: changeDialog.open() }
                }
                Label {
                    Layout.fillWidth: true; wrapMode: Text.WordWrap; opacity: 0.7; font.pixelSize: 12
                    text: qsTr("Accounts are created and deleted by the owner of your server, in its web console.")
                }
            }
        }
    }

    Dialog {
        id: changeDialog
        anchors.centerIn: Overlay.overlay
        width: 420
        modal: true
        title: qsTr("Use another server?")
        Label { anchors.fill: parent; wrapMode: Text.WordWrap; text: qsTr("This signs you out and removes this computer from the current server. You then enter the new server's address.") }
        footer: DialogButtonBox {
            Button { text: qsTr("Cancel"); DialogButtonBox.buttonRole: DialogButtonBox.RejectRole }
            Button { text: qsTr("Sign out and remove this computer"); DialogButtonBox.buttonRole: DialogButtonBox.AcceptRole }
        }
        onAccepted: { core.forgetServer(); stack.pop(null) }
    }
}
