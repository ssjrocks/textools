#include "diffview.h"
#include "theme.h"
#include <QHBoxLayout>
#include <QKeyEvent>
#include <QLabel>
#include <QPainter>
#include <QScrollBar>
#include <QTextLayout>
#include <QToolButton>
#include <QtMath>

DiffArea::DiffArea(std::shared_ptr<Diff> d, const Text &a, const Text &b, QWidget *parent)
    : QAbstractScrollArea(parent), d(std::move(d)), a(a), b(b) {
    setFrameShape(QFrame::NoFrame);
    setFocusPolicy(Qt::StrongFocus);
    setAccessibleName(tr("Differences"));
    connect(verticalScrollBar(), &QScrollBar::valueChanged, this, [this](int v) {
        if (quiet)
            return;
        const double n = double(this->d->rows(inl));
        top = n > 1e9 ? qint64(v / 1e9 * n) : v;
        viewport()->update();
    });
    connect(horizontalScrollBar(), &QScrollBar::valueChanged, viewport(), qOverload<>(&QWidget::update));
    setAreaFont(QFont("monospace", 11));
}
void DiffArea::setAreaFont(const QFont &f) {
    setFont(f);
    const QFontMetricsF m(f);
    lineH = qCeil(m.lineSpacing() * 1.12);
    ascent = qRound((lineH - m.height()) / 2 + m.ascent());
    digit = m.horizontalAdvance('0');
    bars();
    viewport()->update();
}
void DiffArea::setInline(bool on) {
    // Stay at the same place in the text.
    qint64 x, y;
    d->row(quint64(top), inl, &x, &y);
    inl = on;
    const qint64 n = qint64(d->rows(inl));
    qint64 lo = 0, hi = n;
    while (lo < hi) {
        const qint64 m = (lo + hi) / 2;
        qint64 p, q;
        d->row(quint64(m), inl, &p, &q);
        const bool less = x >= 0 && p >= 0 ? p < x : y >= 0 && q >= 0 ? q < y : false;
        if (less) lo = m + 1;
        else hi = m;
    }
    at = -1;
    go(lo);
}
void DiffArea::bars() {
    const qint64 n = qint64(d->rows(inl)), page = qMax<qint64>(1, qint64(viewport()->height() / lineH));
    const qint64 max = qMax<qint64>(0, n - page + 1);
    top = qBound<qint64>(0, top, max);
    quiet = true;
    const double f = n > 1'000'000'000 ? 1e9 / double(n) : 1;
    verticalScrollBar()->setPageStep(qMax(1, int(double(page) * f)));
    verticalScrollBar()->setRange(0, int(double(max) * f));
    verticalScrollBar()->setValue(int(double(top) * f));
    quiet = false;
    const int col = inl ? viewport()->width() : viewport()->width() / 2;
    horizontalScrollBar()->setPageStep(col);
    horizontalScrollBar()->setSingleStep(int(digit * 4));
    horizontalScrollBar()->setRange(0, qMax(0, int(wide + digit * 14) - col));
}
void DiffArea::go(qint64 row) {
    top = row;
    bars();
    viewport()->update();
}
void DiffArea::jump(bool back) {
    const qint64 from = at >= 0 ? at : back ? top : top - 1;
    const qint64 r = from < 0 && !back ? d->jump(0, false, inl) : d->jump(quint64(from), back, inl);
    // A difference in the very first row starts "after" nothing.
    qint64 x, y;
    const bool first = !back && at < 0 && top == 0 && d->rows(inl) && d->row(0, inl, &x, &y) != Diff::Same;
    const qint64 to = first ? 0 : r;
    if (to < 0)
        return;
    at = to;
    go(qMax<qint64>(0, to - qint64(viewport()->height() / lineH) / 4));
}
QString DiffArea::line(const Text &t, qint64 n) const {
    const qint64 s = t.lineStart(quint64(n));
    if (s < 0)
        return {};
    const Part p = t.partAt(quint64(s));
    QByteArray x = t.read(p.start, p.end - p.start);
    while (x.endsWith('\n') || x.endsWith('\r'))
        x.chop(1);
    return QString::fromUtf8(x).replace(QChar::LineSeparator, ' ').replace(QChar::ParagraphSeparator, ' ').replace('\t', "    ");
}
void DiffArea::paintEvent(QPaintEvent *) {
    QPainter g(viewport());
    const Theme &t = theme();
    g.fillRect(viewport()->rect(), t.paper);
    g.setFont(font());
    const qreal w = viewport()->width(), view = viewport()->height();
    const qint64 n = qint64(d->rows(inl));
    const int digits = qMax(3, int(QString::number(n).size()));
    const qreal num = digit * digits + 12, half = inl ? w : qFloor(w / 2), shift = horizontalScrollBar()->value();
    qreal seen = 0;
    // Where the two versions of a changed line stop being the same.
    const auto differs = [](const QString &x, const QString &y) {
        qsizetype a = 0;
        const qsizetype m = qMin(x.size(), y.size());
        while (a < m && x[a] == y[a])
            ++a;
        qsizetype e = 0;
        while (e < m - a && x[x.size() - 1 - e] == y[y.size() - 1 - e])
            ++e;
        return std::pair(a, e);
    };
    const auto cell = [&](qreal x, qreal y, qreal width, const QString &s, const QColor &bg, qsizetype from, qsizetype to) {
        if (bg.isValid())
            g.fillRect(QRectF(x, y, width, lineH), bg);
        g.save();
        g.setClipRect(QRectF(x, y, width, lineH));
        QTextLayout l(s, font());
        QTextOption o;
        o.setWrapMode(QTextOption::NoWrap);
        l.setTextOption(o);
        l.beginLayout();
        QTextLine q = l.createLine();
        if (q.isValid()) {
            q.setLineWidth(1e7);
            q.setPosition({0, ascent - q.ascent()});
            seen = qMax(seen, q.naturalTextWidth());
        }
        l.endLayout();
        QList<QTextLayout::FormatRange> f;
        if (from < to) {
            QTextLayout::FormatRange r;
            r.start = int(from);
            r.length = int(to - from);
            r.format.setBackground(t.word);
            f << r;
        }
        g.setPen(t.text);
        l.draw(&g, {x + 6 - shift, y}, f);
        g.restore();
    };
    const auto label = [&](qreal x, qreal y, qint64 k) {
        g.setPen(t.gutter);
        if (k >= 0)
            g.drawText(QRectF(x, y, num - 6, lineH), Qt::AlignRight | Qt::AlignVCenter, QString::number(k + 1));
    };
    for (qint64 r = top; r < n; ++r) {
        const qreal y = qreal(r - top) * lineH;
        if (y >= view)
            break;
        qint64 p, q;
        const Diff::Kind k = d->row(quint64(r), inl, &p, &q);
        if (inl) {
            const QColor bg = k == Diff::Added ? t.added : k == Diff::Removed ? t.removed : QColor();
            label(0, y, p);
            label(num, y, q);
            const qreal x = num * 2 + digit * 2;
            if (bg.isValid())
                g.fillRect(QRectF(num * 2, y, digit * 2, lineH), bg);
            g.setPen(t.text);
            g.drawText(QRectF(num * 2, y, digit * 2, lineH), Qt::AlignCenter, k == Diff::Added ? "+" : k == Diff::Removed ? "−" : "");
            cell(x, y, w - x, k == Diff::Added ? line(b, q) : line(a, p), bg, 0, 0);
        } else {
            const QString s = p >= 0 ? line(a, p) : QString(), u = q >= 0 ? line(b, q) : QString();
            qsizetype from = 0, e = 0;
            if (k == Diff::Changed)
                std::tie(from, e) = differs(s, u);
            label(0, y, p);
            label(half, y, q);
            const QColor none = t.panel;
            cell(num, y, half - num, s, k == Diff::Removed ? t.removed : k == Diff::Changed ? t.changed : k == Diff::Added ? none : QColor(), from, k == Diff::Changed ? s.size() - e : 0);
            cell(half + num, y, w - half - num, u, k == Diff::Added ? t.added : k == Diff::Changed ? t.changed : k == Diff::Removed ? none : QColor(), from, k == Diff::Changed ? u.size() - e : 0);
        }
        if (r == at) {
            g.fillRect(QRectF(0, y, 3, lineH), t.accent);
        }
    }
    if (!inl) {
        g.setPen(t.line);
        g.drawLine(QPointF(half, 0), QPointF(half, view));
    }
    if (seen > wide) {
        wide = seen;
        QMetaObject::invokeMethod(this, [this] { bars(); }, Qt::QueuedConnection);
    }
}
void DiffArea::resizeEvent(QResizeEvent *) { bars(); }
void DiffArea::keyPressEvent(QKeyEvent *e) {
    const qint64 page = qMax<qint64>(1, qint64(viewport()->height() / lineH) - 2);
    switch (e->key()) {
    case Qt::Key_Up: return go(top - 1);
    case Qt::Key_Down: return go(top + 1);
    case Qt::Key_PageUp: return go(top - page);
    case Qt::Key_PageDown: return go(top + page);
    case Qt::Key_Home: return go(0);
    case Qt::Key_End: return go(qint64(d->rows(inl)));
    default: QAbstractScrollArea::keyPressEvent(e);
    }
}
void DiffArea::wheelEvent(QWheelEvent *e) {
    const QPoint px = e->pixelDelta(), an = e->angleDelta();
    rest += px.isNull() ? an.y() / 120.0 * 3 : px.y() / lineH;
    const int k = int(rest);
    rest -= k;
    if (k)
        go(top - k);
    const int x = px.isNull() ? an.x() / 4 : px.x();
    if (x)
        horizontalScrollBar()->setValue(horizontalScrollBar()->value() - x);
    e->accept();
}

