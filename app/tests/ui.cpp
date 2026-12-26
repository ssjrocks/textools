// Drives the real window without a screen. Every file it makes is in a folder of its own.
#include "diffview.h"
#include "editor.h"
#include "findbar.h"
#include "mainwindow.h"
#include "store.h"
#include "tally.h"
#include "theme.h"
#include "updater.h"
#include <QAction>
#include <QCheckBox>
#include <QClipboard>
#include <QComboBox>
#include <QCryptographicHash>
#include <QLabel>
#include <QLineEdit>
#include <QMessageBox>
#include <QPlainTextEdit>
#include <QFontDatabase>
#include <QLockFile>
#include <QProcess>
#include <QPushButton>
#include <QScrollBar>
#include <QSettings>
#include <QStandardPaths>
#include <QTabWidget>
#include <QTcpServer>
#include <QTcpSocket>
#include <QTemporaryDir>
#include <QTreeWidget>
#include <QSignalSpy>
#include <QTest>
#include <QToolButton>
#ifndef Q_OS_WIN
#include <unistd.h>
#endif

class UiTest : public QObject {
    Q_OBJECT
    QTemporaryDir dir;
    std::unique_ptr<MainWindow> w;

    QString file(const QString &name, const QByteArray &b) {
        const QString p = dir.filePath(name);
        QFile f(p);
        if (!f.open(QIODevice::WriteOnly) || f.write(b) != b.size())
            qFatal("can't write the test file");
        return p;
    }
    static QByteArray load(const QString &p) {
        QFile f(p);
        return f.open(QIODevice::ReadOnly) ? f.readAll() : QByteArray("?");
    }
    Editor *ed() { return w->page()->ed; }
    QByteArray text() { return ed()->text().read(0, ed()->text().size()); }
    void trigger(const QString &name) {
        for (QAction *a : w->findChildren<QAction *>())
            if (a->text() == name)
                return a->trigger();
        QFAIL(qPrintable("no menu entry " + name));
    }
    void idle() { QTRY_VERIFY_WITH_TIMEOUT(!w->working() && !(w->page() && w->page()->busy()), 60000); }
    void use(const QString &tool, const QJsonObject &o = {}) {
        w->showTool(tool);
        for (auto i = o.begin(); i != o.end(); ++i)
            w->toolPanel()->setOption(i.key(), i.value());
        w->toolPanel()->start();
        idle();
    }
    QString said() {
        QString s;
        for (QLabel *l : w->toolPanel()->findChildren<QLabel *>())
            if (l->isVisible())
                s += l->text() + '\n';
        return s;
    }
    // Presses a button of the next question that comes up.
    void answer(const QString &button) {
        QTimer::singleShot(150, this, [=, this] {
            auto *m = qobject_cast<QMessageBox *>(QApplication::activeModalWidget());
            if (!m)
                return answer(button);
            asked = m->text();
            for (QAbstractButton *b : m->buttons())
                if (b->text().remove('&') == button)
                    return b->click();
            asked = "no button " + button;
            m->reject();
        });
    }
    QString asked;

private slots:
    void initTestCase() {
        QStandardPaths::setTestModeEnabled(true);
        QCoreApplication::setOrganizationName("Textools");
        QCoreApplication::setApplicationName("Textools-test");
        QVERIFY(dir.isValid());
    }
    void init() {
        store::clear();
        store::set("updates", false);
        w = std::make_unique<MainWindow>();
        w->resize(1200, 760);
        w->show();
        QVERIFY(QTest::qWaitForWindowExposed(w.get()));
    }
    void cleanup() { w.reset(); }

