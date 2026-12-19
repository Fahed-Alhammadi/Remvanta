import QtQuick
import QtQuick.Controls
import QtQuick.Dialogs
import QtQuick.Layouts
import Remvanta

// One session this computer controls: the remote screen, what protects it, and the way out.
ApplicationWindow {
    id: window
    required property string sessionId
    property var session: core.session(sessionId)
    readonly property bool live: session.state === "connected" || session.state === "reconnecting"
    readonly property bool canControl: (session.capabilities || []).indexOf("control") >= 0
    readonly property bool canUseClipboard: (session.capabilities || []).indexOf("clipboard") >= 0
    readonly property bool canPassFiles: (session.capabilities || []).indexOf("files") >= 0
    readonly property bool canHear: (session.capabilities || []).indexOf("audio") >= 0
    readonly property var transfers: session.transfers || []
    // The other computer's screens. A way to choose shows only when there are two or more.
    readonly property var displays: session.displays || []
    readonly property int displayPlace: {
        for (let i = 0; i < displays.length; i++) if (displays[i].id === session.current_display) return i
        return -1
    }
    property bool autoDisplayDone: false
    onDisplaysChanged: {
        // Development only: change to one screen by itself, for tests.
        const wanted = parseInt(core.devOption("AUTODISPLAY"))
        if (!autoDisplayDone && wanted >= 0 && wanted < displays.length) {
            autoDisplayDone = true
            core.selectDisplay(sessionId, displays[wanted].id)
        }
    }

    // The person chooses each file that leaves this computer.
    FileDialog {
        id: sendDialog
        title: qsTr("Choose a file to send")
        acceptLabel: qsTr("Send")
        onAccepted: core.sendFile(window.sessionId, selectedFile)
    }
    width: 1100; height: 740
    visible: true
    title: session.peer_name || qsTr("Session")

    Connections {
        target: core
        function onSessionChanged(id) { if (id === window.sessionId) window.session = core.session(id) }
    }
    // Closing the window ends the session.
    onClosing: if (window.session.state !== "ended") core.end(window.sessionId)

    header: ToolBar {
        RowLayout {
            anchors.fill: parent; anchors.leftMargin: 12; anchors.rightMargin: 8
            spacing: 14
            Label { text: core.trustText(window.session); font.bold: true }
            Label { text: core.routeText(window.session); visible: text !== ""; opacity: 0.75 }
            Label { visible: window.live; opacity: 0.75; text: window.canControl ? qsTr("View and control") : qsTr("View only") }
            Label { textFormat: Text.PlainText; visible: text !== ""; opacity: 0.75; text: window.session.clipboard_note || ""; elide: Text.ElideRight; Layout.fillWidth: true }
            Item { Layout.fillWidth: true }
            Button {
                visible: window.session.state === "connected" && window.canHear
                text: window.session.muted ? qsTr("Sound off") : qsTr("Sound on")
                Accessible.description: qsTr("Plays the other computer's sound on this computer, or stops playing it.")
                onClicked: core.setMuted(window.sessionId, !window.session.muted)
            }
            ComboBox {
                id: displayChoice
                visible: window.session.state === "connected" && window.displays.length > 1
                model: window.displays
                textRole: "label"
                valueRole: "id"
                implicitContentWidthPolicy: ComboBox.WidestText
                currentIndex: window.displayPlace
                Accessible.name: qsTr("Screen")
                Accessible.description: qsTr("The other computer has more than one screen. Choose the one to show.")
                onActivated: core.selectDisplay(window.sessionId, currentValue)
            }
            // Text moves only when one of these is pressed. At most 64 KB, text only.
            Button {
                visible: window.session.state === "connected" && window.canUseClipboard
                text: qsTr("Send clipboard")
                Accessible.description: qsTr("Puts this computer's clipboard text on the other computer's clipboard.")
                onClicked: core.clipboardSend(window.sessionId)
            }
            Button {
                visible: window.session.state === "connected" && window.canUseClipboard
                text: qsTr("Get clipboard")
                Accessible.description: qsTr("Puts the other computer's clipboard text on this computer's clipboard.")
                onClicked: core.clipboardFetch(window.sessionId)
            }
            Button {
                visible: window.session.state === "connected" && window.canPassFiles
                text: qsTr("Send file…")
                Accessible.description: qsTr("Sends a file to the other computer. It is saved in its Remvanta folder in Downloads.")
                onClicked: sendDialog.open()
            }
            Button {
                visible: window.live && window.session.trust !== "verified"
                text: qsTr("Compare codes…")
                onClicked: compare.open()
            }
            Button { visible: window.session.state !== "ended"; text: qsTr("End session"); onClicked: core.end(window.sessionId) }
        }
    }

    // The files of this session, under the remote screen.
    footer: ToolBar {
        visible: window.transfers.length > 0 || !!window.session.file_note
        height: visible ? implicitHeight : 0
        ColumnLayout {
            anchors.fill: parent; anchors.leftMargin: 12; anchors.rightMargin: 8
            spacing: 4
            Label { textFormat: Text.PlainText; visible: !!window.session.file_note; text: window.session.file_note || ""; Layout.fillWidth: true; elide: Text.ElideRight }
            Repeater {
                model: window.transfers
                RowLayout {
                    id: fileRow
                    required property var modelData
                    readonly property bool open: modelData.state === "offered" || modelData.state === "active"
                    spacing: 10
                    Label { textFormat: Text.PlainText; text: fileRow.modelData.name; font.bold: true; elide: Text.ElideMiddle; Layout.maximumWidth: 320 }
                    Label { textFormat: Text.PlainText; text: core.fileStatus(fileRow.modelData, window.session.peer_name || ""); opacity: 0.75; Layout.fillWidth: true; elide: Text.ElideRight }
                    ProgressBar {
                        visible: fileRow.modelData.state === "active" && fileRow.modelData.size > 0
                        from: 0; to: Math.max(1, fileRow.modelData.size); value: fileRow.modelData.done
                        Layout.preferredWidth: 120
                        Accessible.name: qsTr("Progress of %1").arg(fileRow.modelData.name)
                    }
                    Button {
                        visible: fileRow.modelData.state === "offered" && fileRow.modelData.receiving
                        text: qsTr("Decline"); onClicked: core.cancelFile(window.sessionId, fileRow.modelData.id)
                    }
                    Button {
                        visible: fileRow.modelData.state === "offered" && fileRow.modelData.receiving
                        text: qsTr("Save"); onClicked: core.acceptFile(window.sessionId, fileRow.modelData.id)
                    }
                    Button {
                        visible: fileRow.open && !(fileRow.modelData.state === "offered" && fileRow.modelData.receiving)
                        text: qsTr("Cancel"); onClicked: core.cancelFile(window.sessionId, fileRow.modelData.id)
                    }
                    Button {
                        visible: fileRow.modelData.state === "done" && fileRow.modelData.receiving && fileRow.modelData.path !== ""
                        text: qsTr("Open folder"); onClicked: core.showFile(fileRow.modelData.path)
                    }
                }
            }
            Button { flat: true; text: qsTr("Clear finished"); onClicked: core.clearFinishedFiles(window.sessionId) }
        }
    }

    Rectangle {
        anchors.fill: parent
        color: "black"
        RemoteScreen {
            id: screen
            anchors.fill: parent
            bridge: core
            sessionId: window.sessionId
            control: window.canControl && window.session.state === "connected"
            focus: true
            Accessible.role: Accessible.Graphic
            Accessible.name: qsTr("Screen of %1").arg(window.session.peer_name || qsTr("the remote computer"))
        }
        // What is happening, when there is no live picture to look at.
        Rectangle {
            visible: window.session.state !== "connected" || !screen.hasPicture
            anchors.centerIn: parent
            width: Math.min(parent.width - 40, 460); height: message.implicitHeight + 40
            radius: Theme.radius
            color: Qt.rgba(0, 0, 0, 0.72)
            ColumnLayout {
                id: message
                anchors.centerIn: parent
                width: parent.width - 40
                spacing: Theme.gap
                BusyIndicator { Layout.alignment: Qt.AlignHCenter; running: visible; visible: window.session.state !== "ended" }
                Label {
                    textFormat: Text.PlainText
                    Layout.fillWidth: true; horizontalAlignment: Text.AlignHCenter; wrapMode: Text.WordWrap; color: "white"
                    Accessible.role: Accessible.AlertMessage
                    text: window.session.state === "requested" ? qsTr("Waiting for someone at %1 to allow it…").arg(window.session.peer_name || qsTr("that computer"))
                        : window.session.state === "connecting" ? qsTr("Connecting securely…")
                        : window.session.state === "reconnecting" ? qsTr("The connection dropped. Trying again…")
                        : window.session.state === "ended" ? core.endText(window.session)
                        : qsTr("Waiting for the first picture…")
                }
                Button { visible: window.session.state === "ended"; text: qsTr("Close"); Layout.alignment: Qt.AlignHCenter; onClicked: window.close() }
            }
        }
    }

    Dialog {
        id: compare
        anchors.centerIn: parent
        width: 460
        modal: true
        title: qsTr("Compare codes with %1").arg(window.session.peer_name || "")
        ColumnLayout {
            anchors.fill: parent
            spacing: Theme.gap
            Label {
                textFormat: Text.PlainText
                Layout.fillWidth: true; wrapMode: Text.WordWrap
                text: qsTr("Ask the person at %1 to open This computer in Remvanta and read you the verification code, by phone or face to face. It should be this:").arg(window.session.peer_name || qsTr("that computer"))
            }
            Label {
                textFormat: Text.PlainText
                Layout.alignment: Qt.AlignHCenter
                text: window.session.verification_code || ""
                font.family: "monospace"; font.pixelSize: 22; font.bold: true
                Accessible.name: qsTr("Verification code %1").arg((window.session.verification_code || "").split("").join(" "))
            }
            Label {
                Layout.fillWidth: true; wrapMode: Text.WordWrap; opacity: 0.75
                text: qsTr("The connection is already encrypted. Comparing the code proves that the encryption ends at that computer and nowhere else. You only need to do it once for each device.")
            }
            Label {
                textFormat: Text.PlainText
                visible: window.session.key_protection === "software"
                Layout.fillWidth: true; wrapMode: Text.WordWrap; opacity: 0.75
                text: qsTr("That computer keeps its device key in a file that only its user account can read, not in secure hardware.")
            }
        }
        footer: DialogButtonBox {
            Button { text: qsTr("They do not match"); DialogButtonBox.buttonRole: DialogButtonBox.DestructiveRole; onClicked: { core.end(window.sessionId); compare.close() } }
            Button { text: qsTr("Not now"); DialogButtonBox.buttonRole: DialogButtonBox.RejectRole }
            Button { text: qsTr("They match"); DialogButtonBox.buttonRole: DialogButtonBox.AcceptRole }
        }
        onAccepted: core.verifyPeer(window.session.peer_device_id)
    }
}