DiffView::DiffView(std::shared_ptr<Diff> d, const Text &a, const Text &b, const QString &an, const QString &bn, const QJsonObject &c, QWidget *parent) : QWidget(parent) {
    auto *l = new QVBoxLayout(this);
    l->setContentsMargins(0, 0, 0, 0);
    l->setSpacing(0);
    auto *head = new QWidget;
    head->setObjectName("bar");
    head->setAttribute(Qt::WA_StyledBackground);
    auto *h = new QHBoxLayout(head);
    h->setContentsMargins(10, 5, 8, 5);
    area = new DiffArea(std::move(d), a, b, this);
    const auto n = [&](const char *k) { return engine::number(quint64(c[k].toInteger())); };
    const bool same = c["hunks"].toInteger() == 0;
    auto *info = new QLabel(same ? tr("No differences between %1 and %2.").arg(an, bn)
                                 : tr("%1 → %2:  %3 changed, %4 added, %5 removed").arg(an, bn, n("changed"), n("added"), n("removed")));
    const auto button = [&](const QString &i, const QString &tip, auto f) {
        auto *b = new QToolButton;
        b->setIcon(icon(i));
        b->setToolTip(tip);
        b->setAccessibleName(tip);
        b->setEnabled(!same);
        connect(b, &QToolButton::clicked, this, f);
        return b;
    };
    auto *one = new QToolButton;
    one->setText(tr("One column"));
    one->setCheckable(true);
    connect(one, &QToolButton::toggled, this, [this](bool on) { area->setInline(on); });
    h->addWidget(info, 1);
    h->addWidget(one);
    h->addWidget(button("up", tr("Previous difference (Shift+F3)"), [this] { area->jump(true); }));
    h->addWidget(button("down", tr("Next difference (F3)"), [this] { area->jump(false); }));
    l->addWidget(head);
    l->addWidget(area, 1);
    setFocusProxy(area);
}