    void typing() {
        Editor *e = ed();
        QTest::keyClicks(e, "hello wurld");
        QTest::keyClick(e, Qt::Key_Return);
        QTest::keyClicks(e, "second");
        QCOMPARE(text(), "hello wurld\nsecond");
        QTest::keyClick(e, Qt::Key_Up);
        QTest::keyClick(e, Qt::Key_End);
        QTest::keyClick(e, Qt::Key_Left, Qt::ControlModifier | Qt::ShiftModifier);
        QCOMPARE(e->selection().size(), 5);
        QTest::keyClicks(e, "world");
        QCOMPARE(text(), "hello world\nsecond");
        QCOMPARE(e->lineOfCursor(), 0);
        QCOMPARE(e->columnOfCursor(), 11);
        QTest::keyClick(e, Qt::Key_Z, Qt::ControlModifier);
        QTest::keyClick(e, Qt::Key_Z, Qt::ControlModifier);
        QVERIFY(text() != "hello world\nsecond");
        while (e->doc().canUndo())
            e->undo();
        QCOMPARE(text(), "");
        while (e->doc().canRedo())
            e->undo(true);
        QCOMPARE(text(), "hello world\nsecond");
        QTest::keyClick(e, Qt::Key_A, Qt::ControlModifier);
        QTest::keyClick(e, Qt::Key_C, Qt::ControlModifier);
        QCOMPARE(QApplication::clipboard()->text(), "hello world\nsecond");
        QTest::keyClick(e, Qt::Key_End, Qt::ControlModifier);
        QTest::keyClick(e, Qt::Key_V, Qt::ControlModifier);
        QCOMPARE(text(), "hello world\nsecondhello world\nsecond");
        QTest::keyClick(e, Qt::Key_Home, Qt::ControlModifier);
        QTest::keyClick(e, Qt::Key_Delete, Qt::ControlModifier);
        QCOMPARE(text().left(5), "world");
    }
    void characters() {
        // One press takes off one thing a person sees.
        ed()->insertText(QString::fromUtf8("a\u0301👩‍👩‍👧🇩🇪x"));
        for (int left : {4, 3, 2, 1, 0}) {
            Q_UNUSED(left)
            if (text().isEmpty())
                break;
            QTest::keyClick(ed(), Qt::Key_Left);
        }
        QCOMPARE(ed()->selection().cursor, 0);
        QTest::keyClick(ed(), Qt::Key_Right);
        QCOMPARE(ed()->selection().cursor, 3);
        QTest::keyClick(ed(), Qt::Key_Delete);
        QCOMPARE(text(), QByteArray("a\u0301🇩🇪x"));
    }
    void mouse() {
        ed()->insertText("one two three\nfour five\nsix");
        QTest::qWait(50);
        const QPoint p(80, 8);
        QTest::mouseClick(ed()->viewport(), Qt::LeftButton, {}, p);
        QVERIFY(ed()->selection().empty());
        const quint64 at = ed()->selection().cursor;
        QVERIFY(at > 0 && at < 13);
        QTest::mouseDClick(ed()->viewport(), Qt::LeftButton, {}, p);
        QVERIFY(ed()->selection().size() >= 3);
        QTest::mouseClick(ed()->viewport(), Qt::LeftButton, {}, QPoint(5, 700));
        QCOMPARE(ed()->selection().cursor, ed()->text().size());
    }

