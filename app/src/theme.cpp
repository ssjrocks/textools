#include "theme.h"
#include <QApplication>
#include <QIconEngine>
#include <QPainter>
#include <QPainterPath>
#include <QPalette>
#include <QStyleFactory>
#include <QStyleHints>

static const Theme Light{
    false, "#e9edf0", "#f4f6f8", "#ffffff", "#d3dae0", "#18222b", "#5b6b78", "#1f6f8b", "#ffffff",
    "#bfdfe9", "#ffe08a", "#f3f7f9", "#8d9aa5", "#dcf3e1", "#fbe0dd", "#fdf1cf", "#26000000", "#b3261e"};
static const Theme Dark{
    true, "#161c21", "#1d252b", "#12171b", "#303b44", "#dbe4ea", "#93a3af", "#5cb8d6", "#0b1418",
    "#264f5f", "#6b5510", "#182026", "#5f6f7b", "#16382a", "#45211f", "#3b3314", "#2affffff", "#ff8a80"};
static const Theme *current = &Light;
const Theme &theme() { return *current; }

static QString css(const Theme &t) {
    QString s = R"(
QToolTip { background: @paper; color: @text; border: 1px solid @line; padding: 4px 6px; }
QMainWindow, QDialog { background: @window; }
#side, #tool { background: @panel; }
#tool { border-left: 1px solid @line; }
#side { border-right: 1px solid @line; }
QToolBar { background: @window; border: 0; border-bottom: 1px solid @line; padding: 3px 6px; spacing: 2px; }
QToolBar::separator { background: @line; width: 1px; margin: 5px 6px; }
QToolButton { background: transparent; border: 1px solid transparent; border-radius: 5px; padding: 4px 6px; color: @text; }
QToolButton:hover { background: @panel; border-color: @line; }
QToolButton:pressed, QToolButton:checked { background: @select; border-color: @accent; }
QToolButton:focus { border-color: @accent; }
QStatusBar { background: @window; border-top: 1px solid @line; }
QStatusBar::item { border: 0; }
QStatusBar QToolButton, QStatusBar QLabel { color: @dim; padding: 1px 6px; }
QTabWidget::pane { border: 0; }
QTabBar { background: @window; qproperty-drawBase: 0; }
QTabBar::tab { background: transparent; color: @dim; padding: 6px 8px 6px 12px; border: 0; border-bottom: 2px solid transparent; }
QTabBar::tab:selected { color: @text; background: @paper; border-bottom: 2px solid @accent; }
QTabBar::tab:hover:!selected { color: @text; }
QTabBar::close-button { image: url(:/close.png); border-radius: 4px; }
QTabBar::close-button:hover { background: @line; }
QTreeWidget { background: transparent; border: 0; outline: 0; selection-background-color: transparent; }
QTreeWidget::item { padding: 3px 7px; border-radius: 4px; }
QTreeWidget::item:hover { background: @window; }
QTreeWidget::item:selected { background: @select; color: @text; }
QTreeWidget::branch { background: transparent; }
QLineEdit, QPlainTextEdit, QAbstractSpinBox, QComboBox { background: @paper; color: @text; border: 1px solid @line; border-radius: 5px; padding: 4px 6px; selection-background-color: @select; selection-color: @text; }
QComboBox::drop-down { border: 0; width: 24px; }
QComboBox::down-arrow { image: url(:/down.png); width: 16px; height: 16px; }
QAbstractSpinBox { padding-right: 22px; }
QAbstractSpinBox::up-button, QAbstractSpinBox::down-button { subcontrol-origin: border; background: transparent; border: 0; width: 22px; }
QAbstractSpinBox::up-button { subcontrol-position: top right; margin-top: 2px; }
QAbstractSpinBox::down-button { subcontrol-position: bottom right; margin-bottom: 2px; }
QAbstractSpinBox::up-button:hover, QAbstractSpinBox::down-button:hover { background: @select; border-radius: 3px; }
QAbstractSpinBox::up-arrow { image: url(:/up.png); width: 11px; height: 11px; }
QAbstractSpinBox::down-arrow { image: url(:/down.png); width: 11px; height: 11px; }
QCheckBox, QRadioButton { spacing: 7px; }
QCheckBox::indicator, QRadioButton::indicator { width: 14px; height: 14px; background: @paper; border: 1px solid @dim; border-radius: 4px; }
QRadioButton::indicator { border-radius: 8px; }
QCheckBox::indicator:hover, QRadioButton::indicator:hover, QCheckBox::indicator:focus, QRadioButton::indicator:focus { border-color: @accent; }
QCheckBox::indicator:checked { background: @accent; border-color: @accent; image: url(:/check-@look.png); }
QRadioButton::indicator:checked { width: 6px; height: 6px; border: 5px solid @accent; }
QCheckBox:focus, QRadioButton:focus { text-decoration: underline; }
QRadioButton::indicator:disabled, QCheckBox::indicator:disabled { border-color: @line; }
QRadioButton:disabled, QCheckBox:disabled { color: @dim; }
QComboBox QAbstractItemView { background: @paper; color: @text; border: 1px solid @line; selection-background-color: @select; selection-color: @text; outline: 0; }
QLineEdit:focus, QPlainTextEdit:focus, QAbstractSpinBox:focus, QComboBox:focus { border-color: @accent; }
QLineEdit[bad="true"] { border-color: @bad; }
QPushButton { background: @paper; color: @text; border: 1px solid @line; border-radius: 5px; padding: 6px 14px; }
QPushButton:hover { border-color: @accent; }
QPushButton:pressed { background: @select; }
QPushButton:focus { border-color: @accent; }
QPushButton:disabled { color: @dim; background: @window; }
QPushButton#go { background: @accent; color: @onAccent; border-color: @accent; font-weight: 600; padding: 8px 14px; }
QPushButton#go:focus { border: 2px solid @text; padding: 7px 13px; }
QPushButton#go:disabled { background: @line; border-color: @line; color: @dim; }
QProgressBar { background: @line; border: 0; border-radius: 3px; height: 6px; text-align: center; }
QProgressBar::chunk { background: @accent; border-radius: 3px; }
QScrollArea, QScrollArea > QWidget > QWidget { background: transparent; border: 0; }
QSplitter::handle { background: transparent; }
QLabel[dim="true"] { color: @dim; }
QLabel[bad="true"] { color: @bad; }
QLabel#name { font-size: 15pt; font-weight: 600; }
QMenuBar { background: @window; }
QMenuBar::item { padding: 4px 9px; background: transparent; border-radius: 4px; }
QMenuBar::item:selected { background: @select; }
QMenu { background: @paper; border: 1px solid @line; padding: 4px; }
QMenu::item { padding: 5px 26px 5px 22px; border-radius: 4px; }
QMenu::item:selected { background: @select; color: @text; }
QMenu::item:disabled { color: @dim; }
QMenu::separator { height: 1px; background: @line; margin: 4px 8px; }
#bar { background: @panel; border-bottom: 1px solid @line; }
#note { background: @select; border-bottom: 1px solid @line; }
QScrollBar:vertical { background: transparent; width: 13px; margin: 0; }
QScrollBar:horizontal { background: transparent; height: 13px; margin: 0; }
QScrollBar::handle { background: @line; border-radius: 4px; margin: 2px; }
QScrollBar::handle:vertical { min-height: 34px; }
QScrollBar::handle:horizontal { min-width: 34px; }
QScrollBar::handle:hover { background: @dim; }
QScrollBar::add-line, QScrollBar::sub-line { width: 0; height: 0; }
QScrollBar::add-page, QScrollBar::sub-page { background: transparent; }
)";
    const std::pair<const char *, QColor> v[] = {
        {"@onAccent", t.onAccent}, {"@accent", t.accent}, {"@window", t.window}, {"@panel", t.panel},
        {"@paper", t.paper}, {"@line", t.line}, {"@text", t.text}, {"@dim", t.dim}, {"@select", t.select}, {"@bad", t.bad}};
    for (const auto &[k, c] : v)
        s.replace(QLatin1String(k), c.name());
    s.replace("@look", t.dark ? "dark" : "light");
    return s;
}

