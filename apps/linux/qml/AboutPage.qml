import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Remvanta

// About Remvanta: the brand panel, then Support, Project and Legal. A row whose destination
// does not exist yet is not shown.
StackView {
    id: about
    signal back()
    initialItem: main

    // A row without a destination is not shown.
    readonly property string helpUrl: "https://github.com/Fahed-Alhammadi/Remvanta#readme"
    readonly property string feedbackUrl: "https://github.com/Fahed-Alhammadi/Remvanta/issues"
    readonly property string websiteUrl: "https://fahed-alhammadi.github.io/Remvanta/"
    readonly property string sourceUrl: "https://github.com/Fahed-Alhammadi/Remvanta"
    readonly property string privacyUrl: "https://fahed-alhammadi.github.io/Remvanta/privacy.html"
    property bool copied: false

    Component {
        id: textPage
        ScrollView {
            id: scroll
            property string title
            property string file
            contentWidth: availableWidth
            ColumnLayout {
                width: Math.min(scroll.availableWidth - 40, Theme.pageWidth + 40)
                x: Math.max(20, (scroll.availableWidth - width) / 2)
                y: 20
                RowLayout {
                    Button { text: "‹ " + qsTr("About"); flat: true; onClicked: about.pop() }
                    Label { text: scroll.title; font.pixelSize: 20; font.bold: true; Accessible.role: Accessible.Heading }
                }
                TextEdit {
                    Layout.fillWidth: true
                    readOnly: true; selectByMouse: true; wrapMode: TextEdit.Wrap
                    color: palette.windowText
                    font.family: scroll.file.endsWith(".txt") ? "monospace" : Qt.application.font.family
                    font.pixelSize: 13
                    text: core.legalText(scroll.file)
                    Accessible.name: scroll.title
                }
                Item { implicitHeight: 20 }
            }
        }
    }

    Component {
        id: main
        ScrollView {
            id: scroll
            contentWidth: availableWidth
            ColumnLayout {
                width: Math.min(scroll.availableWidth - 40, 600)
                x: Math.max(20, (scroll.availableWidth - width) / 2)
                y: 20
                spacing: 18

                RowLayout {
                    Button { text: "‹ " + qsTr("Settings"); flat: true; onClicked: about.back() }
                    Label { text: qsTr("About Remvanta"); font.pixelSize: 20; font.bold: true; Accessible.role: Accessible.Heading }
                }

                // The brand panel.
                Rectangle {
                    Layout.fillWidth: true
                    implicitHeight: panel.implicitHeight + 52
                    radius: 24
                    gradient: Gradient {
                        orientation: Gradient.Horizontal
                        GradientStop { position: 0; color: Theme.graphite }
                        GradientStop { position: 1; color: Theme.graphiteRaised }
                    }
                    // The mark itself, large and faint, as the panel's motif.
                    Image {
                        source: "qrc:/qt/qml/Remvanta/resources/remvanta.svg"
                        sourceSize: Qt.size(200, 200)
                        opacity: 0.05
                        x: parent.width - 236; y: (parent.height - 200) / 2
                        Accessible.ignored: true
                    }
                    ColumnLayout {
                        id: panel
                        anchors.centerIn: parent
                        width: parent.width - 40
                        spacing: 8
                        Image { source: "qrc:/qt/qml/Remvanta/resources/remvanta.svg"; sourceSize: Qt.size(72, 72); Layout.alignment: Qt.AlignHCenter; Accessible.ignored: true }
                        Label { text: "Remvanta"; color: "white"; font.pixelSize: 28; font.bold: true; Layout.alignment: Qt.AlignHCenter }
                        Label { text: qsTr("Your devices. Anywhere."); color: Theme.silver; Layout.alignment: Qt.AlignHCenter }
                        AbstractButton {
                            Layout.alignment: Qt.AlignHCenter
                            padding: 5; leftPadding: 12; rightPadding: 12
                            Accessible.name: qsTr("Version %1").arg(core.appVersion)
                            Accessible.description: qsTr("Copies the version")
                            onClicked: { core.copy(core.appVersion); about.copied = true; reset.restart() }
                            Timer { id: reset; interval: 2000; onTriggered: about.copied = false }
                            background: Rectangle { radius: height / 2; color: Theme.silver; border.width: parent.visualFocus ? 2 : 0; border.color: "white" }
                            contentItem: Label { text: about.copied ? qsTr("Copied") : qsTr("Version %1").arg(core.appVersion); color: Theme.graphite; font.pixelSize: 13 }
                        }
                        Label { text: qsTr("Developed by Fahed Alhammadi"); color: Theme.silver; font.pixelSize: 12; Layout.alignment: Qt.AlignHCenter }
                    }
                }

                ColumnLayout {
                    visible: about.helpUrl !== "" || about.feedbackUrl !== ""
                    spacing: 6
                    Label { text: qsTr("Support"); font.bold: true; Accessible.role: Accessible.Heading }
                    Card {
                        SettingRow { title: qsTr("Help and documentation"); link: "browser"; visible: about.helpUrl !== ""; onClicked: Qt.openUrlExternally(about.helpUrl) }
                        SettingRow { title: qsTr("Send feedback"); link: "browser"; visible: about.feedbackUrl !== ""; divider: false; onClicked: Qt.openUrlExternally(about.feedbackUrl) }
                    }
                }
                ColumnLayout {
                    spacing: 6
                    Label { text: qsTr("Project"); font.bold: true; Accessible.role: Accessible.Heading }
                    Card {
                        SettingRow { title: qsTr("Official website"); link: "browser"; visible: about.websiteUrl !== ""; onClicked: Qt.openUrlExternally(about.websiteUrl) }
                        SettingRow { title: qsTr("Source code"); link: "browser"; visible: about.sourceUrl !== ""; onClicked: Qt.openUrlExternally(about.sourceUrl) }
                        SettingRow { title: qsTr("What's new"); link: "page"; divider: false; onClicked: about.push(textPage, { title: qsTr("What's new"), file: "CHANGELOG.md" }) }
                    }
                }
                ColumnLayout {
                    spacing: 6
                    Label { text: qsTr("Legal"); font.bold: true; Accessible.role: Accessible.Heading }
                    Card {
                        SettingRow { title: qsTr("Privacy policy"); link: "browser"; visible: about.privacyUrl !== ""; onClicked: Qt.openUrlExternally(about.privacyUrl) }
                        SettingRow { title: qsTr("Software license"); value: "MIT"; link: "page"; onClicked: about.push(textPage, { title: qsTr("Software license"), file: "LICENSE.txt" }) }
                        SettingRow { title: qsTr("Third-party licenses"); link: "page"; divider: false; onClicked: about.push(textPage, { title: qsTr("Third-party licenses"), file: "third-party.txt" }) }
                    }
                }
                Label {
                    Layout.alignment: Qt.AlignHCenter
                    text: "© " + new Date().getFullYear() + " Fahed Alhammadi"
                    opacity: 0.7; font.pixelSize: 12
                }
                Item { implicitHeight: 12 }
            }
        }
    }
}
