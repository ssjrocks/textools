#pragma once
#include "editor.h"
#include "settings.h"
#include "toolpanel.h"
#include <QMainWindow>
#include <QPointer>
class DiffView;
class FindBar;
class QLabel;
class QProgressBar;
class QSplitter;
class QTabWidget;
class QToolButton;
class ToolList;
class Updater;

// A line across the top of a text or the window, with something to click.
class Notice : public QWidget {
    Q_OBJECT
public:
    explicit Notice(QWidget *parent = nullptr);
    void tell(const QString &s, const QList<std::pair<QString, std::function<void()>>> &buttons);
    QLabel *label;

private:
    class QHBoxLayout *row;
    QList<QWidget *> made;
};

// One tab with a text in it.
class Page : public QWidget {
    Q_OBJECT
public:
    explicit Page(quint64 id, QWidget *parent = nullptr);
    Editor *ed;
    Notice *notice;
    quint64 id;
    QString path, title, encoding = "UTF-8";
    bool bom = false, told = false, tooling = false;
    std::unique_ptr<Job> opening, counting, saving;
    QString name() const;
    bool busy() const { return opening || saving || tooling; }
    // Empty, never touched: opening a file may take its place.
    bool blank() const;
};

class MainWindow : public QMainWindow {
    Q_OBJECT
public:
    MainWindow();
    void openFiles(const QStringList &paths);
    Page *newPage(const Text &t = {}, const QString &title = {}, bool show = true);
    Page *page() const;
    Page *pageOf(quint64 id) const;
    QList<Page *> pages() const;
    ToolPanel *toolPanel() const { return panel; }
    void showTool(const QString &id);
    bool working() const { return bool(job); }

protected:
    void closeEvent(QCloseEvent *) override;
    void dragEnterEvent(QDragEnterEvent *) override;
    void dropEvent(QDropEvent *) override;
    void changeEvent(QEvent *) override;

private:
    void menus();
    Page *openFile(const QString &path, const QString &encoding = {}, Page *into = nullptr);
    void count(Page *p);
    void save(Page *p, bool as, std::function<void()> then = {});
    void write(Page *p, const QString &path, const QString &enc, bool bom, bool lost, bool inPlace, std::function<void()> then);
    void closeTab(int i, std::function<void()> then = {});
    void askToClose(std::function<void()> then);
    void currentChanged();
    void updateTitles();
    void updateStatus();
    void updateActions();
    void feedPanel();
    void run(const ToolRun &r);
    void finished();
    void tally();
    void settings();
    void applyPrefs();
    void zoom(int d);
    void goToLine();
    void remember(const QString &path);
    void fillRecent();
    void encodingMenu();
    void eolMenu();
    void checkDisk();
    void about();
    void say(const QString &s, int ms = 6000);
    DiffView *diffPage() const;

    Prefs prefs;
    QJsonArray catalog;
    QTabWidget *tabs;
    ToolList *list;
    ToolPanel *panel;
    FindBar *find;
    Notice *top;
    QSplitter *split;
    Updater *updater;
    QProgressBar *small;
    QLabel *work;
    QToolButton *where, *amount, *enc, *ends;
    QMenu *recent;
    QHash<QString, QAction *> act;
    std::unique_ptr<Job> job;
    ToolRun doing;
    Sel doingOn;
    quint64 doingPage = 0;
    Text doingText;
    quint64 nextId = 1, untitled = 0;
    QTimer slow;
    bool closing = false;
};
