#include "editor.h"
#include "theme.h"
#include <QApplication>
#include <QClipboard>
#include <QDateTime>
#include <QDragEnterEvent>
#include <QMimeData>
#include <QPainter>
#include <QScrollBar>
#include <QStyleHints>
#include <QTextBoundaryFinder>
#include <QUrl>
#include <QtMath>

static constexpr quint64 ClipLimit = 32u << 20; // more than this only goes to our own clipboard
static constexpr const char *ClipType = "application/x-textools-clip";
static constexpr int BarSteps = 1'000'000'000;

// What was copied last, however large it is.
static Text bigClip;
static QByteArray bigClipId;

Editor::Editor(QWidget *parent) : QAbstractScrollArea(parent) {
    setFrameShape(QFrame::NoFrame);
    setFocusPolicy(Qt::StrongFocus);
    setAttribute(Qt::WA_InputMethodEnabled);
    viewport()->setAttribute(Qt::WA_OpaquePaintEvent);
    viewport()->setCursor(Qt::IBeamCursor);
    setAcceptDrops(true);
    setAccessibleName(tr("Text"));
    setVerticalScrollBarPolicy(Qt::ScrollBarAsNeeded);
    connect(verticalScrollBar(), &QScrollBar::valueChanged, this, &Editor::barMoved);
    connect(horizontalScrollBar(), &QScrollBar::valueChanged, viewport(), qOverload<>(&QWidget::update));
    // Clicks beside the handle move by a page of text, whatever a step of the bar stands for.
    connect(verticalScrollBar(), &QAbstractSlider::actionTriggered, this, [this](int a) {
        const qreal page = viewport()->height() - lineH;
        qreal dy = 0;
        switch (a) {
        case QAbstractSlider::SliderSingleStepAdd: dy = lineH; break;
        case QAbstractSlider::SliderSingleStepSub: dy = -lineH; break;
        case QAbstractSlider::SliderPageStepAdd: dy = page; break;
        case QAbstractSlider::SliderPageStepSub: dy = -page; break;
        default: return;
        }
        scrollBy(dy);
        verticalScrollBar()->setSliderPosition(verticalScrollBar()->value());
    });
    setEditorFont(QFont(QStringLiteral("monospace"), 11));
}

// ------------------------------------------------------------------------------ rows

int Editor::Row::indexOf(int b) const {
    if (map.empty())
        return qBound(0, b, int(str.size()));
    return int(std::lower_bound(map.begin(), map.end(), b) - map.begin());
}

static QChar visible(uchar c) {
    // Control characters get their own signs, so nothing in a file is hidden.
    return c == 0x7f ? QChar(0x2421) : (c < 0x20 && c != '\t') ? QChar(0x2400 + c) : QChar(c);
}

Editor::RowPtr Editor::row(const Part &p) const {
    const auto it = rows.find(p.start);
    if (it != rows.end() && it->second->part == p)
        return it->second;
    if (rows.size() > 600)
        rows.clear();
    auto r = std::make_shared<Row>();
    r->part = p;
    QByteArray b = text().read(p.start, p.end - p.start);
    if (b.size() < qsizetype(p.end - p.start))
        r->str = tr("(this part of the file can't be read)");
    if (p.last && b.endsWith('\n'))
        b.chop(b.endsWith("\r\n") ? 2 : 1);
    bool ascii = true;
    for (char c : b)
        ascii &= uchar(c) < 0x80;
    r->str.reserve(b.size());
    if (ascii) {
        for (char c : b)
            r->str += visible(uchar(c));
    } else {
        r->map.reserve(size_t(b.size()) + 1);
        const auto *s = reinterpret_cast<const uchar *>(b.constData());
        const int n = int(b.size());
        for (int i = 0; i < n;) {
            char32_t c = s[i];
            int len = 1;
            if (c >= 0x80) {
                const int want = c >= 0xF0 && c < 0xF5 ? 4 : c >= 0xE0 && c < 0xF0 ? 3 : c >= 0xC2 && c < 0xE0 ? 2 : 0;
                bool ok = want && i + want <= n;
                char32_t v = want == 4 ? c & 7 : want == 3 ? c & 15 : c & 31;
                for (int k = 1; ok && k < want; ++k) {
                    ok = (s[i + k] & 0xC0) == 0x80;
                    v = v << 6 | (s[i + k] & 0x3F);
                }
                ok = ok && !(want == 3 && (v < 0x800 || (v >= 0xD800 && v < 0xE000))) && !(want == 4 && (v < 0x10000 || v > 0x10FFFF));
                len = ok ? want : 1;
                c = ok ? v : 0xFFFD;
                if (c == 0x2028 || c == 0x2029 || c == 0x85)
                    c = 0x23CE; // would break the line on screen only
            }
            if (c < 0x80)
                r->str += visible(uchar(c));
            else
                r->str += QStringView(QChar::fromUcs4(c));
            while (r->map.size() < size_t(r->str.size()))
                r->map.push_back(i);
            i += len;
        }
        r->map.push_back(n);
    }
    QTextLayout &l = r->layout;
    l.setText(r->str);
    l.setFont(mono);
    l.setCacheEnabled(true);
    QTextOption o;
    o.setWrapMode(wrapping ? QTextOption::WrapAtWordBoundaryOrAnywhere : QTextOption::NoWrap);
    o.setTabStopDistance(space * tabs);
    l.setTextOption(o);
    if (!preedit.isEmpty() && sel.cursor >= p.start && (sel.cursor < p.end || p.end == text().size())) {
        l.setPreeditArea(r->indexOf(int(sel.cursor - p.start)), preedit);
        QTextLayout::FormatRange f;
        f.start = r->indexOf(int(sel.cursor - p.start));
        f.length = int(preedit.size());
        f.format.setFontUnderline(true);
        l.setFormats({f});
    }
    l.beginLayout();
    const qreal width = wrapping ? qMax(space * 8, viewport()->width() - textLeft() - space) : 1e7;
    qreal y = 0;
    for (;;) {
        QTextLine line = l.createLine();
        if (!line.isValid())
            break;
        line.setLineWidth(width);
        line.setPosition(QPointF(0, y + ascent - line.ascent()));
        r->width = qMax(r->width, line.naturalTextWidth());
        y += lineH;
    }
    l.endLayout();
    r->height = qMax(y, lineH);
    rows[p.start] = r;
    return r;
}

