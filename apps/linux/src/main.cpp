#include <QGuiApplication>
#include <QIcon>
#include <QQmlApplicationEngine>
#include <QQmlContext>
#include <QQuickStyle>
#include <QSocketNotifier>

#include <csignal>
#include <sys/socket.h>
#include <unistd.h>

#include "Core.h"

namespace {
int quitPipe[2] = {-1, -1};

// Runs inside a signal: only writes one byte. The event loop does the rest.
void onQuitSignal(int) {
    const char byte = 1;
    [[maybe_unused]] const ssize_t written = ::write(quitPipe[0], &byte, 1);
}

/// Logging out, a shutdown, or `kill` end the app the same way as Quit does, so that an open
/// session is ended properly and the other computer is told.
void quitOnSignals(QCoreApplication &app) {
    if (::socketpair(AF_UNIX, SOCK_STREAM, 0, quitPipe) != 0) return;
    auto *notifier = new QSocketNotifier(quitPipe[1], QSocketNotifier::Read, &app);
    QObject::connect(notifier, &QSocketNotifier::activated, &app, [notifier] {
        notifier->setEnabled(false);
        // exit, not quit: quit would first ask the windows, and the main window asks the person.
        QCoreApplication::exit(0);
    });
    for (const int signal : {SIGTERM, SIGINT, SIGHUP}) std::signal(signal, onQuitSignal);
}
}  // namespace

int main(int argc, char *argv[]) {
    QGuiApplication app(argc, argv);
    // The names decide where settings and the device key are kept.
    QCoreApplication::setOrganizationName(QStringLiteral("Remvanta"));
#ifdef REMVANTA_DEV
    QCoreApplication::setApplicationName(QStringLiteral("Remvanta Dev"));
    // A test of updates reads which version is the one that started.
    fprintf(stderr, "started Remvanta Dev %s\n", REMVANTA_APP_VERSION);
#else
    QCoreApplication::setApplicationName(QStringLiteral("Remvanta"));
#endif
    QCoreApplication::setApplicationVersion(QStringLiteral(REMVANTA_APP_VERSION));
    QGuiApplication::setDesktopFileName(QStringLiteral("io.remvanta.desktop"));
    QGuiApplication::setWindowIcon(QIcon(QStringLiteral(":/qt/qml/Remvanta/resources/remvanta.svg")));
    // Closing the main window does not stop this computer from being reachable while someone is connected.
    QGuiApplication::setQuitOnLastWindowClosed(true);
    QQuickStyle::setStyle(QStringLiteral("Fusion"));

    quitOnSignals(app);

    Core core;
    QQmlApplicationEngine engine;
    engine.rootContext()->setContextProperty(QStringLiteral("core"), &core);
    // Started by the system at sign-in: the window stays out of the way until it is wanted.
    engine.rootContext()->setContextProperty(QStringLiteral("startInBackground"), app.arguments().contains(QStringLiteral("--background")));
#ifdef REMVANTA_DEV
    engine.rootContext()->setContextProperty(QStringLiteral("devBuild"), true);
#else
    engine.rootContext()->setContextProperty(QStringLiteral("devBuild"), false);
#endif
    QObject::connect(&engine, &QQmlApplicationEngine::objectCreationFailed, &app, [] { QCoreApplication::exit(1); }, Qt::QueuedConnection);
    engine.loadFromModule("Remvanta", "Main");
    return app.exec();
}
