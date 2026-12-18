import QtQuick
import QtQuick.Layouts

// A group of rows on a slightly raised surface.
Rectangle {
    id: root
    default property alias content: column.data
    Layout.fillWidth: true
    implicitHeight: column.implicitHeight
    radius: Theme.radius
    color: Qt.tint(palette.window, Qt.rgba(palette.windowText.r, palette.windowText.g, palette.windowText.b, 0.05))
    border.color: Qt.rgba(palette.windowText.r, palette.windowText.g, palette.windowText.b, 0.10)
    ColumnLayout {
        id: column
        anchors.left: parent.left; anchors.right: parent.right
        spacing: 0
    }
}