bool Editor::next(Part &p) const {
    if (p.end >= text().size() && !p.last)
        return false;
    if (p.end <= p.start)
        return false;
    p = text().partAt(p.end);
    return true;
}
bool Editor::prev(Part &p) const {
    if (p.start == 0)
        return false;
    p = text().partAt(p.start - 1);
    return true;
}

void Editor::setEditorFont(const QFont &f) {
    mono = f;
    mono.setStyleHint(QFont::Monospace);
    measure();
    clearRows();
    settle();
    show(sel.cursor);
}
void Editor::measure() {
    const QFontMetricsF m(mono);
    lineH = qCeil(m.lineSpacing() * 1.12);
    ascent = qRound((lineH - m.height()) / 2 + m.ascent());
    digit = m.horizontalAdvance('0');
    space = m.horizontalAdvance(' ');
}
qreal Editor::gutterWidth() const {
    const qint64 n = text().newlines();
    const quint64 lines = n >= 0 ? quint64(n) + 1 : text().size() / 40 + 1;
    const int digits = qMax(3, int(QString::number(lines).size()));
    return digit * digits + 22;
}
qreal Editor::textLeft() const { return gutterWidth() + 8; }

void Editor::setWrap(bool on) {
    wrapping = on;
    wide = 0;
    horizontalScrollBar()->setValue(0);
    clearRows();
    settle();
    show(sel.cursor);
}
void Editor::setTabWidth(int n) {
    tabs = n;
    clearRows();
    settle();
}
void Editor::setLocked(bool on) {
    lock = on;
    viewport()->update();
}
void Editor::setMatcher(std::shared_ptr<Matcher> m) {
    matcher = std::move(m);
    viewport()->update();
}

// ------------------------------------------------------------------------------ document

void Editor::setDoc(const Text &t) {
    d = Doc(t);
    sel = {};
    top = text().partAt(0);
    offset = wide = 0;
    clearRows();
    settle();
    emit changed();
    emit moved();
}
void Editor::refresh() {
    clearRows();
    top = text().partAt(top.start);
    settle();
    emit changed();
}
void Editor::after(Sel s) {
    clearRows();
    sel = {qMin(s.anchor, text().size()), qMin(s.cursor, text().size())};
    goalX = -1;
    top = text().partAt(qMin(top.start, text().size()));
    settle();
    show(sel.cursor);
    restartBlink();
    emit changed();
    emit moved();
}
void Editor::replace(quint64 a, quint64 b, const Text &t, bool selectIt) {
    const Sel to = selectIt ? Sel{a, a + t.size()} : Sel{a, a};
    d.insert(a, b, t, sel, to);
    after(to);
}
void Editor::undo(bool redo) {
    Sel s;
    if (canEdit() && d.undo(&s, redo))
        after(s);
}
bool Editor::canEdit() {
    if (lock)
        emit say(tr("A tool is working on this text. Cancel it to keep typing."));
    return !lock;
}
void Editor::type(const QByteArray &b, Doc::Kind k) {
    if (!canEdit())
        return;
    const quint64 a = sel.from();
    d.edit(a, sel.to(), b, k, sel);
    after({a + quint64(b.size()), a + quint64(b.size())});
}
void Editor::erase(bool back, bool word) {
    if (!canEdit())
        return;
    quint64 a = sel.from(), b = sel.to();
    if (sel.empty()) {
        if (back)
            a = step(b, true, word);
        else
            b = step(a, false, word);
    }
    if (a == b)
        return;
    d.edit(a, b, {}, sel.empty() ? Doc::Deleting : Doc::Other, sel);
    after({a, a});
}
void Editor::insertText(const QString &s) {
    QString t = s;
    t.replace("\r\n", "\n").replace('\r', '\n');
    QByteArray b = t.toUtf8();
    if (eol().size() == 2)
        b.replace("\n", "\r\n");
    type(b, Doc::Other);
}
QByteArray Editor::eol() const {
    const qint64 p = text().findNewline(0, 1 << 20);
    return p > 0 && text().read(quint64(p) - 1, 1) == "\r" ? "\r\n" : "\n";
}

