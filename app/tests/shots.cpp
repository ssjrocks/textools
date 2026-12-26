// Draws the window in several states to PNG files, without a screen:
//   QT_QPA_PLATFORM=offscreen ui-shots FOLDER [FILE]
#include "editor.h"
#include "findbar.h"
#include "mainwindow.h"
#include "theme.h"
#include <QApplication>
#include <QStandardPaths>
#include <QAction>
#include <QLineEdit>
#include <QSettings>
#include <QTabWidget>
#include <QTest>

int main(int argc, char **argv) {
    QStandardPaths::setTestModeEnabled(true);
    QCoreApplication::setOrganizationName("Textools");
    QCoreApplication::setApplicationName("Textools-shots");
    QSettings().clear();
    QApplication app(argc, argv);
    const QString dir = app.arguments().value(1, ".");
    Prefs p = Prefs::load();
    p.updates = false;
    p.store();
    for (const QString &look : {QString("light"), QString("dark")}) {
        applyTheme(app, look);
        MainWindow w;
        w.resize(1280, 800);
        w.show();
        const auto shot = [&](const QString &n) {
            QTest::qWait(400);
            w.grab().save(dir + '/' + n + '-' + look + ".png");
        };
        shot("empty");
        Page *g = w.page();
        g->ed->insertText("pear\nApple\nbanana 10\nbanana 9\n\ncherry, ripe and red\nApple\n"
                          "A long line that has to be wrapped on screen because it goes on for quite a while and does not stop until it is well past the right edge of the editor, wherever that may be today.\n"
                          "日本語のテキスト and عربي together, with tabs\there\nend");
        shot("text");
        g->ed->select({5, 25});
        w.showTool("convert-case");
        shot("selection");
        w.showTool("count-text");
        w.toolPanel()->start();
        shot("count");
        w.newPage(Text("pear\napple\nbanana 10\nbanana 8\ncherry, ripe and green\nApple\nlast\n"), "Second");
        w.showTool("compare-texts");
        shot("compare");
        w.toolPanel()->start();
        shot("diff");
        w.showTool("split-text");
        shot("split");
        w.showTool("random-strings");
        shot("random");
        for (QAction *a : w.findChildren<QAction *>()) {
            if (a->text() == "&Replace…") {
                w.findChild<QTabWidget *>()->setCurrentIndex(0);
                a->trigger();
                for (QLineEdit *e : w.findChild<FindBar *>()->findChildren<QLineEdit *>())
                    if (e->isVisible())
                        e->setText(e->hasFocus() ? "apple" : "orange");
                shot("find");
            }
            if (a->text() == "Tally &counter") {
                a->trigger();
                shot("tally");
            }
        }
        SettingsDialog d(p, &w);
        d.show();
        QTest::qWait(200);
        d.grab().save(dir + "/settings-" + look + ".png");
        d.close();
        for (Page *q : w.pages())
            q->ed->setDoc({});
    }
    return 0;
}