void applyTheme(QApplication &app, const QString &mode) {
    const bool dark = mode == "dark" || (mode != "light" && QGuiApplication::styleHints()->colorScheme() == Qt::ColorScheme::Dark);
    current = dark ? &Dark : &Light;
    const Theme &t = *current;
    app.setStyle(QStyleFactory::create("Fusion"));
    // Keeps the font as it is. Without this the program's own font turns into the fixed-width one under
    // GNOME with Qt 6.8 (where in Qt isn't known); `textools --check` looks for that.
    app.setFont(QFont(app.font()));
    QPalette p;
    p.setColor(QPalette::Window, t.window);
    p.setColor(QPalette::WindowText, t.text);
    p.setColor(QPalette::Base, t.paper);
    p.setColor(QPalette::AlternateBase, t.panel);
    p.setColor(QPalette::Text, t.text);
    p.setColor(QPalette::PlaceholderText, t.dim);
    p.setColor(QPalette::Button, t.panel);
    p.setColor(QPalette::ButtonText, t.text);
    p.setColor(QPalette::Highlight, t.select);
    p.setColor(QPalette::HighlightedText, t.text);
    p.setColor(QPalette::Link, t.accent);
    p.setColor(QPalette::ToolTipBase, t.paper);
    p.setColor(QPalette::ToolTipText, t.text);
    p.setColor(QPalette::Accent, t.accent);
    for (auto r : {QPalette::WindowText, QPalette::Text, QPalette::ButtonText})
        p.setColor(QPalette::Disabled, r, t.dim);
    app.setPalette(p);
    app.setStyleSheet(css(t));
}

