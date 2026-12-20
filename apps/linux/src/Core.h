// The app's one object between the Rust core and the windows.
//
// The core runs on its own threads and speaks JSON (docs/core-interface.md). Everything here
// lives on the GUI thread: events are handed over with a queued call, and the newest picture
// of each session is kept behind a lock for RemoteScreen to draw.
#pragma once

#include <QHash>
#include <QSet>
#include <QImage>
#include <QJsonObject>
#include <QMutex>
#include <QObject>
#include <QVariantList>
#include <QVariantMap>
#include <QtQml/qqmlregistration.h>

struct RemvantaEngine;

class Core : public QObject {
    Q_OBJECT
    QML_ELEMENT
    QML_UNCREATABLE("The app has one core.")
    Q_PROPERTY(QVariantMap state READ state NOTIFY stateChanged)
    Q_PROPERTY(bool loaded READ loaded NOTIFY stateChanged)
    Q_PROPERTY(QVariantList devices READ devices NOTIFY devicesChanged)
    Q_PROPERTY(bool devicesLoaded READ devicesLoaded NOTIFY devicesChanged)
    Q_PROPERTY(QVariantList requests READ requests NOTIFY requestsChanged)
    Q_PROPERTY(QVariantList hostSessions READ hostSessions NOTIFY sessionsChanged)
    Q_PROPERTY(QString errorText READ errorText NOTIFY errorChanged)
    Q_PROPERTY(bool signingIn READ signingIn NOTIFY busyChanged)
    Q_PROPERTY(bool enrolling READ enrolling NOTIFY busyChanged)
    Q_PROPERTY(bool needsEnrollmentCode READ needsEnrollmentCode NOTIFY busyChanged)
    Q_PROPERTY(bool failed READ failed CONSTANT)
    Q_PROPERTY(QString appVersion READ appVersion CONSTANT)
    // Where this app's own update stands: state, version, notes, error, automatic.
    Q_PROPERTY(QVariantMap update READ update NOTIFY updateChanged)
    // False in a development build, which never updates itself.
    Q_PROPERTY(bool updatesSupported READ updatesSupported CONSTANT)
    Q_PROPERTY(bool autostartSupported READ autostartSupported CONSTANT)
    Q_PROPERTY(bool autostart READ autostart NOTIFY autostartChanged)
    Q_PROPERTY(QString computerName READ computerName CONSTANT)
    Q_PROPERTY(QString screenPermission READ screenPermission NOTIFY permissionsChanged)
    Q_PROPERTY(QString controlPermission READ controlPermission NOTIFY permissionsChanged)

public:
    explicit Core(QObject *parent = nullptr);
    ~Core() override;

    QVariantMap state() const { return m_state; }
    QVariantMap update() const { return m_update; }
    bool updatesSupported() const { return m_updates; }
    bool autostartSupported() const;
    bool autostart() const;
    bool loaded() const { return m_loaded; }
    QVariantList devices() const { return m_devices; }
    bool devicesLoaded() const { return m_devicesLoaded; }
    QVariantList requests() const { return m_requests; }
    QVariantList hostSessions() const;
    QString errorText() const { return m_error; }
    bool signingIn() const { return m_signingIn; }
    bool enrolling() const { return m_enrolling; }
    bool needsEnrollmentCode() const { return m_needsCode; }
    bool failed() const { return m_engine == nullptr; }
    QString appVersion() const;
    QString computerName() const;
    QString screenPermission() const;
    QString controlPermission() const;