    // Every tool in the list can be opened, previewed and run on a small text.
    void everyTool() {
        const QByteArray sample = "pear, 3\nApple, 10\nbanana, 2\n\npear, 3\nWrite to someone@example.com or https://example.com/a?b=1\n1700000000 Ünïcode <b>bold</b>\n";
        int n = 0;
        for (const auto &t : engine::catalog()) {
            const QString id = t[QLatin1String("id")].toString();
            while (w->pages().size() > 2)
                w->pages().constLast()->deleteLater(), QTest::qWait(0);
            QTabWidget *tabs = w->findChild<QTabWidget *>();
            tabs->setCurrentIndex(0);
            ed()->setDoc(Text(id == "combinations" || id == "permutations" ? QByteArray("a\nb\nc") : sample));
            if (w->pages().size() < 2) {
                w->newPage(Text("Apple, 10\nkiwi, 7\n"), "Other");
                tabs->setCurrentIndex(0);
            }
            w->showTool(id);
            if (id == "encrypt-text")
                w->toolPanel()->setOption("password", "secret");
            if (id == "find-replace")
                w->toolPanel()->setOption("find", "pear");
            if (id == "remove-characters")
                w->toolPanel()->setOption("list", "e");
            if (id == "remove-lines-containing")
                w->toolPanel()->setOption("terms", "pear");
            QTest::qWait(170); // the preview
            const auto *sampleBox = [&]() -> QPlainTextEdit * {
                for (auto *x : w->toolPanel()->findChildren<QPlainTextEdit *>())
                    if (x->isReadOnly())
                        return x;
                return nullptr;
            }();
            QVERIFY(sampleBox);
            const bool report = t[QLatin1String("report")].toBool();
            if (!report)
                QTRY_VERIFY2_WITH_TIMEOUT(!sampleBox->toPlainText().isEmpty(), qPrintable("no preview for " + id), 5000);
            QVERIFY2(!sampleBox->toPlainText().contains("no option"), qPrintable(id));
            w->toolPanel()->start();
            QTRY_VERIFY2_WITH_TIMEOUT(!w->working(), qPrintable(id), 20000);
            for (QLabel *l : w->toolPanel()->findChildren<QLabel *>())
                QVERIFY2(!l->isVisible() || !l->property("bad").toBool(), qPrintable(id + ": " + l->text()));
            ++n;
        }
        QCOMPARE(n, engine::catalog().size());
    }
    // Looking at a tool must not set off a flood.
    void previewStaysSmall() {
        QByteArray b;
        for (int i = 0; i < 3000; ++i)
            b += "item " + QByteArray::number(i) + '\n';
        ed()->setDoc(Text(b));
        w->newPage(Text(b), "Other");
        for (const char *id : {"combinations", "permutations", "line-combinations", "repeat-text"}) {
            w->showTool(id);
            for (const char *k : {"size", "times", "rows"})
                w->toolPanel()->setOption(k, 1000);
            QTest::qWait(200);
            QPlainTextEdit *box = nullptr;
            for (auto *x : w->toolPanel()->findChildren<QPlainTextEdit *>())
                if (x->isReadOnly())
                    box = x;
            QTRY_VERIFY2_WITH_TIMEOUT(box->toPlainText().contains("item 0"), qPrintable(QString(id) + ": " + box->toPlainText().left(200)), 1000);
        }
    }
    void toolOnText() {
        ed()->insertText("b\na\nc");
        use("sort-lines");
        QCOMPARE(text(), "a\nb\nc");
        QVERIFY(w->page()->ed->doc().modified());
        trigger("&Undo");
        QCOMPARE(text(), "b\na\nc");
        trigger("&Redo");
        QCOMPARE(text(), "a\nb\nc");
        // Options are kept for the next time.
        use("sort-lines", {{"order", "alpha-desc"}});
        QCOMPARE(text(), "c\nb\na");
        w->showTool("reverse-list");
        w->showTool("sort-lines");
        QCOMPARE(w->toolPanel()->findChildren<QComboBox *>().constFirst()->currentData().toString(), "alpha-desc");
    }
    void toolOnSelection() {
        ed()->insertText("one\ntwo\nthree");
        ed()->select({4, 7});
        use("convert-case", {{"style", "upper"}});
        QCOMPARE(text(), "one\nTWO\nthree");
        QCOMPARE(ed()->selection().from(), 4);
        QCOMPARE(ed()->selection().to(), 7);
        ed()->undo();
        QCOMPARE(text(), "one\ntwo\nthree");
    }
    void newTabs() {
        ed()->insertText("a,1\nb,2");
        use("split-text", {{"columns", 2}});
        QCOMPARE(w->pages().size(), 3);
        QCOMPARE(w->pages()[1]->ed->text().read(0, 100), "a\nb\n");
        QCOMPARE(w->pages()[2]->ed->text().read(0, 100), "1\n2\n");
    }
    void badInput() {
        ed()->insertText("a(b");
        use("find-replace", {{"find", "("}, {"regex", true}});
        QVERIFY2(said().contains("unclosed group"), qPrintable(said()));
        QCOMPARE(text(), "a(b");
    }
    void compare() {
        ed()->insertText("one\ntwo\nthree\n");
        w->newPage(Text("one\n2\nthree\nfour\n"), "New");
        use("compare-texts");
        auto *d = w->findChild<DiffView *>();
        QVERIFY(d && d->isVisible());
        d->area->jump(false);
        d->area->setInline(true);
        d->area->jump(true);
        QVERIFY(!d->grab().isNull());
        // The button must work with the comparison in front.
        w->toolPanel()->start();
        QVERIFY(w->working());
        idle();
        QCOMPARE(w->findChildren<DiffView *>().size(), 2);
    }

