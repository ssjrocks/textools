#include "mainwindow.h"
#include "diffview.h"
#include "findbar.h"
#include "log.h"
#include "tally.h"
#include "theme.h"
#include "toollist.h"
#include "updater.h"
#include <QApplication>
#include <QCloseEvent>
#include <QDesktopServices>
#include <QDir>
#include <QFileDialog>
#include <QFileInfo>
#include <QFontDatabase>
#include <QInputDialog>
#include <QLabel>
#include <QMenuBar>
#include <QMessageBox>
#include <QMimeData>
#include <QProcess>
#include <QProgressBar>
#include <QPushButton>
#include <QScreen>
#include <QSettings>
#include <QSplitter>
#include <QStatusBar>
#include <QStyleHints>
#include <QTabBar>
#include <QTabWidget>
#include <QToolBar>
#include <QToolButton>
#include <QVBoxLayout>

// The job is over; keep it just long enough to read the results.
static std::shared_ptr<Job> over(std::unique_ptr<Job> &j) {
    return {j.release(), [](Job *x) { x->deleteLater(); }};
}

Notice::Notice(QWidget *parent) : QWidget(parent) {
    setObjectName("note");
    setAttribute(Qt::WA_StyledBackground);
    row = new QHBoxLayout(this);
    row->setContentsMargins(12, 6, 8, 6);
    label = new QLabel;
    label->setWordWrap(true);
    row->addWidget(label, 1);
    hide();
}
void Notice::tell(const QString &s, const QList<std::pair<QString, std::function<void()>>> &buttons) {
    for (QWidget *w : std::as_const(made))
        w->deleteLater();
    made.clear();
    label->setText(s);
    for (const auto &[t, f] : buttons) {
        auto *b = new QPushButton(t);
        connect(b, &QPushButton::clicked, this, [this, f] {
            hide();
            if (f)
                f();
        });
        row->addWidget(b);
        made << b;
    }
    setVisible(!s.isEmpty());
}

Page::Page(quint64 i, QWidget *parent) : QWidget(parent), id(i) {
    auto *l = new QVBoxLayout(this);
    l->setContentsMargins(0, 0, 0, 0);
    l->setSpacing(0);
    notice = new Notice;
    ed = new Editor;
    ed->setPlaceholder(tr("Type or paste here, or drop a file of any size."));
    l->addWidget(notice);
    l->addWidget(ed, 1);
    setFocusProxy(ed);
}
QString Page::name() const { return path.isEmpty() ? title : QFileInfo(path).fileName(); }
bool Page::blank() const { return path.isEmpty() && !busy() && ed->text().isEmpty() && !ed->doc().canUndo(); }

// ---------------------------------------------------------------------------- window

