#include "Core.h"

#include <QClipboard>
#include <QDateTime>
#include <QDesktopServices>
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QGuiApplication>
#include <QJsonArray>
#include <QJsonDocument>
#include <QLocale>
#include <QMutexLocker>
#include <QProcess>
#include <QSettings>
#include <QStandardPaths>
#include <QSysInfo>
#include <QUrl>
#include <QUuid>
#include <algorithm>

#include "remvanta_core.h"

namespace {
QString stateFolder() {
#ifdef REMVANTA_DEV
    // Only a development build can be pointed at another folder.
    const QString override = qEnvironmentVariable("REMVANTA_STATE_DIR");
    if (!override.isEmpty()) return override;
#endif
    return QStandardPaths::writableLocation(QStandardPaths::AppDataLocation);
}
}  // namespace

// Where files received in a session are saved: a folder of its own inside Downloads.
static QString receivedFolder() {
#ifdef REMVANTA_DEV
    // A test run keeps its files with its state, away from the real Downloads folder.
    const QString override = qEnvironmentVariable("REMVANTA_STATE_DIR");
    if (!override.isEmpty()) return QDir(override).filePath("Received");
    const QString name = QStringLiteral("Remvanta Dev");
#else
    const QString name = QStringLiteral("Remvanta");
#endif
    QString downloads = QStandardPaths::writableLocation(QStandardPaths::DownloadLocation);
    if (downloads.isEmpty()) downloads = QDir::home().filePath("Downloads");
    return QDir(downloads).filePath(name);
}

static QString fileError(const QString &code) {
    if (code == "not_allowed") return Core::tr("This session may not pass files.");
    if (code == "not_ready") return Core::tr("The connection is not ready yet. Try again in a moment.");
    if (code == "not_found" || code == "not_a_file" || code == "changed") return Core::tr("The file could not be read.");
    if (code == "bad_name") return Core::tr("The file's name cannot be used on the other computer.");
    if (code == "too_large") return Core::tr("The file is too large. 1 GB is the most.");
    if (code == "session_limit") return Core::tr("This session has reached its limit of 5 GB.");
    if (code == "busy") return Core::tr("Two files are already on their way. Wait for one to finish.");
    if (code == "disk") return Core::tr("The file could not be saved on the receiving computer.");
    if (code == "no_space") return Core::tr("The receiving computer does not have enough free space.");
    if (code == "checksum" || code == "bad_data") return Core::tr("The file arrived damaged and was removed.");
    if (code == "refused") return Core::tr("The other computer did not take the file.");
    return Core::tr("The file could not be sent.");
}

Core::Core(QObject *parent) : QObject(parent) {
    if (remvanta_abi_version() != REMVANTA_ABI_VERSION) return;
    const QString folder = stateFolder();
    QDir().mkpath(folder);
    QJsonObject config{
        {"state_dir", folder},
        {"platform", "linux"},
        {"os_version", QSysInfo::prettyProductName()},
        {"app_version", appVersion()},
        {"computer_name", computerName()},
        {"can_host", true},
        {"system_input", true},
        {"files_dir", receivedFolder()},
    };
#ifdef REMVANTA_DEV
    // A development build never updates itself. A test can point it at a feed of its own;
    // what that feed serves is still checked against the key in the core.
    const QString feed = qEnvironmentVariable("REMVANTA_UPDATE_FEED");
    if (!feed.isEmpty()) {
        config.insert("updates", true);
        config.insert("update_feed", feed);
        // A test signs with a key of its own. The core takes this only in its own debug build.
        const QString key = qEnvironmentVariable("REMVANTA_UPDATE_KEY");
        if (!key.isEmpty()) config.insert("update_key", key);
        m_updates = true;
    }
#else
    config.insert("updates", true);
    m_updates = true;
#endif
    m_engine = remvanta_engine_start(QJsonDocument(config).toJson(QJsonDocument::Compact).constData(), this, &Core::onEvent, &Core::onFrame);
}

Core::~Core() {
    if (m_engine) remvanta_engine_stop(m_engine);
    m_engine = nullptr;
}

QString Core::appVersion() const { return QStringLiteral(REMVANTA_APP_VERSION); }

QString Core::computerName() const {
    const QString name = QSysInfo::machineHostName();
    return name.isEmpty() ? QStringLiteral("Linux computer") : name;
}