    void openAndSave() {
        const QString p = file("a.txt", "one\r\ntwo\r\n");
        w->openFiles({p});
        idle();
        QCOMPARE(w->pages().size(), 1); // took the empty tab
        QCOMPARE(text(), "one\r\ntwo\r\n");
        QVERIFY(!ed()->doc().modified());
        QTest::keyClick(ed(), Qt::Key_End, Qt::ControlModifier);
        QTest::keyClicks(ed(), "three");
        QTest::keyClick(ed(), Qt::Key_Return);
        QCOMPARE(text(), "one\r\ntwo\r\nthree\r\n"); // the file's own line ends
        QVERIFY(ed()->doc().modified());
        trigger("&Save");
        idle();
        QCOMPARE(load(p), "one\r\ntwo\r\nthree\r\n");
        QVERIFY(!ed()->doc().modified());
        // Undo still works after saving, although the old text was in the file that was replaced.
        while (ed()->doc().canUndo())
            ed()->undo();
        QCOMPARE(text(), "one\r\ntwo\r\n");
        QVERIFY(ed()->doc().modified());
        trigger("&Save");
        idle();
        QCOMPARE(load(p), "one\r\ntwo\r\n");
        w->openFiles({p});
        QCOMPARE(w->pages().size(), 1);
    }
    void encodings() {
        const QString p = file("latin.txt", QByteArray("caf\xe9 \x80 na\xefve\n"));
        w->openFiles({p});
        idle();
        QCOMPARE(QString::fromUtf8(text()), QString::fromUtf8("café € naïve\n"));
        const QString e = w->page()->encoding;
        QTest::keyClick(ed(), Qt::Key_End, Qt::ControlModifier);
        ed()->insertText(QString::fromUtf8("ü"));
        trigger("&Save");
        idle();
        QCOMPARE(load(p), QByteArray("caf\xe9 \x80 na\xefve\n\xfc"));
        QCOMPARE(w->page()->encoding, e);
        ed()->insertText(QString::fromUtf8("日"));
        asked.clear();
        answer("Save as UTF-8");
        trigger("&Save");
        idle();
        QTRY_COMPARE(w->page()->encoding, "UTF-8");
        idle();
        QCOMPARE(load(p), QByteArray("café € naïve\nü日"));
        QVERIFY2(asked.contains("1 char"), qPrintable(asked));
    }
    // Saving where a second copy doesn't fit. tools/fulldisk.sh runs this on a disk of 100 MB.
    void fullDisk() {
        const QString d = qEnvironmentVariable("TEXTOOLS_SMALL_DISK");
        if (d.isEmpty())
            QSKIP("needs a small disk, see tools/fulldisk.sh");
        QByteArray b;
        for (int i = 0; b.size() < 60'000'000; ++i)
            b += "line " + QByteArray::number(i) + " with some words\n";
        const QString p = d + "/big.txt";
        {
            QFile f(p);
            QVERIFY(f.open(QIODevice::WriteOnly) && f.write(b) == b.size());
        }
        w->openFiles({p});
        idle();
        ed()->insertText("a new first line\n");
        Page *first = w->page();
        // Another tab with a piece of the same file is in the way.
        w->newPage(ed()->text().slice(1000, 40'000'000), "Piece");
        QTabWidget *tabs = w->findChild<QTabWidget *>();
        tabs->setCurrentWidget(first);
        trigger("&Save");
        idle();
        QVERIFY(first->notice->isVisible());
        QVERIFY2(first->notice->label->text().contains("Piece"), qPrintable(first->notice->label->text()));
        tabs->setCurrentIndex(1);
        answer("Discard");
        trigger("&Close tab");
        QTRY_COMPARE(w->pages().size(), 1);
        asked.clear();
        answer("Cancel");
        trigger("&Save");
        idle();
        QTRY_VERIFY(asked.contains("room"));
        QCOMPARE(load(p), b); // nothing done without a yes
        answer("Write into the file");
        trigger("&Save");
        QTRY_VERIFY_WITH_TIMEOUT(!ed()->doc().modified(), 20000);
        idle();
        QVERIFY(load(p) == "a new first line\n" + b);
        QVERIFY(text() == "a new first line\n" + b);
        QVERIFY(!ed()->doc().canUndo());
        QTRY_COMPARE(ed()->text().newlines(), b.count('\n') + 1);
        // And the text can still be worked with.
        use("convert-case", {{"style", "upper"}});
        QVERIFY(text().startsWith("A NEW FIRST LINE\nLINE 0 WITH"));
        ed()->undo();
        QVERIFY(text().startsWith("a new first line\nline 0 with"));
    }
    // Qt 6.8 under GNOME hands out a fixed-width font for lists.
    void listFont() {
        w.reset();
        QApplication::setFont(QFontDatabase::systemFont(QFontDatabase::FixedFont), "QAbstractItemView");
        applyTheme(*qApp, "system"); // as the program does before it makes its window
        w = std::make_unique<MainWindow>();
        w->show();
        QTreeWidget *t = w->findChild<QTreeWidget *>();
        QVERIFY(t);
        QCOMPARE(t->font().family(), QApplication::font().family());
    }
    // The window doesn't wait for a disk that takes its time with the settings.
    void slowSettings() {
        store::flush();
#ifndef Q_OS_WIN // there they are in the registry
        const QString file = QSettings().fileName();
        QLockFile busy(file + ".lock");
        QVERIFY(busy.lock());
#endif
        QElapsedTimer t;
        t.start();
        use("convert-case", {{"style", "upper"}});
        ed()->insertText("some words\n");
        ed()->selectAll();
        use("sort-lines", {{"order", "length"}});
        store::set("tab", 7);
        QCOMPARE(store::get("tab").toInt(), 7);
        const qint64 ms = t.elapsed();
        QVERIFY2(ms < 1000, qPrintable(QString("took %1 ms").arg(ms)));
#ifndef Q_OS_WIN
        // Read past QSettings, which would wait as well.
        QVERIFY(!load(file).contains("tab=7"));
        busy.unlock();
#endif
        store::flush();
        QCOMPARE(QSettings().value("tab").toInt(), 7);
        QCOMPARE(QSettings().value("tool").toString(), "sort-lines");
        QVERIFY(QSettings().value("tools/sort-lines").toString().contains("length"));
        store::remove("tab");
        store::flush();
        QVERIFY(!QSettings().contains("tab"));
    }
    void openFails() {
        w->openFiles({dir.filePath("missing.txt")});
        idle();
        QVERIFY(w->page()->path.isEmpty());
        QVERIFY(w->page()->notice->isVisible());
        // Still a tab that can be used.
        QTest::keyClicks(ed(), "x");
        QCOMPARE(text(), "x");
    }
    void changedOnDisk() {
        const QString p = file("d.txt", "first\n");
        w->openFiles({p});
        idle();
        QTest::qWait(30);
        file("d.txt", "second version\n");
        QEvent e(QEvent::ActivationChange);
        QApplication::sendEvent(w.get(), &e);
        QTRY_VERIFY(w->page()->notice->isVisible());
        w->page()->notice->findChildren<QPushButton *>().constFirst()->click();
        idle();
        QCOMPARE(text(), "second version\n");
    }
    void closing() {
        QTest::keyClicks(ed(), "unsaved");
        asked.clear();
        answer("Cancel");
        trigger("&Close tab");
        QVERIFY(asked.contains("Untitled"));
        QCOMPARE(w->pages().size(), 1);
        QCOMPARE(text(), "unsaved");
        answer("Discard");
        trigger("&Close tab");
        QTRY_COMPARE(w->pages().size(), 1);
        QCOMPARE(text(), "");
        QTest::keyClicks(ed(), "again");
        w->newPage(Text("other"), "Other");
        answer("Cancel");
        w->close();
        QTest::qWait(300);
        QVERIFY(w->isVisible());
    }