MainWindow::MainWindow() : prefs(Prefs::load()), catalog(engine::catalog()) {
    setWindowTitle("Textools");
    setAcceptDrops(true);
    tabs = new QTabWidget;
    tabs->setDocumentMode(true);
    tabs->setMovable(true);
    tabs->setTabsClosable(true);
    tabs->tabBar()->setElideMode(Qt::ElideMiddle);
    tabs->tabBar()->setExpanding(false);
    list = new ToolList(catalog);
    panel = new ToolPanel(catalog);
    find = new FindBar;
    top = new Notice;
    updater = new Updater(this);

    auto *middle = new QWidget;
    auto *m = new QVBoxLayout(middle);
    m->setContentsMargins(0, 0, 0, 0);
    m->setSpacing(0);
    m->addWidget(find);
    m->addWidget(tabs, 1);
    split = new QSplitter;
    split->setHandleWidth(4);
    split->addWidget(list);
    split->addWidget(middle);
    split->addWidget(panel);
    split->setStretchFactor(1, 1);
    split->setCollapsible(1, false);
    list->setMinimumWidth(150);
    panel->setMinimumWidth(270);
    split->setSizes({215, 720, 345});
    auto *all = new QWidget;
    auto *v = new QVBoxLayout(all);
    v->setContentsMargins(0, 0, 0, 0);
    v->setSpacing(0);
    v->addWidget(top);
    v->addWidget(split, 1);
    setCentralWidget(all);

    work = new QLabel;
    small = new QProgressBar;
    small->setTextVisible(false);
    small->setFixedWidth(90);
    small->hide();
    const auto field = [&](const QString &tip) {
        auto *b = new QToolButton;
        b->setToolTip(tip);
        b->setFocusPolicy(Qt::TabFocus);
        statusBar()->addPermanentWidget(b);
        return b;
    };
    statusBar()->addPermanentWidget(work);
    statusBar()->addPermanentWidget(small);
    where = field(tr("Go to a line (Ctrl+G)"));
    amount = field(tr("Count words and characters"));
    enc = field(tr("Text encoding"));
    ends = field(tr("Line endings"));
    connect(where, &QToolButton::clicked, this, &MainWindow::goToLine);
    connect(amount, &QToolButton::clicked, this, [this] { showTool("count-text"); });
    connect(enc, &QToolButton::clicked, this, &MainWindow::encodingMenu);
    connect(ends, &QToolButton::clicked, this, &MainWindow::eolMenu);

    menus();
    connect(tabs, &QTabWidget::currentChanged, this, &MainWindow::currentChanged);
    connect(tabs, &QTabWidget::tabCloseRequested, this, [this](int i) { closeTab(i); });
    connect(list, &ToolList::chosen, this, &MainWindow::showTool);
    connect(find, &FindBar::say, this, [this](const QString &s) { say(s); });
    connect(find, &FindBar::replaceAll, this, [this](const QJsonObject &o) {
        if (Page *p = page()) {
            ToolRun r;
            r.id = "find-replace";
            r.name = tr("Replace all");
            r.options = o;
            r.inputs = {p->id};
            run(r);
        }
    });
    panel->textOf = [this](quint64 id, bool selection) {
        Page *p = pageOf(id);
        if (!p)
            return Text();
        const Sel s = p->ed->selection();
        return selection && !s.empty() ? p->ed->text().slice(s.from(), s.to()) : p->ed->text();
    };
    connect(panel, &ToolPanel::run, this, &MainWindow::run);
    connect(panel, &ToolPanel::cancel, this, [this] { if (job) job->cancel(); });
    connect(panel, &ToolPanel::undo, this, [this] {
        if (Page *p = pageOf(doingPage))
            p->ed->undo();
    });
    connect(panel, &ToolPanel::openFileFor, this, [this](int) {
        openFiles(QFileDialog::getOpenFileNames(this, tr("Open")));
    });
    connect(updater, &Updater::available, this, [this](const QString &ver) {
        const bool self = !Updater::assetEnd().isEmpty();
        top->tell(tr("Textools %1 is available. You have %2.").arg(ver, engine::version()),
                  {{self ? tr("Update now") : tr("Open download page"), [this, self] {
                        if (!self) {
                            QDesktopServices::openUrl(QUrl(updater->page));
                            return;
                        }
                        top->tell(tr("Downloading the update…"), {{tr("Cancel"), [this] { updater->cancel(); }}});
                        updater->install();
                    }},
                   {tr("What's new"), [this] { QDesktopServices::openUrl(QUrl(updater->page)); }},
                   {tr("Later"), {}}});
    });
    connect(updater, &Updater::progress, this, [this](double f) { top->label->setText(tr("Downloading the update… %1 %").arg(int(f * 100))); });
    connect(updater, &Updater::nothing, this, [this](const QString &s) { say(s, 10000); });
    connect(updater, &Updater::failed, this, [this](const QString &s) { top->tell(s, {{tr("Open download page"), [this] { QDesktopServices::openUrl(QUrl(updater->page)); }}, {tr("Close"), {}}}); });
    connect(updater, &Updater::ready, this, [this](const QString &file, const QStringList &args) {
        top->tell(tr("The update is ready."), {{tr("Install and restart"), [this, file, args] {
                      askToClose([this, file, args] {
                          if (QProcess::startDetached(file, args))
                              qApp->quit();
                          else
                              top->tell(tr("The installer couldn't be started."), {{tr("Close"), {}}});
                      });
                  }},
                  {tr("Later"), {}}});
    });
    connect(updater, &Updater::installed, this, [this] {
        top->tell(tr("The update is installed. It is used from the next start."), {{tr("Restart now"), [this] {
                      askToClose([] {
                          const QString app = qEnvironmentVariable("APPIMAGE");
                          QProcess::startDetached(app.isEmpty() ? QCoreApplication::applicationFilePath() : app, {});
                          qApp->quit();
                      });
                  }},
                  {tr("Later"), {}}});
    });

    slow.setInterval(100);
    connect(&slow, &QTimer::timeout, this, &MainWindow::updateStatus);
    connect(QGuiApplication::styleHints(), &QStyleHints::colorSchemeChanged, this, [this] { applyTheme(*qApp, prefs.theme); });

    QSettings s;
    // Leaves room for the frame on small screens.
    const QSize room = QGuiApplication::primaryScreen()->availableSize() - QSize(16, 48);
    resize(QSize(1280, 800).boundedTo(room));
    restoreGeometry(s.value("window").toByteArray());
    if (s.contains("split"))
        split->restoreState(s.value("split").toByteArray());
    newPage();
    showTool(s.value("tool", "sort-lines").toString());
    applyPrefs();
    page()->ed->setFocus();
    if (prefs.updates)
        QTimer::singleShot(3000, this, [this] { updater->check(false); });
}