    Q_INVOKABLE void setServer(const QString &url);
    Q_INVOKABLE void forgetServer();
    Q_INVOKABLE void signIn();
    Q_INVOKABLE void signOut();
    Q_INVOKABLE void addThisComputer(const QString &name);
    Q_INVOKABLE void enroll(const QString &code, const QString &name);
    Q_INVOKABLE void removeThisComputer();
    Q_INVOKABLE void refreshDevices();
    Q_INVOKABLE void connectTo(const QString &deviceId, bool control, bool unattended = false, bool clipboard = false, bool files = false,
                               bool audio = false);
    Q_INVOKABLE void decide(const QString &sessionId, bool approve, bool control, bool clipboard = false, bool files = false, bool audio = false);
    // Stop or resume playing the other computer's sound on this one.
    Q_INVOKABLE void setMuted(const QString &sessionId, bool muted);
    // Files: the person chooses each one that leaves this computer.
    Q_INVOKABLE void sendFile(const QString &sessionId, const QUrl &file);
    Q_INVOKABLE void acceptFile(const QString &sessionId, const QString &transferId);
    Q_INVOKABLE void cancelFile(const QString &sessionId, const QString &transferId);
    Q_INVOKABLE void clearFinishedFiles(const QString &sessionId);
    Q_INVOKABLE void showFile(const QString &path);
    Q_INVOKABLE QString fileStatus(const QVariantMap &transfer, const QString &peerName) const;
    // Watch another screen of the other computer (an id from the session's "displays").
    Q_INVOKABLE void selectDisplay(const QString &sessionId, const QString &displayId);
    // Clipboard text moves only when the person chooses one of these.
    Q_INVOKABLE void clipboardSend(const QString &sessionId);
    Q_INVOKABLE void clipboardFetch(const QString &sessionId);
    Q_INVOKABLE void end(const QString &sessionId);
    Q_INVOKABLE void endAllHostSessions();
    Q_INVOKABLE void verifyPeer(const QString &deviceId);
    Q_INVOKABLE void setHosting(bool enabled);
    Q_INVOKABLE void setUnattended(bool enabled);
    Q_INVOKABLE void checkForUpdates();
    Q_INVOKABLE void setAutomaticUpdates(bool enabled);
    /// Whether Remvanta starts when this user signs in to the computer. Takes effect once the computer is added.
    Q_INVOKABLE void setAutostart(bool enabled);
    // Puts the downloaded version in place and starts the app again.
    Q_INVOKABLE void restartToUpdate();
    Q_INVOKABLE void openReleasePage();
    Q_INVOKABLE void clearError();
    Q_INVOKABLE void refreshPermissions() { emit permissionsChanged(); }
    Q_INVOKABLE void copy(const QString &text);
    /// A text that ships inside the app: "LICENSE.txt", "CHANGELOG.md" or "third-party.txt".
    Q_INVOKABLE QString legalText(const QString &name) const;

    /// A test option of a development build (an environment variable). Empty in a release build.
    Q_INVOKABLE QString devOption(const QString &name) const;

    /// One session as the windows show it. Empty when it is unknown.
    Q_INVOKABLE QVariantMap session(const QString &sessionId) const { return m_sessions.value(sessionId); }
    Q_INVOKABLE QString trustText(const QVariantMap &session) const;
    Q_INVOKABLE QString routeText(const QVariantMap &session) const;
    Q_INVOKABLE QString endText(const QVariantMap &session) const;
    Q_INVOKABLE QString deviceStatus(const QVariantMap &device) const;
    Q_INVOKABLE int secondsLeft(const QVariantMap &request) const;

    /// Mouse and keyboard for the remote computer (contracts/control.md).
    void input(const QString &sessionId, const QJsonObject &event);
    /// The newest picture of a session. Called by RemoteScreen on the GUI thread.
    QImage image(const QString &sessionId);

signals:
    void stateChanged();
    void devicesChanged();
    void requestsChanged();
    void sessionsChanged();
    void sessionChanged(const QString &sessionId);
    void errorChanged();
    void busyChanged();
    void permissionsChanged();
    void updateChanged();
    void autostartChanged();
    /// A session this computer controls has started: open its window.
    void controllerSessionOpened(const QString &sessionId);
    void frameReady(const QString &sessionId);

private:
    void send(const QJsonObject &command);
    void handle(const QJsonObject &event);
    /// Writes or removes the entry that starts the app at sign-in, to fit the switch and whether this computer is added.
    void applyAutostart();
    static void onEvent(void *context, const char *json);
    static void onFrame(void *context, const unsigned char *sessionId, unsigned width, unsigned height, const unsigned char *bgra, unsigned stride);

    RemvantaEngine *m_engine = nullptr;
    QVariantMap m_state;
    QVariantMap m_update;
    bool m_updates = false;
    // The person chose "Restart to update": start again once the new version is in place.
    bool m_restartForUpdate = false;
    bool m_loaded = false;
    QVariantList m_devices;
    bool m_devicesLoaded = false;
    QVariantList m_requests;
    QHash<QString, QVariantMap> m_sessions;
    QString m_error;
    bool m_signingIn = false;
    bool m_enrolling = false;
    bool m_needsCode = false;

    QMutex m_frameLock;
    QHash<QString, QImage> m_frames;
    /// Sessions that ended: their late pictures are ignored. Ids only, never pictures.
    QSet<QString> m_framesEnded;
    QHash<QString, bool> m_framePending;
};
