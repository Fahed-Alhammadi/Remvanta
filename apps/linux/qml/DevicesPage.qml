import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Remvanta

Item {
    id: page
    signal openPane(string name)
    readonly property var others: core.devices.filter(d => d.id !== core.state.device_id)

    Timer { interval: 10000; running: core.state.signed_in && core.state.enrolled; repeat: true; onTriggered: core.refreshDevices() }

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: 20
        spacing: Theme.gap

        RowLayout {
            Label { text: qsTr("Devices"); font.pixelSize: 20; font.bold: true; Layout.fillWidth: true; Accessible.role: Accessible.Heading }
            Button { text: qsTr("Refresh"); visible: core.state.signed_in && core.state.enrolled; onClicked: core.refreshDevices() }
        }

        // Not ready yet: say the one next step.
        ColumnLayout {
            visible: !core.state.signed_in || !core.state.enrolled
            Layout.fillWidth: true; Layout.fillHeight: true
            Item { Layout.fillHeight: true }
            Label {
                Layout.alignment: Qt.AlignHCenter
                text: !core.state.signed_in ? qsTr("Sign in to see your devices") : qsTr("Add this computer to your server first")
                font.pixelSize: 17; font.bold: true
            }
            Label {
                Layout.alignment: Qt.AlignHCenter; Layout.maximumWidth: 420
                wrapMode: Text.WordWrap; horizontalAlignment: Text.AlignHCenter; opacity: 0.8
                text: !core.state.signed_in ? qsTr("Sign-in happens in your browser, on your server's own page. This app never sees your password.")
                    : qsTr("Every computer that connects, or is connected to, is a device your server knows.")
            }
            Button {
                Layout.alignment: Qt.AlignHCenter
                highlighted: true
                enabled: !core.signingIn
                text: !core.state.signed_in ? (core.signingIn ? qsTr("Waiting for your browser…") : qsTr("Sign in")) : qsTr("Open This computer")
                onClicked: !core.state.signed_in ? core.signIn() : page.openPane("thisComputer")
            }
            Item { Layout.fillHeight: true }
        }

        Label {
            visible: core.state.signed_in && core.state.enrolled && core.devicesLoaded && page.others.length === 0
            Layout.fillWidth: true; Layout.topMargin: 60
            horizontalAlignment: Text.AlignHCenter; wrapMode: Text.WordWrap; opacity: 0.8
            text: qsTr("No other devices yet. Install Remvanta on another computer and add it to this server.")
        }

        ListView {
            visible: core.state.signed_in && core.state.enrolled
            Layout.fillWidth: true; Layout.fillHeight: true
            clip: true
            spacing: 4
            model: page.others
            delegate: ItemDelegate {
                id: row
                required property var modelData
                width: ListView.view.width
                hoverEnabled: false
                background: Rectangle {
                    radius: Theme.radius
                    color: Qt.tint(palette.window, Qt.rgba(palette.windowText.r, palette.windowText.g, palette.windowText.b, 0.05))
                    border.color: Qt.rgba(palette.windowText.r, palette.windowText.g, palette.windowText.b, 0.10)
                }
                Accessible.name: modelData.name + ", " + core.deviceStatus(modelData)
                contentItem: RowLayout {
                    spacing: Theme.gap
                    ColumnLayout {
                        Layout.fillWidth: true
                        Layout.leftMargin: 6
                        spacing: 2
                        Label { textFormat: Text.PlainText; text: row.modelData.name; font.bold: true; elide: Text.ElideRight; Layout.fillWidth: true }
                        StatusDot {
                            text: core.deviceStatus(row.modelData)
                            kind: row.modelData.status === "ONLINE" ? "good" : row.modelData.status === "OFFLINE" ? "off" : "warn"
                        }
                    }
                    Button {
                        text: qsTr("Connect")
                        enabled: row.modelData.status === "ONLINE"
                        Accessible.name: qsTr("Connect to %1").arg(row.modelData.name)
                        onClicked: { connectDialog.device = row.modelData; connectDialog.open() }
                    }
                }
            }
        }
    }

    Dialog {
        id: connectDialog
        property var device: ({})
        anchors.centerIn: parent
        width: 420
        modal: true
        title: qsTr("Connect to %1").arg(device.name || "")
        ColumnLayout {
            anchors.fill: parent
            spacing: Theme.gap
            Label {
                Layout.fillWidth: true; wrapMode: Text.WordWrap
                text: unattended.checked ? qsTr("Nobody at that computer is asked. A banner on its screen shows that you are connected.")
                    : qsTr("Someone at that computer has to allow it. They can let you watch only.")
            }
            CheckBox { id: askControl; text: qsTr("Also ask to use its mouse and keyboard"); checked: true }
            CheckBox {
                id: askClipboard
                visible: (connectDialog.device.capabilities || []).indexOf("clipboard") >= 0
                text: qsTr("Also ask to use the clipboard")
                Accessible.description: qsTr("Text moves only when you choose Send or Get in the session. Nothing is copied by itself.")
            }
            CheckBox {
                id: askFiles
                visible: (connectDialog.device.capabilities || []).indexOf("files") >= 0
                text: qsTr("Also ask to send files")
                Accessible.description: qsTr("You choose each file. Up to 1 GB each.")
            }
            CheckBox {
                id: askAudio
                visible: (connectDialog.device.capabilities || []).indexOf("audio") >= 0
                text: qsTr("Also ask to hear its sound")
                Accessible.description: qsTr("What that computer plays comes out of this computer's speakers. Its microphone is never used.")
            }
            // Offered only when someone at that computer turned it on there.
            CheckBox {
                id: unattended
                visible: !!connectDialog.device.unattended_enabled
                text: qsTr("Connect without asking (unattended)")
            }
        }
        footer: DialogButtonBox {
            Button { text: qsTr("Cancel"); DialogButtonBox.buttonRole: DialogButtonBox.RejectRole }
            Button { text: unattended.checked ? qsTr("Connect") : qsTr("Ask to connect"); highlighted: true; DialogButtonBox.buttonRole: DialogButtonBox.AcceptRole }
        }
        onAboutToShow: { unattended.checked = false; askClipboard.checked = false; askFiles.checked = false; askAudio.checked = false }
        onAccepted: core.connectTo(device.id, askControl.checked, unattended.visible && unattended.checked, askClipboard.visible && askClipboard.checked, askFiles.visible && askFiles.checked,
                                  askAudio.visible && askAudio.checked)
    }
}