void MainWindow::menus() {
    const auto add = [&](QMenu *m, const QString &id, const QString &t, const QKeySequence &k, auto f, const QString &ic = {}) {
        auto *a = new QAction(t, this);
        if (!k.isEmpty())
            a->setShortcut(k);
        if (!ic.isEmpty())
            a->setIcon(icon(ic));
        a->setIconVisibleInMenu(false);
        connect(a, &QAction::triggered, this, f);
        m->addAction(a);
        act[id] = a;
        return a;
    };
    const auto ed = [this](auto f) {
        return [this, f] {
            if (Page *p = page())
                f(p->ed);
        };
    };
    QMenu *f = menuBar()->addMenu(tr("&File"));
    add(f, "new", tr("&New"), QKeySequence::New, [this] { newPage(); }, "new");
    add(f, "open", tr("&Open…"), QKeySequence::Open, [this] {
        openFiles(QFileDialog::getOpenFileNames(this, tr("Open"), page() && !page()->path.isEmpty() ? QFileInfo(page()->path).path() : QString()));
    }, "open");
    recent = f->addMenu(tr("Open &recent"));
    connect(recent, &QMenu::aboutToShow, this, &MainWindow::fillRecent);
    fillRecent();
    f->addSeparator();
    add(f, "save", tr("&Save"), QKeySequence::Save, [this] { save(page(), false); }, "save");
    add(f, "saveas", tr("Save &as…"), QKeySequence("Ctrl+Shift+S"), [this] { save(page(), true); });
    add(f, "reload", tr("Re&load from disk"), {}, [this] {
        Page *p = page();
        if (p->ed->doc().modified() && QMessageBox::question(this, tr("Reload"), tr("Throw away your changes to %1 and read the file again?").arg(p->name())) != QMessageBox::Yes)
            return;
        openFile(p->path, p->encoding, p);
    });
    f->addSeparator();
    add(f, "close", tr("&Close tab"), QKeySequence("Ctrl+W"), [this] { closeTab(tabs->currentIndex()); });
    add(f, "quit", tr("&Quit"), QKeySequence("Ctrl+Q"), [this] { close(); });

    QMenu *e = menuBar()->addMenu(tr("&Edit"));
    add(e, "undo", tr("&Undo"), QKeySequence::Undo, ed([](Editor *x) { x->undo(); }), "undo");
    add(e, "redo", tr("&Redo"), QKeySequence::Redo, ed([](Editor *x) { x->undo(true); }), "redo");
    e->addSeparator();
    add(e, "cut", tr("Cu&t"), QKeySequence::Cut, ed([](Editor *x) { x->cut(); }));
    add(e, "copy", tr("&Copy"), QKeySequence::Copy, ed([](Editor *x) { x->copy(); }));
    add(e, "paste", tr("&Paste"), QKeySequence::Paste, ed([](Editor *x) { x->paste(); }));
    add(e, "all", tr("Select &all"), QKeySequence::SelectAll, ed([](Editor *x) { x->selectAll(); }));
    e->addSeparator();
    add(e, "find", tr("&Find…"), QKeySequence::Find, [this] { find->open(false); }, "find");
    add(e, "replace", tr("&Replace…"), QKeySequence("Ctrl+H"), [this] { find->open(true); });
    add(e, "next", tr("Find &next"), QKeySequence("F3"), [this] {
        if (DiffView *d = diffPage()) d->area->jump(false);
        else find->find(false);
    });
    add(e, "prev", tr("Find pre&vious"), QKeySequence("Shift+F3"), [this] {
        if (DiffView *d = diffPage()) d->area->jump(true);
        else find->find(true);
    });
    add(e, "goto", tr("&Go to line…"), QKeySequence("Ctrl+G"), [this] { goToLine(); });
    e->addSeparator();
    add(e, "forget", tr("Clear undo &history"), {}, [this] {
        quint64 n = 0;
        for (Page *p : pages()) {
            n += p->ed->doc().historyBytes();
            p->ed->doc().forgetHistory();
        }
        say(n ? tr("Freed %1 on the disk.").arg(engine::size(n)) : tr("Undo history cleared."));
        updateActions();
    });
    add(e, "settings", tr("&Settings…"), QKeySequence("Ctrl+,"), [this] { settings(); });

    QMenu *v = menuBar()->addMenu(tr("&View"));
    QAction *w = add(v, "wrap", tr("&Wrap lines"), QKeySequence("Alt+Z"), [this] {
        prefs.wrap = act["wrap"]->isChecked();
        prefs.store();
        applyPrefs();
    }, "wrap");
    w->setCheckable(true);
    v->addSeparator();
    add(v, "in", tr("Larger text"), QKeySequence::ZoomIn, [this] { zoom(1); });
    act["in"]->setShortcuts({QKeySequence("Ctrl++"), QKeySequence("Ctrl+=")});
    add(v, "out", tr("Smaller text"), QKeySequence::ZoomOut, [this] { zoom(-1); });
    add(v, "zero", tr("Normal text size"), QKeySequence("Ctrl+0"), [this] { zoom(0); });
    v->addSeparator();
    for (auto [id, name, key, x] : {std::tuple{"side", tr("Tool &list"), "F8", (QWidget *)list}, std::tuple{"opts", tr("Tool &options"), "F9", (QWidget *)panel}}) {
        QAction *a = add(v, id, name, QKeySequence(key), [this, id, x] { x->setVisible(act[id]->isChecked()); });
        a->setCheckable(true);
        a->setChecked(true);
    }
    v->addSeparator();
    add(v, "nexttab", tr("Next tab"), QKeySequence("Ctrl+Tab"), [this] { tabs->setCurrentIndex((tabs->currentIndex() + 1) % qMax(1, tabs->count())); });
    add(v, "prevtab", tr("Previous tab"), QKeySequence("Ctrl+Shift+Tab"), [this] { tabs->setCurrentIndex((tabs->currentIndex() + tabs->count() - 1) % qMax(1, tabs->count())); });

    QMenu *t = menuBar()->addMenu(tr("&Tools"));
    add(t, "search", tr("&Search tools"), QKeySequence("Ctrl+K"), [this] {
        list->show();
        act["side"]->setChecked(true);
        list->focusSearch();
    }, "tools");
    add(t, "run", tr("&Run the chosen tool"), QKeySequence("Ctrl+Return"), [this] { panel->start(); });
    act["run"]->setShortcuts({QKeySequence("Ctrl+Return"), QKeySequence("Ctrl+Enter")});
    t->addSeparator();
    QMap<QString, QMenu *> sub;
    for (const auto &x : std::as_const(catalog)) {
        const QString c = x[QLatin1String("category")].toString(), id = x[QLatin1String("id")].toString();
        if (!sub.contains(c))
            sub[c] = t->addMenu(c);
        QAction *a = sub[c]->addAction(x[QLatin1String("name")].toString(), this, [this, id] { showTool(id); });
        a->setStatusTip(x[QLatin1String("summary")].toString());
    }
    t->addSeparator();
    add(t, "tally", tr("Tally &counter"), {}, [this] { tally(); });

    QMenu *h = menuBar()->addMenu(tr("&Help"));
    add(h, "updates", tr("Look for &updates"), {}, [this] {
        say(tr("Looking for updates…"));
        updater->check(true);
    });
    add(h, "log", tr("Open the &log file"), {}, [] { QDesktopServices::openUrl(QUrl::fromLocalFile(logPath())); });
    add(h, "about", tr("&About Textools"), {}, [this] { about(); });

    QToolBar *b = addToolBar(tr("Main"));
    b->setMovable(false);
    b->setIconSize({18, 18});
    b->setContextMenuPolicy(Qt::PreventContextMenu);
    for (const char *id : {"new", "open", "save", "", "undo", "redo", "", "find", "wrap"}) {
        if (!*id) {
            b->addSeparator();
            continue;
        }
        QAction *a = act[id];
        const QString plain = a->text().remove('&').remove(QStringLiteral("…"));
        a->setToolTip(a->shortcut().isEmpty() ? plain : QStringLiteral("%1 (%2)").arg(plain, a->shortcut().toString(QKeySequence::NativeText)));
        b->addAction(a);
    }
}