void Editor::copy() {
    if (sel.empty())
        return;
    bigClip = text().slice(sel.from(), sel.to());
    bigClipId = QByteArray::number(QDateTime::currentMSecsSinceEpoch()) + '-' + QByteArray::number(qApp->applicationPid());
    auto *m = new QMimeData;
    m->setData(ClipType, bigClipId);
    if (sel.size() <= ClipLimit)
        m->setText(QString::fromUtf8(bigClip.read(0, sel.size())));
    else
        emit say(tr("Copied %1. That is too much for other programs, but you can paste it here.").arg(engine::size(sel.size())));
    QApplication::clipboard()->setMimeData(m);
}
void Editor::cut() {
    if (sel.empty() || !canEdit())
        return;
    copy();
    erase(true, false);
}
void Editor::forgetClip(const QString &path) {
    if (bigClip.uses(path)) {
        bigClip = Text();
        bigClipId.clear();
    }
}
void Editor::remove() { erase(false, false); }
void Editor::paste() {
    if (!canEdit())
        return;
    const QMimeData *m = QApplication::clipboard()->mimeData();
    if (!m)
        return;
    if (!bigClipId.isEmpty() && m->data(ClipType) == bigClipId) {
        const quint64 a = sel.from(), e = a + bigClip.size();
        d.insert(a, sel.to(), bigClip, sel, {e, e});
        after({e, e});
    } else if (m->hasText()) {
        insertText(m->text());
    }
}

// ------------------------------------------------------------------------------ scrolling

bool Editor::byBytes() const {
    const qint64 n = text().newlines();
    return n < 0 || n > BarSteps || text().size() / quint64(n + 1) > 4000;
}

void Editor::settle() {
    if (top.start > text().size())
        top = text().partAt(text().size());
    // Move whole rows out of the offset.
    while (offset < 0) {
        if (!prev(top)) {
            offset = 0;
            break;
        }
        offset += row(top)->height;
    }
    for (;;) {
        const qreal h = row(top)->height;
        if (offset < h)
            break;
        Part p = top;
        if (!next(p))
            break;
        offset -= h;
        top = p;
    }
    // No empty space below the end, unless the text is shorter than the window.
    const qreal view = viewport()->height();
    Part p = top;
    qreal y = -offset;
    for (;;) {
        y += row(p)->height;
        if (y >= view || !next(p))
            break;
    }
    if (y < view) {
        qreal lack = view - y;
        while (lack > 0) {
            if (offset >= lack) {
                offset -= lack;
                break;
            }
            lack -= offset;
            offset = 0;
            if (!prev(top))
                break;
            offset = row(top)->height;
        }
    }
    syncBars();
    viewport()->update();
}
void Editor::scrollBy(qreal dy) {
    offset += dy;
    settle();
}
void Editor::place(Part p, qreal inside, qreal at) {
    top = p;
    offset = inside - at;
    settle();
}
void Editor::syncBars() {
    syncing = true;
    QScrollBar *v = verticalScrollBar();
    const qreal view = viewport()->height();
    Part p = top;
    qreal y = -offset;
    quint64 shown = 0, seen = p.end;
    bool end = false;
    for (;;) {
        const RowPtr r = row(p);
        wide = qMax(wide, r->width);
        y += r->height;
        shown += p.last;
        seen = p.end;
        if (y >= view)
            break;
        if (!next(p)) {
            end = true;
            break;
        }
    }
    Part q = p;
    end = end || (y <= view + 0.5 && !next(q));
    const bool all = top.start == 0 && offset <= 0 && end;
    if (all) {
        v->setRange(0, 0);
    } else if (byBytes()) {
        const double len = double(text().size()), page = double(qMax<quint64>(seen - top.start, 1));
        const int pageSteps = qMax(1, int(page / len * BarSteps));
        const int max = qMax(1, int((1 - page / len) * BarSteps));
        v->setPageStep(pageSteps);
        v->setRange(0, max);
        v->setValue(end ? max : qMin(max - 1, int(double(top.start) / len * BarSteps)));
    } else {
        const qint64 n = text().newlines() + 1, line = qMax<qint64>(0, text().newlinesBefore(top.start));
        const int page = int(qMax<quint64>(1, shown));
        const int max = int(qMax<qint64>(1, n - page));
        v->setPageStep(page);
        v->setRange(0, max);
        v->setValue(end ? max : qMin(max - 1, int(line)));
    }
    v->setSingleStep(1);
    QScrollBar *h = horizontalScrollBar();
    const int room = int(viewport()->width() - textLeft());
    h->setPageStep(qMax(1, room));
    h->setSingleStep(int(space * 4));
    h->setRange(0, wrapping ? 0 : qMax(0, int(wide + space * 4) - room));
    syncing = false;
}
void Editor::barMoved(int v) {
    if (syncing)
        return;
    if (v >= verticalScrollBar()->maximum()) {
        place(text().partAt(text().size()), 0, 0);
        return;
    }
    if (byBytes()) {
        top = text().partAt(quint64(double(v) / BarSteps * double(text().size())));
    } else {
        const qint64 s = text().lineStart(quint64(v));
        top = text().partAt(s < 0 ? 0 : quint64(s));
    }
    offset = 0;
    settle();
}
void Editor::show(quint64 pos, bool center) {
    const Part p = text().partAt(pos);
    const RowPtr r = row(p);
    const QTextLine l = r->layout.lineForTextPosition(r->indexOf(int(pos - p.start)));
    const qreal in = l.isValid() ? l.lineNumber() * lineH : 0;
    const qreal view = viewport()->height();
    // Where is it now?
    qreal y = -offset;
    bool above = p.start < top.start || (p.start == top.start && in < offset);
    bool below = false;
    if (!above) {
        Part q = top;
        while (q.start != p.start) {
            y += row(q)->height;
            if (y > view || !next(q)) {
                below = true;
                break;
            }
        }
        y += in;
        below = below || y + lineH > view;
    }
    if (above || below) {
        const qreal margin = view > lineH * 6 ? lineH : 0;
        place(p, in, center ? (view - lineH) / 2.5 : above ? margin : view - lineH - margin);
    }
    if (!wrapping && l.isValid()) {
        const qreal x = l.cursorToX(r->indexOf(int(pos - p.start)));
        QScrollBar *h = horizontalScrollBar();
        const qreal room = viewport()->width() - textLeft() - space * 2;
        if (r->width > wide) {
            wide = r->width;
            syncBars();
        }
        if (x < h->value())
            h->setValue(int(qMax(0.0, x - space * 8)));
        else if (x > h->value() + room)
            h->setValue(int(x - room + space * 8));
    }
}
void Editor::lineCountChanged() {
    clearRows(); // the margin may need another digit
    syncBars();
    viewport()->update();
}
void Editor::goToLine(quint64 line) {
    const qint64 p = text().lineStart(line);
    if (p < 0)
        emit say(text().newlines() < 0 ? tr("Lines are still being counted. Try again in a moment.") : tr("The text ends before that line."));
    else
        select({quint64(p), quint64(p)}, true);
}

