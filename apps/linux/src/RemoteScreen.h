// The remote computer's screen in a session window: draws the newest picture and turns
// this computer's mouse and keyboard into the control channel's messages.
#pragma once

#include <QImage>
#include <QJsonObject>
#include <QQuickPaintedItem>
#include <QRectF>
#include <QSet>
#include <QtQml/qqmlregistration.h>

class Core;

class RemoteScreen : public QQuickPaintedItem {
    Q_OBJECT
    QML_ELEMENT
    // Named "bridge" because "core" is the name QML pages use for the app's one Core object.
    Q_PROPERTY(Core *bridge READ core WRITE setCore NOTIFY coreChanged)
    Q_PROPERTY(QString sessionId MEMBER m_sessionId NOTIFY sessionIdChanged)
    /// Input is sent only while this is true: the session allows control and is connected.
    Q_PROPERTY(bool control READ control WRITE setControl NOTIFY controlChanged)
    Q_PROPERTY(bool hasPicture READ hasPicture NOTIFY hasPictureChanged)

public:
    explicit RemoteScreen(QQuickItem *parent = nullptr);
    void paint(QPainter *painter) override;

    Core *core() const { return m_core; }
    void setCore(Core *core);
    bool control() const { return m_control; }
    void setControl(bool control);
    bool hasPicture() const { return !m_picture.isNull(); }

signals:
    void coreChanged();
    void sessionIdChanged();
    void controlChanged();
    void hasPictureChanged();

protected:
    void mousePressEvent(QMouseEvent *event) override;
    void mouseReleaseEvent(QMouseEvent *event) override;
    void mouseMoveEvent(QMouseEvent *event) override;
    void hoverMoveEvent(QHoverEvent *event) override;
    void wheelEvent(QWheelEvent *event) override;
    void keyPressEvent(QKeyEvent *event) override;
    void keyReleaseEvent(QKeyEvent *event) override;
    void focusOutEvent(QFocusEvent *event) override;

private:
    QRectF pictureRect() const;
    bool position(const QPointF &at, double &x, double &y) const;
    void send(const QJsonObject &event);
    void button(QMouseEvent *event, bool down);
    void key(QKeyEvent *event, bool down);
    void releaseAll();

    Core *m_core = nullptr;
    QString m_sessionId;
    bool m_control = false;
    QImage m_picture;
    QSet<QString> m_keysDown;
};