Page *MainWindow::page() const { return qobject_cast<Page *>(tabs->currentWidget()); }
DiffView *MainWindow::diffPage() const { return qobject_cast<DiffView *>(tabs->currentWidget()); }
Page *MainWindow::pageOf(quint64 id) const {
    for (Page *p : pages())
        if (p->id == id)
            return p;
    return nullptr;
}
QList<Page *> MainWindow::pages() const {
    QList<Page *> v;
    for (int i = 0; i < tabs->count(); ++i)
        if (auto *p = qobject_cast<Page *>(tabs->widget(i)))
            v << p;
    return v;
}
void MainWindow::say(const QString &s, int ms) { statusBar()->showMessage(s, ms); }

Page *MainWindow::newPage(const Text &t, const QString &title, bool show) {
    auto *p = new Page(nextId++);
    p->title = title.isEmpty() ? (untitled++ ? tr("Untitled %1").arg(untitled) : tr("Untitled")) : title;
    p->ed->setEditorFont(prefs.font);
    p->ed->setTabWidth(prefs.tab);
    p->ed->setWrap(prefs.wrap);
    p->ed->setDoc(t);
    if (!t.isEmpty())
        p->ed->doc().markUnsaved();
    connect(p->ed, &Editor::changed, this, [this, p] {
        updateTitles();
        updateActions();
        updateStatus();
        if (p == page()) {
            feedPanel();
            panel->textChanged();
        }
    });
    connect(p->ed, &Editor::moved, this, [this, p] {
        updateStatus();
        if (p == page())
            feedPanel();
    });
    connect(p->ed, &Editor::say, this, [this](const QString &s) { say(s); });
    connect(p->ed, &Editor::zoom, this, &MainWindow::zoom);
    connect(p->ed, &Editor::filesDropped, this, &MainWindow::openFiles);
    connect(p->ed, &Editor::menuWanted, this, [this, p](const QPoint &at) {
        QMenu m;
        const bool some = !p->ed->selection().empty();
        for (const char *id : {"undo", "redo", "", "cut", "copy", "paste", "", "all"}) {
            if (*id)
                m.addAction(act[id]);
            else
                m.addSeparator();
        }
        act["cut"]->setEnabled(some);
        act["copy"]->setEnabled(some);
        m.exec(at);
        act["cut"]->setEnabled(true);
        act["copy"]->setEnabled(true);
    });
    const int i = tabs->addTab(p, p->name());
    if (show)
        tabs->setCurrentIndex(i);
    count(p);
    updateTitles();
    feedPanel();
    return p;
}

// ---------------------------------------------------------------------------- files

void MainWindow::openFiles(const QStringList &paths) {
    for (const QString &f : paths) {
        const QString path = QFileInfo(f).absoluteFilePath();
        Page *there = nullptr;
        for (Page *p : pages())
            if (p->path == path)
                there = p;
        if (there)
            tabs->setCurrentWidget(there);
        else if (QFileInfo(path).isDir())
            say(tr("%1 is a folder.").arg(path));
        else
            openFile(path);
    }
}
Page *MainWindow::openFile(const QString &path, const QString &encoding, Page *into) {
    if (into && into->busy()) {
        say(tr("Something is still working on this text."));
        return into;
    }
    Page *p = into ? into : page();
    if (!into && (!p || !p->blank()))
        p = newPage();
    p->path = path;
    p->told = false;
    p->counting.reset();
    p->notice->hide();
    p->ed->setLocked(true);
    p->opening = std::make_unique<Job>(QJsonObject{{"job", "open"}, {"path", path}, {"encoding", encoding}}, QList<Text>{}, nullptr);
    slow.start();
    updateTitles();
    connect(p->opening.get(), &Job::finished, p, [this, p, path, fresh = !into] {
        const auto j = over(p->opening);
        p->ed->setLocked(false);
        updateStatus();
        if (!j->error().isEmpty()) {
            if (fresh)
                p->path.clear();
            updateTitles();
            if (!j->cancelled())
                p->notice->tell(j->error(), {{tr("Close"), {}}});
            return;
        }
        const QJsonObject &r = j->info();
        p->encoding = r["encoding"].toString();
        p->bom = r["bom"].toBool();
        p->ed->setDoc(j->texts().value(0));
        if (r["binary"].toBool())
            p->notice->tell(tr("This doesn't look like a text file. You can look at it, but be careful with saving."), {{tr("OK"), {}}});
        remember(path);
        count(p);
        updateTitles();
        updateActions();
        if (p == page())
            feedPanel();
    });
    return p;
}

