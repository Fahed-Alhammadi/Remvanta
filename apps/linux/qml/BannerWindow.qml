import QtQuick
import QtQuick.Controls
import QtQuick.Dialogs
import QtQuick.Layouts
import Remvanta

// Shown the whole time someone is connected to this computer. It has no close button.
Window {
    id: window
    readonly property var session: core.hostSessions.length > 0 ? core.hostSessions[0] : ({})
    readonly property string who: session.peer_name || qsTr("Someone")
    readonly property bool controls: (session.capabilities || []).indexOf("control") >= 0
    readonly property var lastFile: (session.transfers || []).length > 0 ? session.transfers[session.transfers.length - 1] : ({})

    // The person here chooses each file that leaves this computer.
    FileDialog {
        id: bannerSendDialog
        title: qsTr("Choose a file to send")
        acceptLabel: qsTr("Send")
        onAccepted: core.sendFile(window.session.session_id || "", selectedFile)
    }
    visible: core.hostSessions.length > 0
    flags: Qt.Tool | Qt.FramelessWindowHint | Qt.WindowStaysOnTopHint | Qt.WindowDoesNotAcceptFocus
    color: "transparent"
    width: box.implicitWidth + 12; height: box.implicitHeight + 12
    x: Screen.virtualX + (Screen.width - width) / 2
    y: Screen.virtualY + 8
    title: qsTr("Remvanta sharing banner")

    Rectangle {
        id: box
        anchors.centerIn: parent
        implicitWidth: row.implicitWidth + 28; implicitHeight: row.implicitHeight + 18
        radius: height / 2
        color: palette.window
        border.color: Theme.bad; border.width: 1
        RowLayout {
            id: row
            anchors.centerIn: parent
            spacing: 12
            Rectangle { implicitWidth: 10; implicitHeight: 10; radius: 5; color: Theme.bad; Accessible.ignored: true }
            ColumnLayout {
                spacing: 1
                Label {
                    textFormat: Text.PlainText
                    font.bold: true
                    text: window.session.state === "connected" ? (window.controls ? qsTr("%1 is controlling this computer").arg(window.who) : qsTr("%1 is viewing this computer").arg(window.who))
                        : window.session.state === "reconnecting" ? qsTr("%1 is reconnecting").arg(window.who) : qsTr("%1 is connecting").arg(window.who)
                }
                Label { textFormat: Text.PlainText; font.pixelSize: 11; opacity: 0.75; text: window.session.file_note ? window.session.file_note : (window.session.transfers || []).length > 0 ? window.lastFile.name + ": " + core.fileStatus(window.lastFile, window.who) : window.session.clipboard_note ? window.session.clipboard_note : [window.session.unattended ? qsTr("Unattended: nobody here was asked") : "", core.trustText(window.session), core.routeText(window.session), (window.session.capabilities || []).indexOf("clipboard") >= 0 ? qsTr("Clipboard allowed") : "", (window.session.capabilities || []).indexOf("audio") >= 0 ? qsTr("They hear this computer's sound") : ""].filter(t => t !== "").join(", ") }
            }
            Button {
                visible: window.session.state === "connected" && (window.session.capabilities || []).indexOf("files") >= 0
                text: qsTr("Send file…")
                Accessible.description: qsTr("Offers a file to the person who is connected. They choose whether to take it.")
                onClicked: bannerSendDialog.open()
            }
            Button { text: qsTr("Stop"); Accessible.name: qsTr("Stop sharing this computer"); onClicked: core.endAllHostSessions() }
        }
    }
}