static QString permissionWord(int value) { return value == 1 ? "granted" : value == 0 ? "denied" : "unknown"; }
QString Core::screenPermission() const { return permissionWord(remvanta_permission_screen()); }
QString Core::controlPermission() const { return permissionWord(remvanta_permission_control()); }

// ---------------------------------------------------------------- the core's threads

void Core::onEvent(void *context, const char *json) {
    auto *self = static_cast<Core *>(context);
    const QByteArray copy(json);
    QMetaObject::invokeMethod(self, [self, copy] { self->handle(QJsonDocument::fromJson(copy).object()); }, Qt::QueuedConnection);
}

void Core::onFrame(void *context, const unsigned char *sessionId, unsigned width, unsigned height, const unsigned char *bgra, unsigned stride) {
    auto *self = static_cast<Core *>(context);
    const QString id = QUuid::fromRfc4122(QByteArrayView(reinterpret_cast<const char *>(sessionId), 16)).toString(QUuid::WithoutBraces);
    // BGRA in memory is what Qt calls RGB32 on a little-endian computer. Copied: the memory is only valid during this call.
    QImage picture = QImage(bgra, int(width), int(height), qsizetype(stride), QImage::Format_RGB32).copy();
    bool announce = false;
    {
        QMutexLocker lock(&self->m_frameLock);
        // A picture that arrives after its session ended is dropped, not kept.
        if (self->m_framesEnded.contains(id)) return;
        self->m_frames.insert(id, std::move(picture));
        // One "draw again" in the queue at a time, however fast pictures arrive.
        announce = !self->m_framePending.value(id);
        self->m_framePending.insert(id, true);
    }
    if (announce) QMetaObject::invokeMethod(self, [self, id] { emit self->frameReady(id); }, Qt::QueuedConnection);
}

QImage Core::image(const QString &sessionId) {
    QMutexLocker lock(&m_frameLock);
    m_framePending.insert(sessionId, false);
    return m_frames.value(sessionId);
}

// ---------------------------------------------------------------- commands

void Core::send(const QJsonObject &command) {
    if (m_engine) remvanta_engine_send(m_engine, QJsonDocument(command).toJson(QJsonDocument::Compact).constData());
}

// The first page takes either the server's address, or the one line the console shows for
// adding a computer: address, a # and a one-time code. The line also adds this computer
// and lets the people of its group connect when nobody is here (the switch on This computer
// turns that off again).
void Core::setServer(const QString &url) {
    if (url.contains('#')) {
        send({{"cmd", "join"}, {"line", url.trimmed()}, {"name", ""}, {"unattended", true}});
        return;
    }
    send({{"cmd", "set_server"}, {"url", url.trimmed()}});
}

void Core::forgetServer() {
    m_devices.clear();
    m_devicesLoaded = false;
    emit devicesChanged();
    send({{"cmd", "forget_server"}});
}

void Core::signIn() {
    m_signingIn = true;
    emit busyChanged();
    send({{"cmd", "sign_in"}});
}

void Core::signOut() {
    m_devices.clear();
    m_devicesLoaded = false;
    emit devicesChanged();
    send({{"cmd", "sign_out"}});
}

void Core::addThisComputer(const QString &name) {
    m_enrolling = true;
    emit busyChanged();
    send({{"cmd", "add_this_device"}, {"name", name.trimmed()}});
}

void Core::enroll(const QString &code, const QString &name) {
    m_enrolling = true;
    emit busyChanged();
    send({{"cmd", "enroll"}, {"code", code.trimmed()}, {"name", name.trimmed()}});
}

void Core::removeThisComputer() { send({{"cmd", "unenroll"}}); }
void Core::refreshDevices() { send({{"cmd", "devices"}}); }

void Core::connectTo(const QString &deviceId, bool control, bool unattended, bool clipboard, bool files, bool audio) {
    QJsonArray capabilities{"view"};
    if (control) capabilities.append("control");
    if (clipboard) capabilities.append("clipboard");
    if (files) capabilities.append("files");
    if (audio) capabilities.append("audio");
    send({{"cmd", "connect"}, {"device_id", deviceId}, {"capabilities", capabilities}, {"unattended", unattended}});
}