// Counts the lines in the background, for line numbers and jumps.
void MainWindow::count(Page *p) {
    p->counting.reset();
    if (p->ed->text().newlines() >= 0) {
        p->ed->lineCountChanged();
        return;
    }
    p->counting = std::make_unique<Job>(QJsonObject{{"job", "index"}}, QList<Text>{p->ed->text()}, nullptr);
    slow.start();
    connect(p->counting.get(), &Job::finished, p, [this, p] {
        const auto j = over(p->counting);
        p->ed->lineCountChanged();
        updateStatus();
        if (!j->error().isEmpty() && !j->cancelled())
            p->notice->tell(j->error(), {{tr("Close"), {}}});
    });
}

void MainWindow::save(Page *p, bool as, std::function<void()> then) {
    if (!p)
        return;
    if (p->busy()) {
        say(tr("Something is still working on this text."));
        return;
    }
    QString path = p->path;
    if (as || path.isEmpty()) {
        const QString start = path.isEmpty() ? QDir::homePath() + '/' + p->title + ".txt" : path;
        path = QFileDialog::getSaveFileName(this, tr("Save as"), start);
        if (path.isEmpty())
            return;
    }
    write(p, path, p->encoding, p->bom, false, false, std::move(then));
}
void MainWindow::write(Page *p, const QString &path, const QString &e, bool bom, bool lost, bool inPlace, std::function<void()> then) {
    const Text t = p->ed->text();
    p->ed->setLocked(true);
    if (inPlace) {
        // Nothing may read the file while it changes.
        p->counting.reset();
        find->stop();
    }
    p->saving = std::make_unique<Job>(QJsonObject{{"job", "save"}, {"path", path}, {"encoding", e}, {"bom", bom}, {"allow_lost", lost}, {"allow_in_place", inPlace}}, QList<Text>{t}, nullptr);
    slow.start();
    connect(p->saving.get(), &Job::finished, p, [=, this] {
        const auto j = over(p->saving);
        p->ed->setLocked(false);
        updateStatus();
        const QJsonObject &r = j->info();
        if (!j->error().isEmpty()) {
            closing = false;
            if (!j->cancelled())
                p->notice->tell(j->error(), {{tr("Save somewhere else…"), [this, p] { save(p, true); }}, {tr("Close"), {}}});
            return;
        }
        if (r["need"].toString() == "lost") {
            QMessageBox m(QMessageBox::Question, tr("Save"), tr("%1 characters don't exist in %2. They would become question marks.").arg(engine::number(quint64(r["lost"].toInteger())), e), QMessageBox::Cancel, this);
            const auto *u = m.addButton(tr("Save as UTF-8"), QMessageBox::AcceptRole);
            const auto *a = m.addButton(tr("Save anyway"), QMessageBox::DestructiveRole);
            m.exec();
            if (m.clickedButton() == u)
                write(p, path, "UTF-8", false, false, inPlace, then);
            else if (m.clickedButton() == a)
                write(p, path, e, bom, true, inPlace, then);
            else
                closing = false;
            return;
        }
        if (r["need"].toString() == "in-place") {
            QStringList others;
            for (Page *o : pages())
                if (o != p && o->ed->text().uses(path))
                    others << o->name();
            for (int i = 0; i < tabs->count(); ++i)
                if (auto *d = qobject_cast<DiffView *>(tabs->widget(i)); d && d->uses(path))
                    others << tabs->tabText(i);
            if (job) {
                closing = false;
                p->notice->tell(tr("There is no room for a second copy, so the file itself has to be changed. Save again when the running tool has finished."), {{tr("OK"), {}}});
                return;
            }
            if (!others.isEmpty()) {
                closing = false;
                p->notice->tell(tr("There is no room for a second copy, so the file itself has to be changed. Close these tabs first, they still read from it: %1").arg(others.join(", ")), {{tr("OK"), {}}});
                return;
            }
            QMessageBox m(QMessageBox::Warning, tr("Save"), tr("There isn't enough room on this disk for a second copy of the file.\n\nTextools can write the changes straight into it instead (%1 to write). It can't be cancelled, a power cut meanwhile would damage the file, and undo starts afresh in all tabs.").arg(engine::size(quint64(r["moved"].toInteger() + r["written"].toInteger()))), QMessageBox::Cancel, this);
            const auto *go = m.addButton(tr("Write into the file"), QMessageBox::AcceptRole);
            m.exec();
            if (m.clickedButton() == go)
                write(p, path, e, bom, lost, true, then);
            else
                closing = false;
            return;
        }
        if (r["in_place"].toBool()) {
            // Whatever still points into the old content of the file is worthless now.
            Editor::forgetClip(path);
            for (Page *o : pages())
                o->ed->doc().forgetHistory();
        }
        const QList<Text> now = j->texts();
        const bool same = p->ed->text().sameAs(t);
        p->ed->doc().saved(t, now.isEmpty() ? nullptr : &now[0]);
        p->path = path;
        p->encoding = e;
        p->bom = bom;
        p->told = false;
        p->notice->hide();
        if (same)
            p->ed->refresh();
        count(p);
        remember(path);
        updateTitles();
        updateActions();
        say(tr("Saved %1 (%2)").arg(p->name(), engine::size(quint64(r["saved"].toInteger()))));
        if (then)
            then();
    });
}