// ---------------------------------------------------------------- icons, drawn on a 24 grid

static const char *shape(const QString &n) {
    static const QHash<QString, const char *> m{
        {"new", "M6 3 L14 3 L19 8 L19 21 L6 21 Z M14 3 L14 8 L19 8"},
        {"open", "M3 19 L3 5 L9 5 L11 8 L20 8 L20 11 M3 19 L6 11 L22 11 L19 19 Z"},
        {"save", "M4 4 L17 4 L20 7 L20 20 L4 20 Z M8 4 L8 9 L15 9 L15 4 M7 20 L7 13 L17 13 L17 20"},
        {"undo", "M8 5 L4 9 L8 13 M4 9 L14 9 C18 9 20 12 20 14.5 C20 17 18 20 14 20 L9 20"},
        {"redo", "M16 5 L20 9 L16 13 M20 9 L10 9 C6 9 4 12 4 14.5 C4 17 6 20 10 20 L15 20"},
        {"find", "M10.5 4 C14 4 17 7 17 10.5 C17 14 14 17 10.5 17 C7 17 4 14 4 10.5 C4 7 7 4 10.5 4 M15.5 15.5 L21 21"},
        {"wrap", "M3 6 L21 6 M3 12 L17 12 C19.5 12 21 13.5 21 15 C21 17 19.5 18 17 18 L11 18 M14 15 L11 18 L14 21 M3 18 L7 18"},
        {"up", "M6 15 L12 9 L18 15"},
        {"down", "M6 9 L12 15 L18 9"},
        {"close", "M6 6 L18 18 M18 6 L6 18"},
        {"tools", "M4 6 L9 6 M13 6 L20 6 M11 4 L11 8 M4 12 L14 12 M18 12 L20 12 M16 10 L16 14 M4 18 L6 18 M10 18 L20 18 M8 16 L8 20"},
        {"plus", "M12 5 L12 19 M5 12 L19 12"},
    };
    return m.value(n, "M4 4 L20 20");
}

class LineIcon : public QIconEngine {
public:
    explicit LineIcon(QString n) : name(std::move(n)) {}
    QIconEngine *clone() const override { return new LineIcon(name); }
    void paint(QPainter *p, const QRect &r, QIcon::Mode mode, QIcon::State) override {
        QPainterPath path;
        const QStringList w = QString::fromLatin1(shape(name)).split(' ', Qt::SkipEmptyParts);
        QChar op = 'M';
        QList<double> v;
        for (const QString &x : w) {
            QString s = x;
            if (s[0].isLetter()) {
                op = s[0];
                s = s.mid(1);
                v.clear();
                if (op == 'Z') {
                    path.closeSubpath();
                    continue;
                }
            }
            v << s.toDouble();
            if (op == 'M' && v.size() == 2) {
                path.moveTo(v[0], v[1]);
                v.clear();
            } else if (op == 'L' && v.size() == 2) {
                path.lineTo(v[0], v[1]);
                v.clear();
            } else if (op == 'C' && v.size() == 6) {
                path.cubicTo(v[0], v[1], v[2], v[3], v[4], v[5]);
                v.clear();
            }
        }
        p->save();
        p->setRenderHint(QPainter::Antialiasing);
        p->translate(r.topLeft());
        p->scale(r.width() / 24.0, r.height() / 24.0);
        QColor c = mode == QIcon::Disabled ? theme().gutter : theme().text;
        if (mode == QIcon::Disabled)
            c.setAlphaF(0.6f);
        p->setPen(QPen(c, 1.7, Qt::SolidLine, Qt::RoundCap, Qt::RoundJoin));
        p->drawPath(path);
        p->restore();
    }
    QPixmap pixmap(const QSize &s, QIcon::Mode m, QIcon::State st) override {
        QPixmap px(s);
        px.fill(Qt::transparent);
        QPainter p(&px);
        paint(&p, QRect(QPoint(), s), m, st);
        return px;
    }

private:
    QString name;
};
QIcon icon(const QString &name) { return QIcon(new LineIcon(name)); }