// ---------------------------------------------------------------- starting with the computer
// An entry in the user's autostart folder (the XDG autostart specification) starts the app
// when that user signs in. It is written once this computer is added to a server, so that
// it is reachable again after a restart without anyone opening the app.

namespace {
QString autostartEntry() {
#ifdef REMVANTA_DEV
    // The folder is shared with an installed Remvanta: a development build has its own name.
    const QString name = QStringLiteral("remvanta-dev.desktop");
#else
    const QString name = QStringLiteral("remvanta.desktop");
#endif
    return QStandardPaths::writableLocation(QStandardPaths::GenericConfigLocation) + "/autostart/" + name;
}

/// The program as one quoted argument of an Exec line (Desktop Entry Specification).
QString execArgument(QString path) {
    path.replace('\\', "\\\\").replace('"', "\\\"").replace('`', "\\`").replace('$', "\\$");
    return '"' + path.replace('%', "%%") + '"';
}
}  // namespace

bool Core::autostartSupported() const {
#ifdef REMVANTA_DEV
    // Only when a test asks for it. A development build never registers itself otherwise.
    return qEnvironmentVariable("REMVANTA_AUTOSTART_TEST") == "1";
#else
    return true;
#endif
}

bool Core::autostart() const { return QSettings().value("autostart", true).toBool(); }

void Core::setAutostart(bool enabled) {
    if (enabled == autostart()) return;
    QSettings().setValue("autostart", enabled);
    applyAutostart();
    emit autostartChanged();
}

void Core::applyAutostart() {
    if (!autostartSupported() || !m_loaded) return;
    const QString entry = autostartEntry();
    if (!autostart() || !m_state.value("enrolled").toBool()) {
        QFile::remove(entry);
        return;
    }
    // An AppImage is started through its own file, which stays the same across updates.
    const QString appImage = qEnvironmentVariable("APPIMAGE");
    const QByteArray wanted = QStringLiteral("[Desktop Entry]\nType=Application\nName=%1\nComment=Remote desktop for your own computers\nExec=%2 --background\n"
                                             "Icon=io.remvanta.desktop\nTerminal=false\nX-GNOME-Autostart-enabled=true\n")
                                  .arg(QCoreApplication::applicationName(), execArgument(appImage.isEmpty() ? QCoreApplication::applicationFilePath() : appImage))
                                  .toUtf8();
    QFile file(entry);
    if (file.open(QIODevice::ReadOnly) && file.readAll() == wanted) return;
    file.close();
    QDir().mkpath(QFileInfo(entry).absolutePath());
    if (file.open(QIODevice::WriteOnly | QIODevice::Truncate)) file.write(wanted);
}

void Core::checkForUpdates() { send({{"cmd", "update_check"}}); }
void Core::setAutomaticUpdates(bool enabled) { send({{"cmd", "update_automatic"}, {"enabled", enabled}}); }
void Core::restartToUpdate() {
    m_restartForUpdate = true;
    send({{"cmd", "update_install"}});
}
void Core::openReleasePage() { QDesktopServices::openUrl(QUrl(QStringLiteral("https://github.com/Fahed-Alhammadi/Remvanta/releases/latest"))); }

void Core::setMuted(const QString &sessionId, bool muted) {
    send({{"cmd", "audio_mute"}, {"session_id", sessionId}, {"muted", muted}});
    if (!m_sessions.contains(sessionId)) return;
    QVariantMap info = m_sessions.value(sessionId);
    info.insert("muted", muted);
    m_sessions.insert(sessionId, info);
    emit sessionChanged(sessionId);
}

void Core::selectDisplay(const QString &sessionId, const QString &displayId) {
    send({{"cmd", "display_select"}, {"session_id", sessionId}, {"display_id", displayId}});
}
void Core::clipboardSend(const QString &sessionId) { send({{"cmd", "clipboard_send"}, {"session_id", sessionId}}); }
void Core::clipboardFetch(const QString &sessionId) { send({{"cmd", "clipboard_fetch"}, {"session_id", sessionId}}); }

