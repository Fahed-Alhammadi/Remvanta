pragma Singleton
import QtQuick

// The brand's own colours and the few sizes every page shares. Everything else follows
// the desktop's palette, so the app is light or dark with the system.
QtObject {
    readonly property color graphite: "#171B22"
    readonly property color graphiteRaised: "#2A313C"
    readonly property color silver: "#9CA3AF"
    readonly property color good: "#2E9E5B"
    readonly property color warn: "#C77700"
    readonly property color bad: "#D64545"
    readonly property color accent: "#2563EB"
    readonly property int gap: 12
    readonly property int pageWidth: 620
    readonly property int radius: 10
}