// ------------------------------------------------------------------------------ cursor

void Editor::select(Sel s, bool center) {
    sel = {qMin(s.anchor, text().size()), qMin(s.cursor, text().size())};
    goalX = -1;
    show(sel.cursor, center);
    restartBlink();
    viewport()->update();
    emit moved();
}
void Editor::selectAll() {
    sel = {0, text().size()};
    viewport()->update();
    emit moved();
}
void Editor::moveTo(quint64 pos, bool extend, bool keepX) {
    const qreal x = goalX;
    select({extend ? sel.anchor : pos, pos});
    if (keepX)
        goalX = x;
}
quint64 Editor::hit(QPointF at) const {
    Part p = top;
    qreal y = -offset;
    if (at.y() < 0) {
        while (y > at.y() && prev(p))
            y -= row(p)->height;
    }
    for (;;) {
        const RowPtr r = row(p);
        Part q = p;
        if (at.y() < y + r->height || !next(q)) {
            const int n = qBound(0, int((at.y() - y) / lineH), qMax(0, r->layout.lineCount() - 1));
            const QTextLine l = r->layout.lineAt(n);
            if (!l.isValid())
                return p.start;
            int i = l.xToCursor(at.x() - textLeft() + horizontalScrollBar()->value());
            // The end of a wrapped line is the start of the next one.
            if (n + 1 < r->layout.lineCount() && i >= l.textStart() + l.textLength())
                i = r->layout.previousCursorPosition(i);
            quint64 pos = p.start + quint64(r->byteOf(qBound(0, i, int(r->str.size()))));
            if (!p.last && pos >= p.end && p.end < text().size())
                pos = p.start + quint64(r->byteOf(r->layout.previousCursorPosition(i)));
            return pos;
        }
        y += r->height;
        p = q;
    }
}
QRectF Editor::cursorRect(quint64 pos, bool *vis) const {
    Part p = top;
    qreal y = -offset;
    if (vis)
        *vis = false;
    const Part want = text().partAt(pos);
    if (want.start < top.start)
        return {};
    while (p.start != want.start) {
        y += row(p)->height;
        if (y > viewport()->height() || !next(p))
            return {};
    }
    const RowPtr r = row(p);
    int i = r->indexOf(int(pos - p.start));
    if (!preedit.isEmpty() && pos == sel.cursor)
        i += preeditCursor;
    const QTextLine l = r->layout.lineForTextPosition(i);
    if (!l.isValid())
        return {textLeft(), y, 2, lineH};
    if (vis)
        *vis = true;
    return {textLeft() - horizontalScrollBar()->value() + l.cursorToX(i), y + l.lineNumber() * lineH, 2, lineH};
}
quint64 Editor::step(quint64 pos, bool back, bool word) const {
    const auto mode = word ? QTextLayout::SkipWords : QTextLayout::SkipCharacters;
    Part p = text().partAt(pos);
    RowPtr r = row(p);
    const int i = r->indexOf(int(pos - p.start));
    if (back) {
        if (pos == p.start) {
            if (!prev(p))
                return 0;
            r = row(p);
            // Before the line break, or before the last character of a long line's part.
            const int e = int(r->str.size());
            return p.start + quint64(r->byteOf(p.last ? e : r->layout.previousCursorPosition(e, mode)));
        }
        return p.start + quint64(r->byteOf(r->layout.previousCursorPosition(i, mode)));
    }
    if (i >= r->str.size())
        return p.end;
    return p.start + quint64(r->byteOf(r->layout.nextCursorPosition(i, mode)));
}
quint64 Editor::rowEdge(quint64 pos, bool end) const {
    const Part p = text().partAt(pos);
    const RowPtr r = row(p);
    const QTextLine l = r->layout.lineForTextPosition(r->indexOf(int(pos - p.start)));
    if (!l.isValid())
        return p.start;
    if (!end) {
        // First to the text, then to the very start of the line.
        const quint64 a = p.start + quint64(r->byteOf(l.textStart()));
        if (l.textStart() > 0)
            return a;
        int k = 0;
        while (k < r->str.size() && r->str[k].isSpace())
            ++k;
        const quint64 b = p.start + quint64(r->byteOf(k));
        return pos == b || k == r->str.size() ? a : b;
    }
    int e = l.textStart() + l.textLength();
    if (l.lineNumber() + 1 < r->layout.lineCount())
        e = r->layout.previousCursorPosition(e);
    return p.start + quint64(r->byteOf(e));
}
void Editor::vertical(qreal dy, bool extend, bool page) {
    bool vis = false;
    show(sel.cursor);
    const QRectF c = cursorRect(sel.cursor, &vis);
    if (goalX < 0)
        goalX = c.x();
    const qreal x = goalX;
    const Part before = top;
    const qreal off = offset;
    if (page) {
        scrollBy(dy);
        const bool stuck = before == top && qFuzzyCompare(1 + off, 1 + offset);
        moveTo(stuck ? (dy < 0 ? 0 : text().size()) : hit({x, c.center().y()}), extend, true);
    } else {
        quint64 to = hit({x, c.center().y() + dy});
        // Up in the first line goes to the start, down in the last one to the end.
        bool seen = false;
        const QRectF there = cursorRect(to, &seen);
        if (seen && qAbs(there.y() - c.y()) < 1)
            to = dy < 0 ? 0 : text().size();
        moveTo(to, extend, true);
    }
    goalX = x;
}
void Editor::selectWord(quint64 pos) {
    const Part p = text().partAt(pos);
    const RowPtr r = row(p);
    QTextBoundaryFinder f(QTextBoundaryFinder::Word, r->str);
    const int i = r->indexOf(int(pos - p.start));
    f.setPosition(i);
    const qsizetype a = f.isAtBoundary() && i < r->str.size() ? i : f.toPreviousBoundary();
    f.setPosition(a < 0 ? 0 : a);
    const qsizetype b = f.toNextBoundary();
    select({p.start + quint64(r->byteOf(int(qMax<qsizetype>(a, 0)))), p.start + quint64(r->byteOf(int(b < 0 ? r->str.size() : b)))});
}
void Editor::selectLine(quint64 pos) {
    const quint64 far = 64u << 20;
    const qint64 a = text().rfindNewline(pos, far), b = text().findNewline(pos, far);
    const Part p = text().partAt(pos);
    const quint64 s = a >= 0 ? quint64(a) + 1 : pos <= far ? 0 : p.start;
    const quint64 e = b >= 0 ? quint64(b) + 1 : text().size() - pos <= far ? text().size() : p.end;
    sel = {s, e};
    viewport()->update();
    emit moved();
}
qint64 Editor::lineOfCursor() const { return text().newlinesBefore(sel.cursor); }
qint64 Editor::columnOfCursor() const {
    const quint64 far = 1 << 20;
    const qint64 a = text().rfindNewline(sel.cursor, far);
    if (a < 0 && sel.cursor > far)
        return -1;
    const quint64 s = a < 0 ? 0 : quint64(a) + 1;
    qint64 n = 0;
    for (char c : text().read(s, sel.cursor - s))
        n += (uchar(c) & 0xC0) != 0x80;
    return n;
}

