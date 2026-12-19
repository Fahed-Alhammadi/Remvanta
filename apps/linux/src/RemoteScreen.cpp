#include "RemoteScreen.h"

#include <QPainter>

#include "Core.h"
#include "remvanta_core.h"

RemoteScreen::RemoteScreen(QQuickItem *parent) : QQuickPaintedItem(parent) {
    setAcceptedMouseButtons(Qt::LeftButton | Qt::RightButton | Qt::MiddleButton);
    setAcceptHoverEvents(true);
    setFlag(ItemIsFocusScope, true);
    setActiveFocusOnTab(true);
    setFillColor(Qt::black);
    connect(this, &QQuickItem::widthChanged, this, [this] { update(); });
    connect(this, &QQuickItem::heightChanged, this, [this] { update(); });
}

void RemoteScreen::setCore(Core *core) {
    if (m_core == core) return;
    if (m_core) disconnect(m_core, nullptr, this, nullptr);
    m_core = core;
    if (m_core) {
        connect(m_core, &Core::frameReady, this, [this](const QString &id) {
            if (id != m_sessionId) return;
            const bool had = hasPicture();
            m_picture = m_core->image(id);
            if (!had && hasPicture()) emit hasPictureChanged();
            update();
        });
        // When the session ends, the other computer's screen is not left on show.
        connect(m_core, &Core::sessionsChanged, this, [this] {
            if (m_picture.isNull() || m_core->session(m_sessionId).value(QStringLiteral("state")).toString() != QLatin1String("ended")) return;
            m_picture = QImage();
            emit hasPictureChanged();
            update();
        });
    }
    emit coreChanged();
}

void RemoteScreen::setControl(bool control) {
    if (m_control == control) return;
    // Let go of everything before control stops, while messages are still sent.
    if (!control) releaseAll();
    m_control = control;
    emit controlChanged();
}

/// Where the picture is drawn: as large as fits, with its own proportions, centred.
QRectF RemoteScreen::pictureRect() const {
    if (m_picture.isNull() || width() <= 0 || height() <= 0) return {};
    const double scale = std::min(width() / m_picture.width(), height() / m_picture.height());
    const QSizeF size(m_picture.width() * scale, m_picture.height() * scale);
    return QRectF(QPointF((width() - size.width()) / 2, (height() - size.height()) / 2), size);
}

void RemoteScreen::paint(QPainter *painter) {
    if (m_picture.isNull()) return;
    painter->setRenderHint(QPainter::SmoothPixmapTransform, true);
    painter->drawImage(pictureRect(), m_picture);
}

/// A point in this item as fractions of the remote screen. False outside the picture.
bool RemoteScreen::position(const QPointF &at, double &x, double &y) const {
    const QRectF rect = pictureRect();
    if (rect.isEmpty()) return false;
    x = (at.x() - rect.left()) / rect.width();
    y = (at.y() - rect.top()) / rect.height();
    return x >= 0 && x <= 1 && y >= 0 && y <= 1;
}

void RemoteScreen::send(const QJsonObject &event) {
    if (m_control && m_core) m_core->input(m_sessionId, event);
}

void RemoteScreen::button(QMouseEvent *event, bool down) {
    forceActiveFocus();
    double x = 0, y = 0;
    // A release outside the picture still has to arrive, at the nearest edge.
    if (!position(event->position(), x, y) && down) return;
    x = std::clamp(x, 0.0, 1.0);
    y = std::clamp(y, 0.0, 1.0);
    const char *name = event->button() == Qt::RightButton ? "right" : event->button() == Qt::MiddleButton ? "middle" : "left";
    send({{"t", "button"}, {"button", name}, {"down", down}, {"x", x}, {"y", y}});
    event->accept();
}

void RemoteScreen::mousePressEvent(QMouseEvent *event) { button(event, true); }
void RemoteScreen::mouseReleaseEvent(QMouseEvent *event) { button(event, false); }

void RemoteScreen::mouseMoveEvent(QMouseEvent *event) {
    double x = 0, y = 0;
    position(event->position(), x, y);
    send({{"t", "move"}, {"x", std::clamp(x, 0.0, 1.0)}, {"y", std::clamp(y, 0.0, 1.0)}});
}

void RemoteScreen::hoverMoveEvent(QHoverEvent *event) {
    double x = 0, y = 0;
    if (position(event->position(), x, y)) send({{"t", "move"}, {"x", x}, {"y", y}});
}

void RemoteScreen::wheelEvent(QWheelEvent *event) {
    // One notch of a wheel is 120. Positive y is away from the user, towards the top.
    const double dx = event->angleDelta().x() / 120.0, dy = event->angleDelta().y() / 120.0;
    if (dx != 0 || dy != 0) send({{"t", "scroll"}, {"dx", std::clamp(dx, -100.0, 100.0)}, {"dy", std::clamp(dy, -100.0, 100.0)}});
    event->accept();
}

void RemoteScreen::key(QKeyEvent *event, bool down) {
    event->accept();
    // Holding a key repeats on the remote computer by itself.
    if (event->isAutoRepeat()) return;
    // The physical key: an X11 or xkb key code is the kernel's key number plus 8.
    const quint32 scan = event->nativeScanCode();
    char name[40] = {};
    if (scan < 8 || remvanta_key_from_evdev(quint16(scan - 8), name, sizeof name) == 0) return;
    const QString code = QString::fromLatin1(name);
    if (down) {
        m_keysDown.insert(code);
    } else if (!m_keysDown.remove(code)) {
        return;
    }
    send({{"t", "key"}, {"code", code}, {"down", down}});
}

void RemoteScreen::keyPressEvent(QKeyEvent *event) { key(event, true); }
void RemoteScreen::keyReleaseEvent(QKeyEvent *event) { key(event, false); }

void RemoteScreen::releaseAll() {
    m_keysDown.clear();
    send({{"t", "release"}});
}

void RemoteScreen::focusOutEvent(QFocusEvent *event) {
    // Keys released while another window has the keyboard would never be seen here.
    releaseAll();
    QQuickPaintedItem::focusOutEvent(event);
}
