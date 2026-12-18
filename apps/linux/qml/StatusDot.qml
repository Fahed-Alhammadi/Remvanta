import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// A coloured dot with its meaning in words. The words carry the meaning; the colour helps.
RowLayout {
    id: root
    property string text
    property string kind: "off"   // good, warn, bad, off
    spacing: 6
    Rectangle {
        implicitWidth: 9; implicitHeight: 9; radius: 5
        color: root.kind === "good" ? Theme.good : root.kind === "warn" ? Theme.warn : root.kind === "bad" ? Theme.bad : palette.mid
    }
    Label { text: root.text; opacity: 0.85 }
}
