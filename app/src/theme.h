#pragma once
#include <QColor>
#include <QIcon>
class QApplication;

struct Theme {
    bool dark;
    QColor window, panel, paper, line, text, dim, accent, onAccent, select, match, current, gutter;
    QColor added, removed, changed, word, bad;
};
const Theme &theme();
// "system", "light" or "dark"
void applyTheme(QApplication &app, const QString &mode);
QIcon icon(const QString &name);
