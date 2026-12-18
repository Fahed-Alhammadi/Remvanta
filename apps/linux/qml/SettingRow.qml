import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// One row of a card: a title, an optional line under it, and whatever sits on the right.
// With `link` set it is a button that opens something (a page inside the app, or the browser).
ItemDelegate {
    id: root
    property string title
    property string detail
    property string value
    property string link: ""        // "", "page" or "browser"
    property bool divider: true
    default property alias trailing: trailingBox.data
    Layout.fillWidth: true
    implicitHeight: Math.max(48, body.implicitHeight + 20)
    hoverEnabled: link !== ""
    rightPadding: 14
    enabled: true
    Accessible.name: title + (value ? ", " + value : "")
    Accessible.description: detail
    Accessible.role: link !== "" ? Accessible.Button : Accessible.StaticText
    background: Rectangle {
        color: root.link !== "" && (root.hovered || root.visualFocus) ? Qt.rgba(palette.windowText.r, palette.windowText.g, palette.windowText.b, 0.06) : "transparent"
        radius: Theme.radius
        Rectangle {
            visible: root.divider
            anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right; anchors.leftMargin: 14
            height: 1
            color: Qt.rgba(palette.windowText.r, palette.windowText.g, palette.windowText.b, 0.08)
        }
    }
    contentItem: RowLayout {
        id: body
        spacing: Theme.gap
        ColumnLayout {
            Layout.fillWidth: true
            Layout.leftMargin: 6
            spacing: 2
            Label { text: root.title; Layout.fillWidth: true; wrapMode: Text.WordWrap }
            Label { text: root.detail; visible: text !== ""; opacity: 0.7; Layout.fillWidth: true; wrapMode: Text.WordWrap; font.pixelSize: 12 }
        }
        Label { text: root.value; visible: text !== ""; opacity: 0.7 }
        RowLayout { id: trailingBox; spacing: 8; visible: children.length > 0 }
        Label {
            visible: root.link !== ""
            text: root.link === "browser" ? "↗" : "›"
            opacity: 0.5
            font.pixelSize: 16
            Accessible.ignored: true
        }
    }
}