void Core::sendFile(const QString &sessionId, const QUrl &file) {
    if (file.isLocalFile()) send({{"cmd", "file_send"}, {"session_id", sessionId}, {"path", file.toLocalFile()}});
}
void Core::acceptFile(const QString &sessionId, const QString &transferId) {
    send({{"cmd", "file_accept"}, {"session_id", sessionId}, {"transfer_id", transferId}});
}
void Core::cancelFile(const QString &sessionId, const QString &transferId) {
    send({{"cmd", "file_cancel"}, {"session_id", sessionId}, {"transfer_id", transferId}});
}
void Core::clearFinishedFiles(const QString &sessionId) {
    if (!m_sessions.contains(sessionId)) return;
    QVariantMap info = m_sessions.value(sessionId);
    QVariantList open;
    for (const QVariant &t : info.value("transfers").toList()) {
        const QString state = t.toMap().value("state").toString();
        if (state == "offered" || state == "active") open.append(t);
    }
    info.insert("transfers", open);
    info.remove("file_note");
    m_sessions.insert(sessionId, info);
    emit sessionChanged(sessionId);
}
void Core::showFile(const QString &path) { QDesktopServices::openUrl(QUrl::fromLocalFile(QFileInfo(path).absolutePath())); }

QString Core::fileStatus(const QVariantMap &transfer, const QString &peerName) const {
    const QString state = transfer.value("state").toString();
    const bool receiving = transfer.value("receiving").toBool();
    const QLocale locale;
    const QString size = locale.formattedDataSize(transfer.value("size").toLongLong());
    if (state == "offered") return receiving ? tr("%1 wants to send you this file (%2)").arg(peerName.isEmpty() ? tr("The other computer") : peerName, size) : tr("Waiting for the other computer");
    if (state == "active") return tr("%1 of %2").arg(locale.formattedDataSize(transfer.value("done").toLongLong()), size);
    if (state == "done") return receiving ? tr("Saved in the Remvanta folder in Downloads") : tr("Sent");
    if (state == "cancelled") return tr("Cancelled");
    return fileError(transfer.value("error").toString());
}

void Core::decide(const QString &sessionId, bool approve, bool control, bool clipboard, bool files, bool audio) {
    QJsonArray capabilities;
    if (approve) capabilities.append("view");
    if (approve && control) capabilities.append("control");
    if (approve && clipboard) capabilities.append("clipboard");
    if (approve && files) capabilities.append("files");
    if (approve && audio) capabilities.append("audio");
    send({{"cmd", "decide"}, {"session_id", sessionId}, {"approve", approve}, {"capabilities", capabilities}});
    m_requests.removeIf([&](const QVariant &r) { return r.toMap().value("session_id").toString() == sessionId; });
    emit requestsChanged();
}

void Core::end(const QString &sessionId) { send({{"cmd", "end"}, {"session_id", sessionId}}); }

void Core::endAllHostSessions() {
    for (const QVariant &session : hostSessions()) end(session.toMap().value("session_id").toString());
}

void Core::verifyPeer(const QString &deviceId) { send({{"cmd", "verify_peer"}, {"device_id", deviceId}}); }
void Core::setHosting(bool enabled) { send({{"cmd", "set_hosting"}, {"enabled", enabled}}); }
void Core::setUnattended(bool enabled) { send({{"cmd", "set_unattended"}, {"enabled", enabled}}); }

void Core::input(const QString &sessionId, const QJsonObject &event) { send({{"cmd", "input"}, {"session_id", sessionId}, {"input", event}}); }

void Core::clearError() {
    m_error.clear();
    emit errorChanged();
}

void Core::copy(const QString &text) { QGuiApplication::clipboard()->setText(text); }

QString Core::legalText(const QString &name) const {
    QFile file(":/legal/" + name);
    if (!file.open(QIODevice::ReadOnly)) return tr("This text is missing from this build.");
    return QString::fromUtf8(file.readAll());
}

QString Core::devOption(const QString &name) const {
#ifdef REMVANTA_DEV
    // REMVANTA_AUTOJOIN (the line from the console: adds this computer as the first page does),
    // REMVANTA_OPEN_PANE, REMVANTA_OPEN_PAGE, REMVANTA_AUTOCONNECT, REMVANTA_AUTOCONTROL, REMVANTA_AUTOAPPROVE,
    // REMVANTA_AUTODISPLAY (the place, from 0, of the screen a session changes to once).
    // Read elsewhere: REMVANTA_UPDATE_FEED, REMVANTA_UPDATE_KEY, REMVANTA_AUTOUPDATE (updates),
    // REMVANTA_AUTOSTART_TEST (lets this build register itself to start with the computer; AUTOSTART_OFF turns the switch off).
    return qEnvironmentVariable(("REMVANTA_" + name).toLatin1().constData());
#else
    Q_UNUSED(name);
    return {};
#endif
}