// ------------------------------------------------------------------------------ painting

void Editor::paintEvent(QPaintEvent *) {
    QPainter g(viewport());
    const Theme &t = theme();
    const qreal view = viewport()->height(), w = viewport()->width();
    g.fillRect(viewport()->rect(), t.paper);
    const qreal gut = gutterWidth(), left = textLeft(), shift = horizontalScrollBar()->value();
    qint64 line = text().newlinesBefore(top.start);
    // What is on screen, to look for matches there.
    Part p = top;
    qreal y = -offset;
    std::vector<std::pair<RowPtr, qreal>> on;
    for (;;) {
        const RowPtr r = row(p);
        on.emplace_back(r, y);
        y += r->height;
        if (y >= view || !next(p))
            break;
    }
    std::vector<std::pair<quint64, quint64>> hits;
    if (matcher)
        hits = matcher->in(text(), top.start, on.back().first->part.end);
    const Part cur = text().partAt(sel.cursor);
    QFont small = mono;
    small.setPointSizeF(qMax(6.0, mono.pointSizeF() * 0.86));
    size_t h = 0;
    for (const auto &[r, ry] : on) {
        const Part &q = r->part;
        if (q == cur && sel.empty() && hasFocus())
            g.fillRect(QRectF(0, ry, w, r->height), t.current);
        g.save();
        g.setClipRect(QRectF(gut, 0, w - gut, view));
        QList<QTextLayout::FormatRange> f;
        const auto mark = [&](quint64 a, quint64 b, const QColor &c) {
            a = qMax(a, q.start);
            b = qMin(b, q.end);
            if (a >= b)
                return;
            QTextLayout::FormatRange x;
            x.start = r->indexOf(int(a - q.start));
            x.length = r->indexOf(int(b - q.start)) - x.start;
            x.format.setBackground(c);
            if (x.length > 0)
                f.append(x);
        };
        while (h < hits.size() && hits[h].second <= q.start)
            ++h;
        for (size_t k = h; k < hits.size() && hits[k].first < q.end; ++k)
            mark(hits[k].first, hits[k].second, t.match);
        if (!sel.empty()) {
            mark(sel.from(), sel.to(), t.select);
            // A selected line break shows as a bit of colour after the text.
            if (q.last && sel.from() < q.end && sel.to() >= q.end) {
                const QTextLine l = r->layout.lineAt(r->layout.lineCount() - 1);
                const qreal x = l.isValid() ? l.naturalTextWidth() : 0;
                g.fillRect(QRectF(left - shift + x, ry + r->height - lineH, space * 0.7, lineH), t.select);
            }
        }
        g.setPen(t.text);
        r->layout.draw(&g, QPointF(left - shift, ry), f);
        g.restore();
        if (q.first && line >= 0) {
            g.setFont(small);
            g.setPen(q == cur ? t.text : t.gutter);
            g.drawText(QRectF(0, ry, gut - 14, lineH), Qt::AlignRight | Qt::AlignVCenter, QString::number(line + 1));
        }
        if (line >= 0)
            line += q.last;
    }
    g.setPen(t.line);
    g.drawLine(QPointF(gut - 5, 0), QPointF(gut - 5, view));
    if (text().isEmpty() && !hint.isEmpty() && preedit.isEmpty()) {
        g.setPen(t.dim);
        g.setFont(font());
        g.drawText(QRectF(left + 4, 0, w - left - 12, lineH), Qt::AlignVCenter, hint);
    }
    if (hasFocus() && blinkOn) {
        bool vis = false;
        const QRectF c = cursorRect(sel.cursor, &vis);
        if ((vis || text().isEmpty()) && c.x() >= gut - 1)
            g.fillRect(QRectF(c.x() - 1, c.y() + 1, 2, lineH - 2), lock ? t.dim : t.accent);
    }
}
void Editor::resizeEvent(QResizeEvent *) {
    if (wrapping)
        clearRows();
    settle();
}