void MainWindow::closeTab(int i, std::function<void()> then) {
    QWidget *w = tabs->widget(i);
    auto *p = qobject_cast<Page *>(w);
    const auto gone = [this, w, then] {
        if (auto *q = qobject_cast<Page *>(w); q && job && doingPage == q->id)
            job->cancel();
        const int k = tabs->indexOf(w);
        if (k >= 0)
            tabs->removeTab(k);
        w->deleteLater();
        if (then)
            then();
        else if (!tabs->count())
            newPage();
        feedPanel();
    };
    if (p && p->saving) {
        say(tr("This text is being saved."));
        closing = false;
        return;
    }
    if (p && p->ed->doc().modified() && !(p->path.isEmpty() && p->ed->text().isEmpty())) {
        tabs->setCurrentIndex(i);
        QMessageBox m(QMessageBox::Question, tr("Close"), tr("Save the changes to %1?").arg(p->name()), QMessageBox::Save | QMessageBox::Discard | QMessageBox::Cancel, this);
        m.setDefaultButton(QMessageBox::Save);
        switch (m.exec()) {
        case QMessageBox::Save:
            save(p, false, gone);
            return;
        case QMessageBox::Discard:
            break;
        default:
            closing = false;
            return;
        }
    }
    gone();
}
// Goes through the unsaved texts one by one, then calls `then`.
void MainWindow::askToClose(std::function<void()> then) {
    closing = true;
    for (Page *p : pages())
        if (p->saving || (p->ed->doc().modified() && !(p->path.isEmpty() && p->ed->text().isEmpty()))) {
            closeTab(tabs->indexOf(p), [this, then] { if (closing) askToClose(then); });
            return;
        }
    then();
}
void MainWindow::closeEvent(QCloseEvent *e) {
    for (Page *p : pages())
        if (p->saving || (p->ed->doc().modified() && !(p->path.isEmpty() && p->ed->text().isEmpty()))) {
            e->ignore();
            askToClose([this] { close(); });
            return;
        }
    QSettings s;
    s.setValue("window", saveGeometry());
    s.setValue("split", split->saveState());
    if (job)
        job->cancel();
    e->accept();
}
void MainWindow::dragEnterEvent(QDragEnterEvent *e) {
    if (e->mimeData()->hasUrls())
        e->acceptProposedAction();
}
void MainWindow::dropEvent(QDropEvent *e) {
    QStringList f;
    for (const QUrl &u : e->mimeData()->urls())
        if (u.isLocalFile())
            f << u.toLocalFile();
    openFiles(f);
}
void MainWindow::changeEvent(QEvent *e) {
    QMainWindow::changeEvent(e);
    if (e->type() == QEvent::ActivationChange && isActiveWindow())
        QTimer::singleShot(50, this, &MainWindow::checkDisk);
}
void MainWindow::checkDisk() {
    for (Page *p : pages()) {
        if (p->path.isEmpty() || p->busy() || p->told || !p->ed->text().changedOnDisk())
            continue;
        p->told = true;
        p->notice->tell(tr("Another program changed this file. What you see may no longer match it."),
                        {{tr("Load again"), [this, p] { openFile(p->path, p->encoding, p); }}, {tr("Ignore"), {}}});
    }
}
void MainWindow::remember(const QString &path) {
    QSettings s;
    QStringList v = s.value("recent").toStringList();
    v.removeAll(path);
    v.prepend(path);
    s.setValue("recent", v.mid(0, 12));
}
void MainWindow::fillRecent() {
    recent->clear();
    const QStringList v = QSettings().value("recent").toStringList();
    for (const QString &f : v)
        recent->addAction(QDir::toNativeSeparators(f).replace('&', "&&"), this, [this, f] { openFiles({f}); });
    if (!v.isEmpty()) {
        recent->addSeparator();
        recent->addAction(tr("Clear this list"), this, [] { QSettings().remove("recent"); });
    } else {
        recent->addAction(tr("Nothing yet"))->setEnabled(false);
    }
}

// ---------------------------------------------------------------------------- state