// ---------------------------------------------------------------- events

QVariantList Core::hostSessions() const {
    QVariantList list;
    for (const QVariantMap &session : m_sessions) {
        if (session.value("role") == "host" && session.value("state") != "ended") list.append(session);
    }
    std::sort(list.begin(), list.end(), [](const QVariant &a, const QVariant &b) { return a.toMap().value("session_id").toString() < b.toMap().value("session_id").toString(); });
    return list;
}

void Core::handle(const QJsonObject &event) {
    const QString kind = event.value("event").toString();
    if (kind == "state") {
        const bool wasReady = m_state.value("signed_in").toBool() && m_state.value("enrolled").toBool() && m_state.value("online").toBool();
        m_state = event.toVariantMap();
        m_loaded = true;
        if (m_state.value("enrolled").toBool()) m_enrolling = m_needsCode = false;
        if (m_state.value("signed_in").toBool() && !m_state.value("user").isNull()) m_signingIn = false;
        emit busyChanged();
        emit stateChanged();
        applyAutostart();
        if (!wasReady && m_state.value("signed_in").toBool() && m_state.value("enrolled").toBool() && m_state.value("online").toBool()) refreshDevices();
    } else if (kind == "sign_in_url") {
        QDesktopServices::openUrl(QUrl(event.value("url").toString()));
    } else if (kind == "devices") {
        m_devices = event.value("items").toArray().toVariantList();
        std::sort(m_devices.begin(), m_devices.end(), [](const QVariant &a, const QVariant &b) {
            return a.toMap().value("name").toString().localeAwareCompare(b.toMap().value("name").toString()) < 0;
        });
        m_devicesLoaded = true;
        emit devicesChanged();
    } else if (kind == "session_requested") {
        const QString id = event.value("session_id").toString();
        m_requests.removeIf([&](const QVariant &r) { return r.toMap().value("session_id").toString() == id; });
        m_requests.append(event.toVariantMap());
        emit requestsChanged();
    } else if (kind == "session") {
        const QString id = event.value("session_id").toString();
        const bool known = m_sessions.contains(id);
        QVariantMap info = m_sessions.value(id);
        const bool wasHost = info.value("role") == "host";
        info.insert("session_id", id);
        // An "ended" event for a session that never got as far as roles has empty fields: keep what is known.
        for (const char *key : {"role", "peer_device_id", "peer_name", "verification_code", "trust", "key_protection"}) {
            const QString value = event.value(QLatin1String(key)).toString();
            if (!value.isEmpty()) info.insert(key, value);
        }
        const QVariantList capabilities = event.value("capabilities").toArray().toVariantList();
        if (!capabilities.isEmpty()) info.insert("capabilities", capabilities);
        info.insert("state", event.value("state").toString());
        info.insert("route", event.value("route").toString());
        info.insert("reason", event.value("reason").toString());
        if (event.value("unattended").toBool()) info.insert("unattended", true);
        if (event.value("width").toInt() > 0) {
            info.insert("width", event.value("width").toInt());
            info.insert("height", event.value("height").toInt());
        }
        const bool host = info.value("role") == "host";
        if (info.value("state") == "ended") {
            const qsizetype before = m_requests.size();
            m_requests.removeIf([&](const QVariant &r) { return r.toMap().value("session_id").toString() == id; });
            if (m_requests.size() != before) emit requestsChanged();
            // A host has no window for the session: nothing is left to show.
            if (host || (!known && info.value("role").toString().isEmpty())) {
                m_sessions.remove(id);
            } else {
                m_sessions.insert(id, info);
            }
            // The other computer's last picture is not kept after the session.
            QMutexLocker lock(&m_frameLock);
            m_framePending.remove(id);
            m_frames.remove(id);
            m_framesEnded.insert(id);
        } else {
            m_sessions.insert(id, info);
        }
        if (!known && info.value("role") == "controller" && info.value("state") != "ended") emit controllerSessionOpened(id);
        emit sessionChanged(id);
        if (host || wasHost) emit sessionsChanged();
    } else if (kind == "file") {
        // One file transfer changed. The event never carries file contents.
        const QString id = event.value("session_id").toString();
        if (!m_sessions.contains(id)) return;
        QVariantMap info = m_sessions.value(id);
        const QString transferId = event.value("transfer_id").toString();
        const QString name = event.value("name").toString();
        if (transferId.isEmpty()) {
            // It could not even be offered.
            info.insert("file_note", tr("%1: %2").arg(name.isEmpty() ? tr("The file") : name, fileError(event.value("error").toString())));
        } else {
            QVariantMap transfer{
                {"id", transferId},
                {"receiving", event.value("direction").toString() == "receiving"},
                {"name", name},
                {"size", event.value("size").toVariant().toLongLong()},
                {"done", event.value("done").toVariant().toLongLong()},
                {"state", event.value("state").toString()},
                {"error", event.value("error").toString()},
                {"path", event.value("path").toString()},
            };
            QVariantList transfers = info.value("transfers").toList();
            bool known = false;
            for (QVariant &t : transfers) {
                if (t.toMap().value("id").toString() == transferId) {
                    t = transfer;
                    known = true;
                }
            }
            if (!known) transfers.append(transfer);
            info.insert("transfers", transfers);
            info.remove("file_note");
        }
        m_sessions.insert(id, info);
        emit sessionChanged(id);
        if (info.value("role") == "host") emit sessionsChanged();
    } else if (kind == "update") {
        m_update = event.toVariantMap();
        emit updateChanged();
#ifdef REMVANTA_DEV
        // A test cannot press the button: REMVANTA_AUTOUPDATE presses "Restart to update" once.
        if (event.value("state").toString() == "ready" && !m_restartForUpdate && qEnvironmentVariableIsSet("REMVANTA_AUTOUPDATE")) restartToUpdate();
#endif
        // Only after the person chose "Restart to update": the new version is in place.
        if (m_restartForUpdate && event.value("state").toString() == "installed") {
            const QString image = qEnvironmentVariable("APPIMAGE");
            if (!image.isEmpty()) QProcess::startDetached(image, {});
            QCoreApplication::exit(0);
        }
        if (event.value("state").toString() == "failed") m_restartForUpdate = false;
    } else if (kind == "displays") {
        // The other computer's screens. Its names for them may be empty, so each is
        // labelled by its place in the list.
        const QString id = event.value("session_id").toString();
        if (!m_sessions.contains(id)) return;
        QVariantMap info = m_sessions.value(id);
        QVariantList displays;
        int place = 0;
        for (const QJsonValue &value : event.value("displays").toArray()) {
            const QJsonObject item = value.toObject();
            const QString name = item.value("name").toString();
            ++place;
            displays.append(QVariantMap{{"id", item.value("id").toString()},
                                        {"label", name.isEmpty() ? tr("Screen %1").arg(place) : tr("Screen %1 (%2)").arg(place).arg(name)}});
        }
        info.insert("displays", displays);
        info.insert("current_display", event.value("current").toString());
        m_sessions.insert(id, info);
        emit sessionChanged(id);
    } else if (kind == "clipboard") {
        // What the last clipboard transfer did, in words. The event never carries the text.
        const QString id = event.value("session_id").toString();
        if (!m_sessions.contains(id)) return;
        QVariantMap info = m_sessions.value(id);
        const QString peer = info.value("peer_name").toString().isEmpty() ? tr("the other computer") : info.value("peer_name").toString();
        const QString direction = event.value("direction").toString();
        const QString error = event.value("error").toString();
        QString note;
        if (error.isEmpty()) {
            if (direction == "sent") note = tr("Your clipboard text is now on %1.").arg(peer);
            else if (direction == "received") note = tr("The clipboard text of %1 is now on this computer.").arg(peer);
            else if (direction == "written") note = tr("%1 put text on this computer's clipboard.").arg(peer);
            else if (direction == "read") note = tr("%1 took the text on this computer's clipboard.").arg(peer);
        } else if (error == "not_allowed") {
            note = tr("This session may not use the clipboard.");
        } else if (error == "empty") {
            note = tr("This computer's clipboard has no text.");
        } else if (error == "not_text") {
            note = tr("The clipboard of %1 has no text.").arg(peer);
        } else if (error == "too_large") {
            note = tr("The text is too long. 64 KB is the most.");
        } else if (error == "busy") {
            note = tr("Wait a moment and try again.");
        } else {
            note = tr("The clipboard text could not be passed.");
        }
        info.insert("clipboard_note", note);
        m_sessions.insert(id, info);
        emit sessionChanged(id);
        if (info.value("role") == "host") emit sessionsChanged();
    } else if (kind == "error") {
        const QString code = event.value("code").toString();
        m_signingIn = false;
        const bool wasEnrolling = m_enrolling;
        m_enrolling = false;
        // Only an owner or admin may add a device without a code.
        if (wasEnrolling && (code == "FORBIDDEN" || code == "ACCESS_DENIED")) {
            m_needsCode = true;
            emit busyChanged();
            return;
        }
        emit busyChanged();
        if (code == "SIGNED_OUT") return;
        m_error = event.value("message").toString(tr("Something went wrong."));
        emit errorChanged();
    }
}

