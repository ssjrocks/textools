// The text area. It only ever looks at the part of the text that is on screen, so the size of
// the file makes no difference to it.
#pragma once
#include "engine.h"
#include <QAbstractScrollArea>
#include <QTextLayout>
#include <map>

class Editor : public QAbstractScrollArea {
    Q_OBJECT
public:
    explicit Editor(QWidget *parent = nullptr);

    void setDoc(const Text &t);
    Doc &doc() { return d; }
    const Text &text() const { return d.text(); }
    Sel selection() const { return sel; }
    void select(Sel s, bool center = false);
    void selectAll();
    // Swap a stretch for another text, as one step that can be undone.
    void replace(quint64 a, quint64 b, const Text &t, bool selectIt);
    // The text itself is the same but now comes from somewhere else (after saving).
    void refresh();
    void undo(bool redo = false);
    void cut();
    void copy();
    void paste();
    void remove();
    void insertText(const QString &s);

    void setEditorFont(const QFont &f);
    void setWrap(bool on);
    bool wrap() const { return wrapping; }
    void setTabWidth(int n);
    // While a tool works on the text it can be read but not changed.
    void setLocked(bool on);
    bool locked() const { return lock; }
    void setMatcher(std::shared_ptr<Matcher> m);
    void setPlaceholder(const QString &s) { hint = s; }
    void goToLine(quint64 line);
    void lineCountChanged(); // more of the file has been counted
    QByteArray eol() const;
    // Position of the first byte on screen.
    quint64 topPosition() const { return top.start; }
    qint64 lineOfCursor() const;
    qint64 columnOfCursor() const;
    // The file is about to be written over: drop what was copied from it.
    static void forgetClip(const QString &path);

signals:
    void changed();
    void moved();
    void say(const QString &message);
    void menuWanted(const QPoint &global);
    void filesDropped(const QStringList &paths);
    void zoom(int steps);

protected:
    void paintEvent(QPaintEvent *) override;
    void resizeEvent(QResizeEvent *) override;
    void keyPressEvent(QKeyEvent *) override;
    void mousePressEvent(QMouseEvent *) override;
    void mouseMoveEvent(QMouseEvent *) override;
    void mouseReleaseEvent(QMouseEvent *) override;
    void mouseDoubleClickEvent(QMouseEvent *) override;
    void wheelEvent(QWheelEvent *) override;
    void contextMenuEvent(QContextMenuEvent *) override;
    void focusInEvent(QFocusEvent *) override;
    void focusOutEvent(QFocusEvent *) override;
    void inputMethodEvent(QInputMethodEvent *) override;
    QVariant inputMethodQuery(Qt::InputMethodQuery) const override;
    void dragEnterEvent(QDragEnterEvent *) override;
    void dragMoveEvent(QDragMoveEvent *) override;
    void dropEvent(QDropEvent *) override;
    void timerEvent(QTimerEvent *) override;
    void changeEvent(QEvent *) override;
    bool event(QEvent *) override;
    bool focusNextPrevChild(bool) override { return false; }

private:
    struct Row {
        Part part;
        QString str;
        std::vector<int> map; // byte offset of each character; empty for plain ASCII
        QTextLayout layout;
        qreal height = 0, width = 0;
        int byteOf(int i) const { return map.empty() ? i : map[size_t(i)]; }
        int indexOf(int b) const;
    };
    using RowPtr = std::shared_ptr<Row>;

    RowPtr row(const Part &p) const;
    RowPtr rowAt(quint64 pos) const { return row(text().partAt(pos)); }
    bool next(Part &p) const;
    bool prev(Part &p) const;
    void clearRows() { rows.clear(); }
    void measure();
    qreal gutterWidth() const;
    qreal textLeft() const;

    void place(Part p, qreal inside, qreal at); // show a point of a row at a height on screen
    void scrollBy(qreal dy);
    void settle(); // keep the view inside the text
    void syncBars();
    void barMoved(int v);
    void show(quint64 pos, bool center = false);
    bool byBytes() const;

    quint64 hit(QPointF p) const;
    QRectF cursorRect(quint64 pos, bool *visible = nullptr) const;
    void moveTo(quint64 pos, bool extend, bool keepX = false);
    void vertical(qreal dy, bool extend, bool page);
    quint64 step(quint64 pos, bool back, bool word) const;
    quint64 rowEdge(quint64 pos, bool end) const;
    void selectWord(quint64 pos);
    void selectLine(quint64 pos);
    void type(const QByteArray &b, Doc::Kind k);
    void erase(bool back, bool word);
    void after(Sel s); // the text has changed
    void restartBlink();
    bool canEdit();

    Doc d;
    Sel sel;
    Part top;
    qreal offset = 0; // pixels of the top row that are scrolled off
    qreal wide = 0;   // widest row seen
    mutable std::map<quint64, RowPtr> rows;
    std::shared_ptr<Matcher> matcher;
    QString hint, preedit;
    int preeditCursor = 0;
    QFont mono;
    qreal lineH = 0, ascent = 0, digit = 0, space = 0;
    int tabs = 4;
    bool wrapping = true, lock = false, syncing = false, blinkOn = true, dragging = false;
    qreal goalX = -1;
    int blink = 0, autoScroll = 0, wheelRest = 0;
    QPoint lastMouse;
    enum { Chars, Words, Lines } dragBy = Chars;
    Sel dragStart;
    QElapsedTimer lastDouble;
    QPoint lastDoubleAt;
};