void MainWindow::currentChanged() {
    Page *p = page();
    find->setEditor(p ? p->ed : nullptr);
    if (QWidget *w = tabs->currentWidget())
        w->setFocus();
    updateActions();
    updateStatus();
    updateTitles();
    feedPanel();
    panel->textChanged();
}
void MainWindow::updateTitles() {
    for (int i = 0; i < tabs->count(); ++i)
        if (auto *p = qobject_cast<Page *>(tabs->widget(i))) {
            const bool m = p->ed->doc().modified() && !(p->path.isEmpty() && p->ed->text().isEmpty());
            const QString t = QString(p->name()).replace('&', "&&") + (m ? " •" : "");
            if (tabs->tabText(i) != t)
                tabs->setTabText(i, t);
            tabs->setTabToolTip(i, p->path.isEmpty() ? p->name() : QDir::toNativeSeparators(p->path));
        }
    const Page *p = page();
    setWindowTitle(p ? p->name() + " - Textools" : "Textools");
}
void MainWindow::updateActions() {
    Page *p = page();
    act["undo"]->setEnabled(p && p->ed->doc().canUndo());
    act["redo"]->setEnabled(p && p->ed->doc().canRedo());
    for (const char *id : {"save", "saveas", "cut", "copy", "paste", "all", "find", "replace", "goto"})
        act[id]->setEnabled(p);
    act["reload"]->setEnabled(p && !p->path.isEmpty());
}
void MainWindow::updateStatus() {
    Page *p = page();
    for (QToolButton *b : {where, amount, enc, ends})
        b->setVisible(p);
    const Job *j = nullptr;
    QString what;
    bool any = false;
    for (Page *q : pages()) {
        any = any || q->opening || q->counting || q->saving;
        if (q != p)
            continue;
        if (q->opening)
            j = q->opening.get(), what = tr("Opening");
        else if (q->saving)
            j = q->saving.get(), what = tr("Saving");
        else if (q->counting)
            j = q->counting.get(), what = tr("Counting lines");
    }
    if (!any)
        slow.stop();
    // Don't flicker for things that are over at once.
    const bool shown = j && j->elapsed() > 250;
    small->setVisible(shown);
    work->setVisible(shown);
    if (shown) {
        const double f = j->progress(nullptr);
        small->setRange(0, f < 0 ? 0 : 1000);
        if (f >= 0)
            small->setValue(int(f * 1000));
        work->setText(what);
    }
    if (!p)
        return;
    const Text &t = p->ed->text();
    const Sel s = p->ed->selection();
    const qint64 l = p->ed->lineOfCursor(), c = p->ed->columnOfCursor(), n = t.newlines();
    where->setText(tr("Line %1, column %2").arg(l < 0 ? "…" : engine::number(quint64(l) + 1), c < 0 ? "…" : engine::number(quint64(c) + 1)));
    amount->setText(s.empty() ? tr("%1, %2 lines").arg(engine::size(t.size()), n < 0 ? "…" : engine::number(quint64(n) + 1)) : tr("%1 selected").arg(engine::size(s.size())));
    enc->setText(p->encoding + (p->bom ? tr(" with BOM") : QString()));
    ends->setText(p->ed->eol().size() == 2 ? tr("Windows (CRLF)") : tr("Unix (LF)"));
}
void MainWindow::feedPanel() {
    QList<OpenText> v;
    for (Page *p : pages())
        v << OpenText{p->name(), p->id};
    Page *p = page();
    panel->setTexts(v, p ? p->id : 0, p ? p->ed->selection().size() : 0);
}
void MainWindow::showTool(const QString &id) {
    panel->setTool(id);
    list->setCurrent(id);
    panel->show();
    act["opts"]->setChecked(true);
    QSettings().setValue("tool", id);
}

// ---------------------------------------------------------------------------- tools

void MainWindow::run(const ToolRun &r) {
    if (job) {
        say(tr("A tool is still running."));
        return;
    }
    QList<Text> in;
    Page *p = r.inputs.isEmpty() ? page() : pageOf(r.inputs[0]);
    const bool makes = [&] {
        for (const auto &t : std::as_const(catalog))
            if (t[QLatin1String("id")].toString() == r.id)
                return t[QLatin1String("inputs")][1].toInt() == 0;
        return false;
    }();
    doing = r;
    doingPage = p ? p->id : 0;
    doingOn = {};
    if (!makes) {
        for (quint64 id : r.inputs) {
            Page *q = pageOf(id);
            if (!q)
                return;
            if (q->opening) {
                say(tr("%1 is still being opened.").arg(q->name()));
                return;
            }
            in << q->ed->text();
        }
        if (r.selection) {
            doingOn = {p->ed->selection().from(), p->ed->selection().to()};
            in = {p->ed->text().slice(doingOn.from(), doingOn.to())};
        } else {
            doingOn = {0, p->ed->text().size()};
        }
    }
    doingText = in.value(0);
    // The text must not change under a tool that is going to replace it.
    if (p && !makes && !r.newTab && !r.report) {
        p->tooling = true;
        p->ed->setLocked(true);
    }
    job = std::make_unique<Job>(QJsonObject{{"job", "tool"}, {"id", r.id}, {"options", r.options}}, in, nullptr);
    panel->setRunning(job.get());
    connect(job.get(), &Job::finished, this, &MainWindow::finished);
}
void MainWindow::finished() {
    const auto j = over(job);
    Page *p = pageOf(doingPage);
    if (p) {
        p->tooling = false;
        p->ed->setLocked(p->busy());
    }
    panel->setRunning(nullptr);
    const Text was = std::exchange(doingText, Text());
    if (!j->error().isEmpty()) {
        QString e = j->cancelled() ? tr("Cancelled. Nothing was changed.") : j->error();
        quint64 undo = 0;
        for (Page *q : pages())
            undo += q->ed->doc().historyBytes();
        if (j->info()["disk_full"].toBool() && undo > (64u << 20))
            e += ' ' + tr("Clearing the undo history (Edit menu) would free %1.").arg(engine::size(undo));
        panel->showResult(e, {}, !j->cancelled());
        return;
    }
    const QJsonObject &r = j->info();
    const QList<Text> out = j->texts();
    const QJsonArray names = r["names"].toArray();
    const qint64 ms = j->elapsed();
    QString m = r["message"].toString();
    if (ms >= 1000)
        m += (m.isEmpty() ? "" : " · ") + (ms < 60000 ? tr("%1 s").arg(double(ms) / 1000, 0, 'f', 1) : tr("%1 min %2 s").arg(ms / 60000).arg(ms / 1000 % 60));
    if (j->diff()) {
        QStringList n;
        QList<Text> t;
        for (quint64 id : doing.inputs)
            if (Page *q = pageOf(id)) {
                n << q->name();
                t << q->ed->text();
            }
        if (t.size() == 2) {
            auto *v = new DiffView(j->diff(), t[0], t[1], n[0], n[1], r["diff"].toObject());
            v->setAreaFont(prefs.font);
            tabs->setCurrentIndex(tabs->addTab(v, tr("Differences")));
        }
    }
    int first = 0;
    bool undo = false;
    const bool inside = p && !doing.newTab && !doing.report && !out.isEmpty() && doing.inputs.size() == 1;
    if (inside) {
        first = 1;
        if (out[0].sameAs(was)) {
            m = m.isEmpty() ? tr("Nothing to change.") : m;
        } else {
            p->ed->replace(doingOn.from(), doingOn.to(), out[0], doing.selection);
            undo = true;
            count(p);
        }
    }
    for (int i = first; i < out.size(); ++i) {
        QString t = names[i].toString();
        if (t.isEmpty())
            t = doing.name;
        // Without an undo step to go back to, results get a tab of their own.
        Page *q = page() && page()->blank() && i == 0 ? page() : nullptr;
        if (q) {
            q->title = t;
            q->ed->setDoc(out[i]);
            q->ed->doc().markUnsaved();
            count(q);
            updateTitles();
        } else {
            newPage(out[i], t, i == first);
        }
    }
    panel->showResult(m.isEmpty() ? tr("Done.") : m, r["stats"].toArray(), false, undo);
    updateActions();
    if (find->isVisible() && doing.id == "find-replace")
        say(m);
}
void MainWindow::tally() {
    for (int i = 0; i < tabs->count(); ++i)
        if (qobject_cast<Tally *>(tabs->widget(i)))
            return tabs->setCurrentIndex(i);
    auto *t = new Tally;
    connect(t, &Tally::newText, this, [this](const QString &n, const QString &s) { newPage(Text(s.toUtf8()), n); });
    tabs->setCurrentIndex(tabs->addTab(t, tr("Tally counter")));
}