// ------------------------------------------------------------------------------ keyboard

void Editor::keyPressEvent(QKeyEvent *e) {
    const auto is = [e](QKeySequence::StandardKey k) { return e->matches(k); };
    const bool shift = e->modifiers() & Qt::ShiftModifier, ctrl = e->modifiers() & Qt::ControlModifier;
    const qreal page = qMax(lineH, viewport()->height() - lineH * 2);
    if (is(QKeySequence::Undo)) return undo();
    if (is(QKeySequence::Redo)) return undo(true);
    if (is(QKeySequence::Copy)) return copy();
    if (is(QKeySequence::Cut)) return cut();
    if (is(QKeySequence::Paste)) return paste();
    if (is(QKeySequence::SelectAll)) return selectAll();
    switch (e->key()) {
    case Qt::Key_Left:
        if (!shift && !ctrl && !sel.empty())
            return moveTo(sel.from(), false);
        return moveTo(step(sel.cursor, true, ctrl), shift);
    case Qt::Key_Right:
        if (!shift && !ctrl && !sel.empty())
            return moveTo(sel.to(), false);
        return moveTo(step(sel.cursor, false, ctrl), shift);
    case Qt::Key_Up:
        if (ctrl)
            return scrollBy(-lineH);
        return vertical(-lineH, shift, false);
    case Qt::Key_Down:
        if (ctrl)
            return scrollBy(lineH);
        return vertical(lineH, shift, false);
    case Qt::Key_PageUp:
        if (ctrl) break;
        return vertical(-page, shift, true);
    case Qt::Key_PageDown:
        if (ctrl) break;
        return vertical(page, shift, true);
    case Qt::Key_Home:
        return moveTo(ctrl ? 0 : rowEdge(sel.cursor, false), shift);
    case Qt::Key_End:
        return moveTo(ctrl ? text().size() : rowEdge(sel.cursor, true), shift);
    case Qt::Key_Backspace:
        return erase(true, ctrl);
    case Qt::Key_Delete:
        if (shift) return cut();
        return erase(false, ctrl);
    case Qt::Key_Insert:
        if (shift) return paste();
        if (ctrl) return copy();
        break;
    case Qt::Key_Return:
    case Qt::Key_Enter:
        if (ctrl) break;
        return type(eol(), Doc::Typing);
    case Qt::Key_Tab:
        if (ctrl) break;
        return type("\t", Doc::Typing);
    default:
        break;
    }
    const QString s = e->text();
    // AltGr arrives as Ctrl+Alt on Windows.
    const bool plain = !ctrl || (e->modifiers() & Qt::AltModifier);
    if (!s.isEmpty() && plain && (s[0].isPrint() || s[0].isSurrogate()))
        return type(s.toUtf8(), Doc::Typing);
    QAbstractScrollArea::keyPressEvent(e);
}
bool Editor::event(QEvent *e) {
    if (e->type() == QEvent::ShortcutOverride) {
        auto *k = static_cast<QKeyEvent *>(e);
        for (auto s : {QKeySequence::Undo, QKeySequence::Redo, QKeySequence::Copy, QKeySequence::Cut, QKeySequence::Paste, QKeySequence::SelectAll})
            if (k->matches(s)) {
                e->accept();
                return true;
            }
    }
    return QAbstractScrollArea::event(e);
}
void Editor::inputMethodEvent(QInputMethodEvent *e) {
    if (lock)
        return;
    preedit.clear();
    if (!e->commitString().isEmpty() || e->replacementLength()) {
        if (e->replacementLength() && sel.empty()) {
            // Positions are in characters; walk them.
            quint64 a = sel.cursor;
            for (int i = e->replacementStart(); i < 0; ++i)
                a = step(a, true, false);
            quint64 b = a;
            for (int i = 0; i < e->replacementLength(); ++i)
                b = step(b, false, false);
            sel = {a, b};
        }
        type(e->commitString().toUtf8(), Doc::Typing);
    }
    preedit = e->preeditString();
    preeditCursor = int(preedit.size());
    for (const auto &a : e->attributes())
        if (a.type == QInputMethodEvent::Cursor)
            preeditCursor = a.start;
    if (!preedit.isEmpty() && !sel.empty())
        erase(true, false);
    clearRows();
    settle();
    show(sel.cursor);
    e->accept();
}
QVariant Editor::inputMethodQuery(Qt::InputMethodQuery q) const {
    switch (q) {
    case Qt::ImEnabled: return !lock;
    case Qt::ImCursorRectangle: return cursorRect(sel.cursor).toRect();
    case Qt::ImFont: return mono;
    case Qt::ImHints: return int(Qt::ImhMultiLine | Qt::ImhNoPredictiveText);
    case Qt::ImCursorPosition: {
        const RowPtr r = rowAt(sel.cursor);
        return r->indexOf(int(sel.cursor - r->part.start));
    }
    case Qt::ImSurroundingText: return rowAt(sel.cursor)->str;
    default: return QAbstractScrollArea::inputMethodQuery(q);
    }
}
void Editor::focusInEvent(QFocusEvent *) { restartBlink(); }
void Editor::focusOutEvent(QFocusEvent *) {
    killTimer(blink);
    blink = 0;
    viewport()->update();
}
void Editor::restartBlink() {
    if (blink)
        killTimer(blink);
    const int t = QGuiApplication::styleHints()->cursorFlashTime();
    blink = t > 0 && hasFocus() ? startTimer(t / 2) : 0;
    blinkOn = true;
    viewport()->update();
}
void Editor::changeEvent(QEvent *e) {
    QAbstractScrollArea::changeEvent(e);
    if (e->type() == QEvent::PaletteChange || e->type() == QEvent::StyleChange)
        viewport()->update();
}