// ---------------------------------------------------------------- words

QString Core::trustText(const QVariantMap &session) const {
    const QString state = session.value("state").toString();
    if (state != "connected" && state != "reconnecting") return tr("Not connected");
    return session.value("trust") == "verified" ? tr("Encrypted · Verified") : tr("Encrypted · Not yet verified");
}

QString Core::routeText(const QVariantMap &session) const {
    const QString route = session.value("route").toString();
    if (route == "direct") return tr("Direct connection");
    if (route == "relay") return tr("Through your server's relay");
    return {};
}

QString Core::endText(const QVariantMap &session) const {
    const QString reason = session.value("reason").toString();
    static const QHash<QString, const char *> words{
        {"declined", QT_TR_NOOP("The request was declined.")},
        {"denied", QT_TR_NOOP("The request was declined.")},
        {"approval_timeout", QT_TR_NOOP("Nobody answered the request in time.")},
        {"expired", QT_TR_NOOP("Nobody answered the request in time.")},
        {"peer_unverified", QT_TR_NOOP("Identity could not be verified. Connection stopped.")},
        {"unattended_refused", QT_TR_NOOP("That computer refused a connection that nobody there approved.")},
        {"permission_missing", QT_TR_NOOP("The remote computer needs permission to share its screen.")},
        {"capture_failed", QT_TR_NOOP("The other computer could not capture its screen.")},
        {"unattended_off", QT_TR_NOOP("Connections with nobody there were turned off on that computer.")},
        {"unenrolled", QT_TR_NOOP("That computer was removed from the server.")},
        {"unknown", QT_TR_NOOP("The session ended for a reason this version does not know.")},
        {"connection_failed", QT_TR_NOOP("Could not establish a secure connection.")},
        {"connection_lost", QT_TR_NOOP("The connection was lost.")},
        {"lease_expired", QT_TR_NOOP("The connection to your server was lost, so the session was stopped.")},
        {"revoked", QT_TR_NOOP("Access was removed, so the session was stopped.")},
        {"device_revoked", QT_TR_NOOP("Access was removed, so the session was stopped.")},
        {"policy_changed", QT_TR_NOOP("Access was removed, so the session was stopped.")},
        {"access_removed", QT_TR_NOOP("Access was removed, so the session was stopped.")},
        {"max_duration", QT_TR_NOOP("The session reached its time limit.")},
    };
    if (const char *text = words.value(reason)) return tr(text);
    return tr("The session ended.");
}

QString Core::deviceStatus(const QVariantMap &device) const {
    const QString status = device.value("status").toString();
    if (status == "ONLINE") return tr("Online");
    if (status == "BUSY") return tr("In a session");
    if (status == "NEEDS_PERMISSION") return tr("Needs permission on that device");
    if (status == "UPDATE_REQUIRED") return tr("Needs an update");
    return tr("Offline");
}

int Core::secondsLeft(const QVariantMap &request) const {
    const QDateTime expires = QDateTime::fromString(request.value("expires_at").toString(), Qt::ISODate);
    if (!expires.isValid()) return 60;
    return int(std::max<qint64>(0, QDateTime::currentDateTimeUtc().secsTo(expires)));
}