// ---------------------------------------------------------------------------- small things

void MainWindow::applyPrefs() {
    act["wrap"]->setChecked(prefs.wrap);
    for (Page *p : pages()) {
        p->ed->setEditorFont(prefs.font);
        p->ed->setTabWidth(prefs.tab);
        p->ed->setWrap(prefs.wrap);
    }
    for (int i = 0; i < tabs->count(); ++i)
        if (auto *d = qobject_cast<DiffView *>(tabs->widget(i)))
            d->setAreaFont(prefs.font);
    panel->setPreviewFont(prefs.font);
}
void MainWindow::settings() {
    SettingsDialog d(prefs, this);
    if (d.exec() != QDialog::Accepted)
        return;
    const QString look = prefs.theme;
    prefs = d.prefs();
    prefs.store();
    prefs.apply();
    if (look != prefs.theme)
        applyTheme(*qApp, prefs.theme);
    applyPrefs();
}
void MainWindow::zoom(int d) {
    const double normal = QFontDatabase::systemFont(QFontDatabase::FixedFont).pointSizeF();
    prefs.font.setPointSizeF(d ? qBound(5.0, prefs.font.pointSizeF() + d, 72.0) : normal);
    prefs.store();
    applyPrefs();
}
void MainWindow::goToLine() {
    Page *p = page();
    if (!p)
        return;
    bool ok = false;
    const qint64 n = p->ed->text().newlines();
    const QString s = QInputDialog::getText(this, tr("Go to line"), n < 0 ? tr("Line:") : tr("Line (1 to %1):").arg(engine::number(quint64(n) + 1)), QLineEdit::Normal, {}, &ok);
    const quint64 l = QString(s).remove(',').remove('.').remove(' ').toULongLong();
    if (ok && l)
        p->ed->goToLine(l - 1);
    p->ed->setFocus();
}
void MainWindow::encodingMenu() {
    Page *p = page();
    if (!p)
        return;
    QMenu m;
    QMenu *again = m.addMenu(tr("Read the file again as"));
    again->setEnabled(!p->path.isEmpty());
    QMenu *as = m.addMenu(tr("Save as"));
    for (const QString &e : engine::encodings()) {
        again->addAction(e, this, [this, p, e] {
            if (p->ed->doc().modified() && QMessageBox::question(this, tr("Encoding"), tr("Throw away your changes to %1 and read the file again?").arg(p->name())) != QMessageBox::Yes)
                return;
            openFile(p->path, e, p);
        });
        const auto pick = [this, p, e](bool bom) {
            p->encoding = e;
            p->bom = bom;
            p->ed->doc().markUnsaved();
            updateTitles();
            updateStatus();
        };
        as->addAction(e, this, [pick] { pick(false); });
        if (e.startsWith("UTF-"))
            as->addAction(tr("%1 with BOM").arg(e), this, [pick] { pick(true); });
    }
    m.exec(enc->mapToGlobal(QPoint(0, -m.sizeHint().height())));
}
void MainWindow::eolMenu() {
    Page *p = page();
    if (!p)
        return;
    QMenu m;
    for (auto [id, name] : {std::pair{"unix", tr("Change to Unix (LF)")}, {"dos", tr("Change to Windows (CRLF)")}, {"mac", tr("Change to old Mac (CR)")}})
        m.addAction(name, this, [this, p, id] {
            ToolRun r;
            r.id = "line-endings";
            r.name = tr("Line endings");
            r.options = {{"to", id}};
            r.inputs = {p->id};
            run(r);
        });
    m.exec(ends->mapToGlobal(QPoint(0, -m.sizeHint().height())));
}
void MainWindow::about() {
    QMessageBox m(this);
    m.setWindowTitle(tr("About Textools"));
    m.setIconPixmap(windowIcon().pixmap(64, 64));
    m.setText(tr("<h3>Textools %1</h3>").arg(engine::version()));
    m.setInformativeText(tr("<p>Text tools for files of any size. Everything happens on this computer; the only thing that goes online is the question for updates.</p>"
                            "<p>MIT licence. <a href='https://github.com/ssjrocks/textools'>github.com/ssjrocks/textools</a></p>"
                            "<p>Built with Qt %2. Word lists from SCOWL and Princeton WordNet.</p>").arg(qVersion()));
    m.exec();
}
