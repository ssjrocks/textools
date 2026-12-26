#pragma once
#include "engine.h"
#include <QAbstractScrollArea>
class QLabel;
class QToolButton;

class DiffArea : public QAbstractScrollArea {
    Q_OBJECT
public:
    DiffArea(std::shared_ptr<Diff> d, const Text &a, const Text &b, QWidget *parent);
    void setInline(bool on);
    void setAreaFont(const QFont &f);
    void jump(bool back);
    bool uses(const QString &path) const { return a.uses(path) || b.uses(path); }

protected:
    void paintEvent(QPaintEvent *) override;
    void resizeEvent(QResizeEvent *) override;
    void keyPressEvent(QKeyEvent *) override;
    void wheelEvent(QWheelEvent *) override;

private:
    QString line(const Text &t, qint64 n) const;
    void bars();
    void go(qint64 row);
    std::shared_ptr<Diff> d;
    Text a, b;
    bool inl = false;
    qint64 top = 0, at = -1;
    qreal lineH = 16, ascent = 12, digit = 8, wide = 0, rest = 0;
    bool quiet = false;
};

// Two texts side by side with their differences.
class DiffView : public QWidget {
    Q_OBJECT
public:
    DiffView(std::shared_ptr<Diff> d, const Text &a, const Text &b, const QString &an, const QString &bn, const QJsonObject &counts, QWidget *parent = nullptr);
    void setAreaFont(const QFont &f) { area->setAreaFont(f); }
    bool uses(const QString &path) const { return area->uses(path); }
    DiffArea *area;
};