    void findAndReplace() {
        ed()->insertText("cat Cat catalog\ncat");
        QTest::keyClick(ed(), Qt::Key_Home, Qt::ControlModifier);
        trigger("&Replace…");
        auto *bar = w->findChild<FindBar *>();
        QVERIFY(bar->isVisible());
        const auto fields = bar->findChildren<QLineEdit *>();
        QCOMPARE(fields.size(), 2);
        QTest::keyClicks(fields[0], "cat");
        fields[1]->setText("dog");
        QTRY_COMPARE(ed()->selection().size(), 3);
        bool told = false;
        QTRY_VERIFY((told = [&] {
            for (QLabel *l : bar->findChildren<QLabel *>())
                if (l->text().contains("4"))
                    return true;
            return false;
        }()));
        const quint64 first = ed()->selection().from();
        bar->find(false);
        QTRY_VERIFY(ed()->selection().from() != first);
        bar->find(true);
        QTRY_COMPARE(ed()->selection().from(), first);
        const auto press = [&](const QString &t) {
            for (QPushButton *b : bar->findChildren<QPushButton *>())
                if (b->text() == t)
                    return b->click();
            QFAIL("no button");
        };
        press("Replace");
        QTRY_COMPARE(text(), "dog Cat catalog\ncat");
        press("Replace all");
        idle();
        QTRY_COMPARE(text(), "dog dog dogalog\ndog");
        ed()->undo();
        QCOMPARE(text(), "dog Cat catalog\ncat");
    }
    void tally() {
        trigger("Tally &counter");
        auto *t = w->findChild<Tally *>();
        QVERIFY(t && t->isVisible());
        const auto press = [&](const QString &s) {
            for (QPushButton *b : t->findChildren<QPushButton *>())
                if (b->text() == s && b->isVisible())
                    return b->click();
            QFAIL(qPrintable("no button " + s));
        };
        press("+");
        press("+");
        press("−");
        press("Copy");
        QCOMPARE(QApplication::clipboard()->text(), "#1: 1\n");
        press("Add counter");
        press("Open as text");
        QCOMPARE(text(), "#1: 1\n#2: 0\n");
    }

