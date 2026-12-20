import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Remvanta

ScrollView {
    id: page
    contentWidth: availableWidth
    property bool copied: false

    Timer { interval: 2000; running: true; repeat: true; onTriggered: core.refreshPermissions() }

    ColumnLayout {
        width: Math.min(page.availableWidth - 40, Theme.pageWidth)
        x: Math.max(20, (page.availableWidth - width) / 2)
        y: 20
        spacing: Theme.gap

        Label { text: qsTr("This computer"); font.pixelSize: 20; font.bold: true; Accessible.role: Accessible.Heading }

        // ---------------------------------------------------- not added yet
        ColumnLayout {
            visible: !core.state.enrolled
            Layout.fillWidth: true
            spacing: Theme.gap
            Label {
                textFormat: Text.PlainText
                Layout.fillWidth: true; wrapMode: Text.WordWrap; opacity: 0.85
                text: qsTr("Add this computer to %1 so that it can connect to your other devices, and so that you can reach it.").arg(core.state.organization || qsTr("your server"))
            }
            Card {
                SettingRow {
                    title: qsTr("Name"); divider: false
                    TextField { id: name; text: core.computerName; implicitWidth: 260; Accessible.name: qsTr("Name of this computer") }
                }
            }
            // The quick way: as the person who is signed in.
            Button {
                visible: !core.needsEnrollmentCode
                highlighted: true
                enabled: !core.enrolling && name.text.trim() !== ""
                text: !core.state.signed_in ? (core.signingIn ? qsTr("Waiting for your browser…") : qsTr("Sign in to add this computer"))
                    : core.enrolling ? qsTr("Adding…") : qsTr("Add this computer")
                onClicked: core.state.signed_in ? core.addThisComputer(name.text) : core.signIn()
            }
            // The other way: a one-time code from an admin.
            Label {
                visible: core.needsEnrollmentCode
                Layout.fillWidth: true; wrapMode: Text.WordWrap
                text: qsTr("Your account cannot add devices by itself. Ask an admin of your server for a one-time code (Devices, Add device in the web console).")
            }
            RowLayout {
                visible: core.needsEnrollmentCode
                TextField { id: code; placeholderText: qsTr("One-time code"); implicitWidth: 260; font.family: "monospace"; Accessible.name: qsTr("One-time code") }
                Button {
                    text: core.enrolling ? qsTr("Adding…") : qsTr("Add with code")
                    highlighted: true
                    enabled: !core.enrolling && code.text.trim() !== "" && name.text.trim() !== ""
                    onClicked: core.enroll(code.text, name.text)
                }
            }
        }

        // ---------------------------------------------------- added
        ColumnLayout {
            visible: core.state.enrolled
            Layout.fillWidth: true
            spacing: Theme.gap
            Card {
                SettingRow { title: qsTr("Name"); value: core.state.device_name || "" }
                SettingRow {
                    title: qsTr("Server")
                    StatusDot { text: core.state.online ? qsTr("Connected") : qsTr("Not connected"); kind: core.state.online ? "good" : "off" }
                }
                SettingRow {
                    title: qsTr("Verification code")
                    Label { text: core.state.verification_code || ""; font.family: "monospace" }
                    Button {
                        flat: true
                        text: page.copied ? qsTr("Copied") : qsTr("Copy")
                        Accessible.name: qsTr("Copy the verification code")
                        onClicked: { core.copy(core.state.verification_code); page.copied = true; copiedReset.restart() }
                        Timer { id: copiedReset; interval: 2000; onTriggered: page.copied = false }
                    }
                }
                SettingRow {
                    title: qsTr("Device key"); divider: false
                    value: core.state.key_protection === "hardware" ? qsTr("In this computer's security chip") : qsTr("In a file on this computer")
                }
            }
            Label {
                Layout.fillWidth: true; wrapMode: Text.WordWrap; opacity: 0.7; font.pixelSize: 12
                text: qsTr("When someone connects to this computer for the first time, they see this code. If you both see the same code, nobody is in between. The device key is in a file that only your user account can read.")
            }

            Label { text: qsTr("Sharing this computer"); font.bold: true; Layout.topMargin: 8; Accessible.role: Accessible.Heading }
            Card {
                SettingRow {
                    title: qsTr("Allow requests to connect to this computer")
                    Switch { checked: !!core.state.hosting; onToggled: core.setHosting(checked); Accessible.name: qsTr("Allow requests to connect to this computer") }
                }
                SettingRow {
                    title: qsTr("Screen")
                    detail: core.screenPermission === "unknown" ? qsTr("Your desktop asks you which screen to share each time someone connects.")
                        : core.screenPermission === "denied" ? qsTr("No screen was found to share.") : qsTr("This computer's screen can be shared.")
                    StatusDot {
                        text: core.screenPermission === "granted" ? qsTr("Ready") : core.screenPermission === "denied" ? qsTr("Not available") : qsTr("Asked each time")
                        kind: core.screenPermission === "granted" ? "good" : core.screenPermission === "denied" ? "bad" : "warn"
                    }
                }
                SettingRow {
                    title: qsTr("Mouse and keyboard"); divider: false
                    detail: core.controlPermission === "granted" ? qsTr("Needed only if you let someone use the mouse and keyboard.")
                        : qsTr("Not available in a Wayland session yet. People can watch, but not control.")
                    StatusDot {
                        text: core.controlPermission === "granted" ? qsTr("Ready") : qsTr("Not available")
                        kind: core.controlPermission === "granted" ? "good" : "warn"
                    }
                }
            }
            Label {
                Layout.fillWidth: true; wrapMode: Text.WordWrap; opacity: 0.7; font.pixelSize: 12
                text: qsTr("Every request is shown on this computer and you decide each time. While someone is connected, a banner stays on screen with a Stop button.")
            }
            Label { text: qsTr("Unattended access"); font.bold: true; Layout.topMargin: 8; visible: !!core.state.hosting; Accessible.role: Accessible.Heading }
            Card {
                visible: !!core.state.hosting
                SettingRow {
                    title: qsTr("Allow connections when nobody is here"); divider: false
                    Switch {
                        id: unattendedSwitch
                        checked: !!core.state.unattended
                        Accessible.name: qsTr("Allow connections when nobody is here")
                        // Turning it on is asked once more; turning it off is immediate.
                        onToggled: {
                            if (checked) { checked = Qt.binding(() => !!core.state.unattended); unattendedDialog.open() }
                            else { core.setUnattended(false); checked = Qt.binding(() => !!core.state.unattended) }
                        }
                    }
                }
            }
            Label {
                visible: !!core.state.hosting
                Layout.fillWidth: true; wrapMode: Text.WordWrap; opacity: 0.7; font.pixelSize: 12
                text: core.state.unattended
                    ? qsTr("On. The people in this computer's group on your server can connect without asking, from the app or a browser. Your server's policy must allow it too, and the person must have signed in with two steps in the last 7 days. The banner still shows. Turning this off ends such sessions at once.")
                    : qsTr("Off. Every connection is asked on this computer first. Only someone at this computer can turn this on; your server's admin cannot.")
            }
            Button { text: qsTr("Remove this computer…"); Layout.topMargin: 8; onClicked: removeDialog.open() }
        }
        Item { implicitHeight: 20 }
    }

    Dialog {
        id: removeDialog
        anchors.centerIn: Overlay.overlay
        width: 420
        modal: true
        title: qsTr("Remove this computer?")
        Label {
            anchors.fill: parent; wrapMode: Text.WordWrap
            text: qsTr("This computer forgets its device key. To use it again you add it again. An admin should also remove it in the web console.")
        }
        footer: DialogButtonBox {
            Button { text: qsTr("Cancel"); DialogButtonBox.buttonRole: DialogButtonBox.RejectRole }
            Button { text: qsTr("Remove"); DialogButtonBox.buttonRole: DialogButtonBox.AcceptRole }
        }
        onAccepted: core.removeThisComputer()
    }

    Dialog {
        id: unattendedDialog
        anchors.centerIn: Overlay.overlay
        width: 440
        modal: true
        title: qsTr("Allow connections when nobody is here?")
        Label {
            anchors.fill: parent; wrapMode: Text.WordWrap
            text: qsTr("People your server allows can then see this computer, and control it if the policy lets them, without anyone here saying yes. Who they are is decided by this computer's group on your server.")
        }
        footer: DialogButtonBox {
            Button { text: qsTr("Cancel"); DialogButtonBox.buttonRole: DialogButtonBox.RejectRole }
            Button { text: qsTr("Allow unattended access"); DialogButtonBox.buttonRole: DialogButtonBox.AcceptRole }
        }
        onAccepted: core.setUnattended(true)
    }
}
