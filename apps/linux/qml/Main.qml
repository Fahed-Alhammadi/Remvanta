import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Remvanta

ApplicationWindow {
    id: window
    width: 920; height: 620
    minimumWidth: 720; minimumHeight: 480
    visibility: startInBackground ? Window.Minimized : Window.Windowed
    title: devBuild ? "Remvanta Dev" : "Remvanta"

    property string pane: "devices"
    readonly property bool ready: core.loaded && core.state.server !== "" && core.state.enrolled && core.state.signed_in
    property var sessionWindows: ({})

    Component.onCompleted: {
        const wanted = core.devOption("OPEN_PANE")
        if (wanted !== "") pane = wanted
    }

    // A session this computer controls gets its own window.
    Component { id: sessionWindow; SessionWindow {} }
    Connections {
        target: core
        function onControllerSessionOpened(id) {
            const opened = sessionWindow.createObject(null, { sessionId: id })
            window.sessionWindows[id] = opened
            opened.closing.connect(function () { delete window.sessionWindows[id]; opened.destroy() })
        }
        function onDevicesChanged() {
            const wanted = core.devOption("AUTOCONNECT")
            if (wanted === "" || window.autoConnected) return
            for (const device of core.devices) {
                if (device.id === wanted && device.status === "ONLINE") {
                    window.autoConnected = true
                    core.connectTo(wanted, core.devOption("AUTOCONTROL") === "1")
                }
            }
        }
        // Test hook (development builds only): turns this computer's unattended switch on
        // without the confirmation a person gets.
        function onStateChanged() {
            // Test hook: the line from the console, as typing it on the first page and pressing the button does.
            if (core.devOption("AUTOJOIN") !== "" && core.loaded && core.state.server === "" && !window.joinSent) {
                window.joinSent = true
                core.setServer(core.devOption("AUTOJOIN"))
            }
            if (core.devOption("AUTOSTART_OFF") === "1") core.setAutostart(false)
            if (core.devOption("UNATTENDED") === "1" && core.state.enrolled && core.state.hosting && !core.state.unattended && !window.unattendedSet) {
                window.unattendedSet = true
                core.setUnattended(true)
            }
        }
        function onRequestsChanged() {
            if (core.devOption("AUTOAPPROVE") === "1" && core.requests.length > 0) core.decide(core.requests[0].session_id, true, false)
        }
    }
    property bool autoConnected: false
    property bool unattendedSet: false
    property bool joinSent: false

    // The question, and the banner while someone is connected. Both belong to the computer, not to this window.
    ConsentWindow {}
    BannerWindow {}

    // Quitting while a session runs ends it, so ask first.
    onClosing: function (close) {
        if (core.hostSessions.length > 0 || Object.keys(sessionWindows).length > 0) {
            close.accepted = false
            quitDialog.open()
        }
    }
    Dialog {
        id: quitDialog
        anchors.centerIn: parent
        modal: true
        title: qsTr("Quit Remvanta and end the session?")
        standardButtons: Dialog.Cancel | Dialog.Ok
        Label { text: qsTr("A session is in progress. Quitting ends it.") }
        // exit, not quit: quit would ask this window again.
        onAccepted: Qt.exit(0)
    }

    RowLayout {
        anchors.fill: parent
        spacing: 0

        // ------------------------------------------------------------ sidebar
        Rectangle {
            Layout.fillHeight: true
            Layout.preferredWidth: 200
            color: Qt.tint(palette.window, Qt.rgba(palette.windowText.r, palette.windowText.g, palette.windowText.b, 0.04))
            ColumnLayout {
                anchors.fill: parent
                anchors.margins: 10
                spacing: 4
                Repeater {
                    model: [
                        { key: "devices", label: qsTr("Devices") },
                        { key: "thisComputer", label: qsTr("This computer") },
                        { key: "settings", label: qsTr("Settings") },
                    ]
                    delegate: ItemDelegate {
                        id: tab
                        required property var modelData
                        Layout.fillWidth: true
                        text: modelData.label
                        highlighted: window.pane === modelData.key
                        background: Rectangle {
                            radius: 6
                            color: tab.highlighted ? palette.highlight : tab.hovered || tab.visualFocus ? Qt.rgba(palette.windowText.r, palette.windowText.g, palette.windowText.b, 0.07) : "transparent"
                        }
                        contentItem: Label {
                            text: tab.text; leftPadding: 4
                            color: tab.highlighted ? palette.highlightedText : palette.windowText
                            opacity: tab.enabled ? 1 : 0.45
                            verticalAlignment: Text.AlignVCenter
                        }
                        enabled: core.loaded && core.state.server !== ""
                        onClicked: window.pane = modelData.key
                        Accessible.role: Accessible.PageTab
                    }
                }
                Item { Layout.fillHeight: true }
                Label {
                    textFormat: Text.PlainText
                    visible: core.loaded && core.state.server !== ""
                    text: core.state.organization || ""
                    font.bold: true
                    Layout.leftMargin: 6
                }
                StatusDot {
                    visible: core.loaded && core.state.server !== ""
                    Layout.leftMargin: 6; Layout.bottomMargin: 4
                    text: core.state.online ? qsTr("Connected to your server") : core.state.enrolled ? qsTr("Not connected") : qsTr("Not added yet")
                    kind: core.state.online ? "good" : "off"
                }
            }
        }
        Rectangle { Layout.fillHeight: true; Layout.preferredWidth: 1; color: Qt.rgba(palette.windowText.r, palette.windowText.g, palette.windowText.b, 0.10) }

        // ------------------------------------------------------------ content
        ColumnLayout {
            Layout.fillWidth: true; Layout.fillHeight: true
            spacing: 0

            // A new version is downloaded and checked: offer the restart, never do it unasked.
            Rectangle {
                visible: core.update.state === "ready"
                Layout.fillWidth: true
                implicitHeight: updateRow.implicitHeight + 16
                color: Qt.rgba(Theme.good.r, Theme.good.g, Theme.good.b, 0.14)
                RowLayout {
                    id: updateRow
                    anchors.fill: parent; anchors.margins: 8; anchors.leftMargin: 16
                    Label { text: qsTr("Version %1 of Remvanta is ready. Open sessions end when it restarts.").arg(core.update.version || ""); Layout.fillWidth: true; wrapMode: Text.WordWrap }
                    Button { text: qsTr("Restart to update"); onClicked: core.restartToUpdate() }
                }
            }

            // What went wrong, where the person is looking.
            Rectangle {
                visible: core.errorText !== ""
                Layout.fillWidth: true
                implicitHeight: errorRow.implicitHeight + 16
                color: Qt.rgba(Theme.bad.r, Theme.bad.g, Theme.bad.b, 0.14)
                RowLayout {
                    id: errorRow
                    anchors.fill: parent; anchors.margins: 8; anchors.leftMargin: 16
                    Label { text: core.errorText; Layout.fillWidth: true; wrapMode: Text.WordWrap; Accessible.role: Accessible.AlertMessage }
                    Button { text: qsTr("Dismiss"); flat: true; onClicked: core.clearError() }
                }
            }

            Loader {
                Layout.fillWidth: true; Layout.fillHeight: true
                sourceComponent: core.failed ? broken : !core.loaded ? blank : core.state.server === "" ? setup
                    : window.pane === "thisComputer" ? thisComputerPage : window.pane === "settings" ? settingsPage : devicesPage
            }
        }
    }

    Component { id: blank; Item {} }
    Component { id: devicesPage; DevicesPage { onOpenPane: function (name) { window.pane = name } } }
    Component { id: thisComputerPage; ThisComputerPage {} }
    Component { id: settingsPage; SettingsPage {} }
    Component {
        id: broken
        Item {
            Label { anchors.centerIn: parent; width: 420; wrapMode: Text.WordWrap; horizontalAlignment: Text.AlignHCenter
                text: qsTr("Remvanta could not start its core. Install Remvanta again.") }
        }
    }

    // First start: which server?
    Component {
        id: setup
        Item {
            ColumnLayout {
                anchors.centerIn: parent
                width: 420
                spacing: Theme.gap
                Image { source: "qrc:/qt/qml/Remvanta/resources/remvanta.svg"; sourceSize: Qt.size(64, 64); Layout.alignment: Qt.AlignHCenter; Accessible.ignored: true }
                Label { text: qsTr("Add this computer to Remvanta"); font.pixelSize: 22; font.bold: true; Layout.alignment: Qt.AlignHCenter }
                Label {
                    textFormat: Text.PlainText
                    text: qsTr("In your Remvanta console choose Add a computer, copy the line it shows and paste it here. People in this computer's group can then connect when nobody is here. To only use other computers from this one, type just the server's address.")
                    wrapMode: Text.WordWrap; horizontalAlignment: Text.AlignHCenter; Layout.fillWidth: true; opacity: 0.8
                }
                TextField {
                    id: address
                    Layout.fillWidth: true
                    placeholderText: "https://remvanta.example.com#ABCD-EFGH-2345-QRST-UVWX"
                    inputMethodHints: Qt.ImhNoAutoUppercase | Qt.ImhNoPredictiveText
                    Accessible.name: qsTr("Line from the console, or the server's address")
                    focus: true
                    onAccepted: if (text.trim() !== "") core.setServer(text)
                }
                Button {
                    text: qsTr("Continue")
                    highlighted: true
                    enabled: address.text.trim() !== ""
                    Layout.alignment: Qt.AlignRight
                    onClicked: core.setServer(address.text)
                }
            }
        }
    }
}