    // A file bigger than any memory: opening, moving and typing must stay instant.
    void hugeFile() {
        const QString p = dir.filePath("huge.txt");
        const quint64 size = 1ull << 40;
        {
            QFile f(p);
            QVERIFY(f.open(QIODevice::ReadWrite));
#ifdef Q_OS_WIN
            if (QProcess::execute("fsutil", {"sparse", "setflag", p}))
                QSKIP("can't make a sparse file");
#endif
            if (!f.resize(qint64(size)))
                QSKIP("the disk can't hold a sparse file of 1 TB");
            f.write("first line\nsecond line\n");
            f.seek(qint64(size) / 2);
            f.write("\nhalf way there\n");
            f.seek(qint64(size) - 20);
            f.write("\nthe very last line\n");
        }
        QElapsedTimer t;
        qint64 worst = 0;
        const auto timed = [&](const char *what, auto f) {
            t.restart();
            f();
            ed()->viewport()->repaint();
            const qint64 ms = t.elapsed();
            worst = qMax(worst, ms);
            qInfo("  %-22s %lld ms", what, ms);
        };
        t.start();
        w->openFiles({p});
        idle();
        qInfo("  %-22s %lld ms", "open", t.elapsed());
        QVERIFY(t.elapsed() < 3000);
        QCOMPARE(ed()->text().size(), size);
        timed("to the end", [&] { QTest::keyClick(ed(), Qt::Key_End, Qt::ControlModifier); });
        QCOMPARE(ed()->selection().cursor, size);
        timed("page up", [&] { QTest::keyClick(ed(), Qt::Key_PageUp); });
        for (int f : {100, 500, 900}) {
            QScrollBar *b = ed()->verticalScrollBar();
            timed("drag the scroll bar", [&] { b->setValue(int(double(b->maximum()) * f / 1000)); });
            QVERIFY(qAbs(double(ed()->topPosition()) / double(size) - f / 1000.0) < 0.02);
        }
        timed("select in the middle", [&] { ed()->select({size / 2 + 1, size / 2 + 5}, true); });
        timed("type", [&] { QTest::keyClicks(ed(), "HALF"); });
        QCOMPARE(ed()->text().read(size / 2 + 1, 14), "HALF way there");
        timed("cut 300 GB", [&] {
            ed()->select({1ull << 30, 300ull << 30});
            ed()->cut();
        });
        QCOMPARE(ed()->text().size(), size - (299ull << 30));
        timed("paste it elsewhere", [&] {
            QTest::keyClick(ed(), Qt::Key_Home, Qt::ControlModifier);
            ed()->paste();
        });
        QCOMPARE(ed()->text().size(), size);
        timed("undo three times", [&] {
            ed()->undo();
            ed()->undo();
            ed()->undo();
        });
        QCOMPARE(ed()->text().read(size - 19, 18), "the very last line");
        QVERIFY2(worst < 200, "something took too long");
    }
    // The window has to answer while a tool works on something big.
    void staysResponsive() {
        QByteArray line = "the quick brown fox jumps over the lazy dog 12345\n", b;
        while (b.size() < (64 << 20))
            b += line;
        const QString p = file("big.txt", b);
        b.clear();
        w->openFiles({p});
        idle();
        w->showTool("sort-lines");
        w->toolPanel()->start();
        qint64 worst = 0;
        QElapsedTimer t;
        while (w->working()) {
            t.restart();
            ed()->verticalScrollBar()->setValue(ed()->verticalScrollBar()->value() + 500);
            QCoreApplication::processEvents();
            ed()->viewport()->repaint();
            worst = qMax(worst, t.elapsed());
            QTest::qSleep(4);
        }
        qInfo("  longest wait while sorting 64 MB: %lld ms", worst);
        QVERIFY(worst < 150);
        QVERIFY(ed()->doc().modified() || said().contains("Nothing"));
        // Cancelling leaves the text alone.
        const Text before = ed()->text();
        w->showTool("encrypt-text");
        w->toolPanel()->setOption("password", "x");
        w->toolPanel()->start();
        QVERIFY(w->working());
        for (QPushButton *x : w->toolPanel()->findChildren<QPushButton *>())
            if (x->text() == "Cancel")
                x->click();
        idle();
        QVERIFY(ed()->text().sameAs(before));
        QVERIFY(!ed()->locked());
    }