// ------------------------------------------------------------------------------ mouse

void Editor::mousePressEvent(QMouseEvent *e) {
    if (e->button() == Qt::MiddleButton && QApplication::clipboard()->supportsSelection() && canEdit()) {
        const quint64 p = hit(e->position());
        select({p, p});
        insertText(QApplication::clipboard()->text(QClipboard::Selection));
        return;
    }
    if (e->button() != Qt::LeftButton)
        return;
    const QPoint at = e->position().toPoint();
    const quint64 p = hit(e->position());
    dragging = true;
    lastMouse = at;
    if (lastDouble.isValid() && lastDouble.elapsed() < QApplication::doubleClickInterval() && (at - lastDoubleAt).manhattanLength() < 6) {
        dragBy = Lines;
        selectLine(p);
    } else if (at.x() < gutterWidth() - 5) {
        dragBy = Lines;
        selectLine(p);
    } else {
        dragBy = Chars;
        select({e->modifiers() & Qt::ShiftModifier ? sel.anchor : p, p});
    }
    dragStart = dragBy == Chars ? Sel{sel.anchor, sel.anchor} : sel;
}
void Editor::mouseDoubleClickEvent(QMouseEvent *e) {
    if (e->button() != Qt::LeftButton)
        return;
    selectWord(hit(e->position()));
    dragging = true;
    dragBy = Words;
    dragStart = sel;
    lastDouble.start();
    lastDoubleAt = e->position().toPoint();
}
void Editor::mouseMoveEvent(QMouseEvent *e) {
    const QPoint at = e->position().toPoint();
    viewport()->setCursor(at.x() < gutterWidth() - 5 && !dragging ? Qt::ArrowCursor : Qt::IBeamCursor);
    if (!dragging || at == lastMouse)
        return;
    lastMouse = at;
    const bool out = at.y() < 0 || at.y() > viewport()->height();
    if (out && !autoScroll)
        autoScroll = startTimer(30);
    if (!out && autoScroll) {
        killTimer(autoScroll);
        autoScroll = 0;
    }
    quint64 p = hit(e->position());
    const Sel first = dragStart;
    if (dragBy == Chars) {
        sel = {first.anchor, p};
    } else {
        // Whole words or lines, from where the drag began.
        if (dragBy == Words)
            selectWord(p);
        else
            selectLine(p);
        const Sel here = sel;
        sel = here.from() < first.from() ? Sel{first.to(), here.from()} : Sel{first.from(), qMax(here.to(), first.to())};
    }
    goalX = -1;
    restartBlink();
    emit moved();
}
void Editor::mouseReleaseEvent(QMouseEvent *) {
    dragging = false;
    if (autoScroll)
        killTimer(autoScroll);
    autoScroll = 0;
    if (!sel.empty() && sel.size() < (1 << 20) && QApplication::clipboard()->supportsSelection())
        QApplication::clipboard()->setText(QString::fromUtf8(text().read(sel.from(), sel.size())), QClipboard::Selection);
}
void Editor::timerEvent(QTimerEvent *e) {
    if (e->timerId() == blink) {
        blinkOn = !blinkOn;
        viewport()->update();
    } else if (e->timerId() == autoScroll) {
        const int y = lastMouse.y(), view = viewport()->height();
        const int over = y < 0 ? y : y - view;
        scrollBy(qBound(-400.0, over * 1.5, 400.0));
        sel.cursor = hit(QPointF(lastMouse.x(), qBound(0, y, view - 1)));
        emit moved();
    } else {
        QAbstractScrollArea::timerEvent(e);
    }
}
void Editor::wheelEvent(QWheelEvent *e) {
    if (e->modifiers() & Qt::ControlModifier) {
        wheelRest += e->angleDelta().y();
        if (qAbs(wheelRest) >= 120) {
            emit zoom(wheelRest / 120);
            wheelRest %= 120;
        }
        return;
    }
    QPointF px = e->pixelDelta();
    if (px.isNull()) {
        const qreal lines = QApplication::wheelScrollLines();
        px = QPointF(e->angleDelta()) / 120.0 * lines * lineH;
    }
    if (e->modifiers() & Qt::ShiftModifier && qFuzzyIsNull(px.x()))
        px = {px.y(), 0};
    if (!qFuzzyIsNull(px.x()))
        horizontalScrollBar()->setValue(horizontalScrollBar()->value() - int(px.x()));
    if (!qFuzzyIsNull(px.y()))
        scrollBy(-px.y());
    e->accept();
}
void Editor::contextMenuEvent(QContextMenuEvent *e) {
    if (e->reason() == QContextMenuEvent::Mouse) {
        const quint64 p = hit(e->pos());
        if (p < sel.from() || p > sel.to())
            select({p, p});
        emit menuWanted(e->globalPos());
    } else {
        emit menuWanted(viewport()->mapToGlobal(cursorRect(sel.cursor).bottomLeft().toPoint()));
    }
}
void Editor::dragEnterEvent(QDragEnterEvent *e) {
    if (e->mimeData()->hasUrls() || e->mimeData()->hasText())
        e->acceptProposedAction();
}
void Editor::dragMoveEvent(QDragMoveEvent *e) { e->acceptProposedAction(); }
void Editor::dropEvent(QDropEvent *e) {
    QStringList files;
    for (const QUrl &u : e->mimeData()->urls())
        if (u.isLocalFile())
            files << u.toLocalFile();
    if (!files.isEmpty()) {
        emit filesDropped(files);
    } else if (e->mimeData()->hasText()) {
        const quint64 p = hit(e->position());
        select({p, p});
        insertText(e->mimeData()->text());
    }
    e->acceptProposedAction();
}
