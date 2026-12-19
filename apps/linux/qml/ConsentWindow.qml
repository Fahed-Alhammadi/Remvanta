import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Remvanta

// The question a person at this computer answers before anything is shared.
Window {
    id: window
    readonly property var request: core.requests.length > 0 ? core.requests[0] : ({})
    readonly property bool asksControl: (request.capabilities || []).indexOf("control") >= 0
    readonly property bool asksClipboard: (request.capabilities || []).indexOf("clipboard") >= 0
    readonly property bool asksFiles: (request.capabilities || []).indexOf("files") >= 0
    readonly property bool asksAudio: (request.capabilities || []).indexOf("audio") >= 0
    property int secondsLeft: 60
    visible: core.requests.length > 0
    width: 480; height: body.implicitHeight + 44
    minimumWidth: width; maximumWidth: width
    flags: Qt.Dialog | Qt.WindowStaysOnTopHint | Qt.CustomizeWindowHint | Qt.WindowTitleHint
    title: qsTr("Connection request")
    color: palette.window

    // Every request starts with nothing ticked: a tick given to one person is not given to the next.
    onRequestChanged: { allowControl.checked = false; allowClipboard.checked = false; allowFiles.checked = false; allowAudio.checked = false; secondsLeft = core.secondsLeft(request) }
    onVisibleChanged: if (visible) { raise(); requestActivate(); decline.forceActiveFocus() }
    Timer { interval: 1000; running: window.visible; repeat: true; onTriggered: window.secondsLeft = core.secondsLeft(window.request) }

    ColumnLayout {
        id: body
        anchors.left: parent.left; anchors.right: parent.right; anchors.top: parent.top
        anchors.margins: 22
        spacing: 14
        RowLayout {
            spacing: 14
            Image { source: "qrc:/qt/qml/Remvanta/resources/remvanta.svg"; sourceSize: Qt.size(44, 44); Accessible.ignored: true }
            ColumnLayout {
                Layout.fillWidth: true; spacing: 3
                Label {
                    textFormat: Text.PlainText
                    Layout.fillWidth: true; wrapMode: Text.WordWrap; font.pixelSize: 17; font.bold: true
                    text: qsTr("%1 wants to see this computer").arg(window.request.user_name || qsTr("Someone"))
                    Accessible.role: Accessible.Heading
                }
                Label {
                    textFormat: Text.PlainText
                    text: (window.request.controller_platform === "browser"
                           ? qsTr("From a web browser, “%1”. A browser can only watch.") : qsTr("From the device “%1”")).arg(window.request.controller_name || "")
                    opacity: 0.75
                    Layout.fillWidth: true
                    wrapMode: Text.WordWrap
                }
            }
        }
        Label { text: qsTr("They will see everything on this computer's screen."); Layout.fillWidth: true; wrapMode: Text.WordWrap }
        CheckBox {
            id: allowControl
            visible: window.asksControl
            text: qsTr("Also let them use the mouse and keyboard")
            Accessible.description: qsTr("Leave this off to let them watch only.")
        }
        CheckBox {
            id: allowClipboard
            visible: window.asksClipboard
            text: qsTr("Also let them use the clipboard")
            Accessible.description: qsTr("They can put text on this computer's clipboard and take the text that is on it, each time they choose to.")
        }
        CheckBox {
            id: allowFiles
            visible: window.asksFiles
            text: qsTr("Also let them send files to this computer")
            Accessible.description: qsTr("Files go to the Remvanta folder in Downloads and never replace a file. They cannot take files from this computer; you can send them one from the banner.")
        }
        CheckBox {
            id: allowAudio
            visible: window.asksAudio
            text: qsTr("Also let them hear this computer's sound")
            Accessible.description: qsTr("They hear what this computer plays, for as long as the session lasts. The microphone is not used.")
        }
        Label {
            Layout.fillWidth: true; wrapMode: Text.WordWrap; opacity: 0.75
            text: qsTr("A banner stays on screen while they are connected, and you can stop at any time.")
        }
        RowLayout {
            Label { text: window.secondsLeft > 0 ? qsTr("This request ends in %1 s").arg(window.secondsLeft) : qsTr("This request has ended"); opacity: 0.75; Layout.fillWidth: true }
            // Declining is the default: it has the focus, and Escape declines.
            Button { id: decline; text: qsTr("Decline"); highlighted: true; onClicked: core.decide(window.request.session_id, false, false) }
            Button { text: qsTr("Allow"); enabled: window.secondsLeft > 0; onClicked: core.decide(window.request.session_id, true, allowControl.checked, window.asksClipboard && allowClipboard.checked, window.asksFiles && allowFiles.checked, window.asksAudio && allowAudio.checked) }
        }
    }
    Shortcut { sequence: "Escape"; onActivated: core.decide(window.request.session_id, false, false) }
    // Closing the question is the same as declining it.
    onClosing: function (close) { if (core.requests.length > 0) core.decide(window.request.session_id, false, false) }
}