    void updates() {
        QVERIFY(Updater::newer("1.10.0", "1.9.3"));
        QVERIFY(!Updater::newer("1.0.0", "1.0.0"));
        QVERIFY(!Updater::newer("", "1.0.0"));
        QTcpServer s;
        QVERIFY(s.listen(QHostAddress::LocalHost));
        QByteArray body, seen;
        connect(&s, &QTcpServer::newConnection, this, [&] {
            QTcpSocket *c = s.nextPendingConnection();
            connect(c, &QTcpSocket::readyRead, c, [&, c] {
                seen += c->readAll();
                c->write("HTTP/1.1 200 OK\r\nContent-Length: " + QByteArray::number(body.size()) + "\r\nConnection: close\r\n\r\n" + body);
                c->disconnectFromHost();
            });
        });
        const QString base = QStringLiteral("http://127.0.0.1:%1/").arg(s.serverPort());
        qputenv("TEXTOOLS_UPDATE_URL", (base + "latest").toUtf8());
        const QString app = dir.filePath("Textools.AppImage");
        file("Textools.AppImage", "old program");
        qputenv("APPIMAGE", app.toUtf8());
#ifndef Q_OS_WIN
        const QByteArray program = "new program";
        const auto offer = [&](const QByteArray &sum) {
            body = R"({"tag_name":"v99.0.0","html_url":"http://x/","assets":[{"name":"textools-99.0.0-x86_64.AppImage","browser_download_url":")" + base.toUtf8() + R"(file","digest":"sha256:)" + sum + R"("}]})";
        };
        // A damaged download is refused...
        offer(QByteArray(64, '0'));
        Updater bad;
        QSignalSpy have(&bad, &Updater::available), failed(&bad, &Updater::failed);
        bad.check(true);
        QTRY_COMPARE(have.size(), 1);
        body = program;
        bad.install();
        QTRY_COMPARE(failed.size(), 1);
        QCOMPARE(load(app), "old program");
        QVERIFY(!QFile::exists(app + ".new"));
        // ...and a good one takes the place of the program.
        offer(QCryptographicHash::hash(program, QCryptographicHash::Sha256).toHex());
        Updater good;
        QSignalSpy have2(&good, &Updater::available), done(&good, &Updater::installed);
        good.check(false);
        QTRY_COMPARE(have2.size(), 1);
        body = program;
        good.install();
        QTRY_COMPARE(done.size(), 1);
        QCOMPARE(load(app), program);
        QVERIFY(QFileInfo(app).isExecutable());
        QVERIFY(!seen.contains(qgetenv("USER")));
#endif
        // Nothing newer: only says so when asked.
        body = R"({"tag_name":"v0.0.1"})";
        Updater old;
        QSignalSpy none(&old, &Updater::nothing);
        old.check(true);
        QTRY_COMPARE(none.size(), 1);
        qunsetenv("APPIMAGE");
        qunsetenv("TEXTOOLS_UPDATE_URL");
    }
};
QTEST_MAIN(UiTest)
#include "ui.moc"
