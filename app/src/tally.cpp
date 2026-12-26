#include "tally.h"
#include "engine.h"
#include <QApplication>
#include <QCheckBox>
#include <QClipboard>
#include <QComboBox>
#include <QGridLayout>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QKeyEvent>
#include <QLabel>
#include <QLineEdit>
#include <QMessageBox>
#include <QPushButton>
#include <QScrollArea>
#include <QSettings>
#include <QSpinBox>
#include <QToolButton>

Tally::Tally(QWidget *parent) : QWidget(parent) {
    setFocusPolicy(Qt::StrongFocus);
    auto *l = new QVBoxLayout(this);
    l->setContentsMargins(0, 0, 0, 0);
    l->setSpacing(0);
    auto *bar = new QWidget;
    bar->setObjectName("bar");
    bar->setAttribute(Qt::WA_StyledBackground);
    auto *g = new QGridLayout(bar);
    g->setContentsMargins(10, 8, 10, 8);
    const auto check = [&](const QString &t, bool on) {
        auto *c = new QCheckBox(t);
        c->setChecked(on);
        connect(c, &QCheckBox::toggled, this, [this] { save(); rebuild(); });
        return c;
    };
    edit = check(tr("Show settings of each counter"), true);
    keys = check(tr("Count with shortcut keys"), true);
    names = check(tr("Show names"), true);
    plus = check(tr("Show plus"), true);
    minus = check(tr("Show minus"), true);
    clickName = check(tr("Clicking the name counts"), false);
    clickCount = check(tr("Clicking the number counts"), true);
    sound = check(tr("Sound"), false);
    align = new QComboBox;
    align->addItems({tr("Left"), tr("Center"), tr("Right")});
    align->setAccessibleName(tr("Alignment"));
    size = new QSpinBox;
    size->setRange(8, 200);
    size->setValue(28);
    size->setSuffix(tr(" px"));
    size->setAccessibleName(tr("Size"));
    order = new QLineEdit("1234");
    order->setMaxLength(4);
    order->setFixedWidth(64);
    order->setToolTip(tr("1 is the name, 2 the number, 3 plus and 4 minus"));
    order->setAccessibleName(tr("Order"));
    int i = 0;
    for (QWidget *w : {edit, keys, sound, names, plus, minus, clickName, clickCount})
        g->addWidget(w, i / 4, i % 4), ++i;
    auto *r = new QHBoxLayout;
    r->addWidget(new QLabel(tr("Align")));
    r->addWidget(align);
    r->addWidget(new QLabel(tr("Size")));
    r->addWidget(size);
    r->addWidget(new QLabel(tr("Order")));
    r->addWidget(order);
    r->addStretch(1);
    const auto button = [&](const QString &t, auto f) {
        auto *b = new QPushButton(t);
        connect(b, &QPushButton::clicked, this, f);
        r->addWidget(b);
    };
    button(tr("Add counter"), [this] {
        list << Counter{QStringLiteral("#%1").arg(list.size() + 1), {}, 0, 0, 1};
        save();
        rebuild();
    });
    button(tr("Copy"), [this] { QApplication::clipboard()->setText(report()); });
    button(tr("Open as text"), [this] { emit newText(tr("Tallies"), report()); });
    button(tr("Reset all"), [this] {
        for (Counter &c : list)
            c.value = c.start;
        save();
        rebuild();
    });
    g->addLayout(r, 2, 0, 1, 4);
    connect(align, &QComboBox::currentIndexChanged, this, [this] { save(); rebuild(); });
    connect(size, &QSpinBox::valueChanged, this, [this] { save(); rebuild(); });
    connect(order, &QLineEdit::textEdited, this, [this] { save(); rebuild(); });
    l->addWidget(bar);
    auto *s = new QScrollArea;
    s->setWidgetResizable(true);
    auto *w = new QWidget;
    hold = new QVBoxLayout(w);
    hold->setContentsMargins(20, 16, 20, 16);
    s->setWidget(w);
    l->addWidget(s, 1);
    load();
    rebuild();
}

void Tally::load() {
    const QJsonObject o = QJsonDocument::fromJson(QSettings().value("tally").toByteArray()).object();
    for (const auto &v : o["counters"].toArray())
        list << Counter{v[QLatin1String("name")].toString(), v[QLatin1String("key")].toString(), v[QLatin1String("value")].toInteger(), v[QLatin1String("start")].toInteger(), v[QLatin1String("step")].toInteger(1)};
    if (list.isEmpty())
        list << Counter{"#1", {}, 0, 0, 1};
    const QJsonObject p = o["look"].toObject();
    if (p.isEmpty())
        return;
    for (auto [w, k] : {std::pair{edit, "edit"}, {names, "names"}, {plus, "plus"}, {minus, "minus"}, {clickName, "clickName"}, {clickCount, "clickCount"}, {sound, "sound"}, {keys, "keys"}}) {
        const QSignalBlocker b(w);
        w->setChecked(p[k].toBool());
    }
    const QSignalBlocker a(align), b(size), c(order);
    align->setCurrentIndex(p["align"].toInt());
    size->setValue(p["size"].toInt(28));
    order->setText(p["order"].toString("1234"));
}
void Tally::save() const {
    QJsonArray a;
    for (const Counter &c : list)
        a << QJsonObject{{"name", c.name}, {"key", c.key}, {"value", c.value}, {"start", c.start}, {"step", c.step}};
    QJsonObject p{{"align", align->currentIndex()}, {"size", size->value()}, {"order", order->text()}};
    for (auto [w, k] : {std::pair{edit, "edit"}, {names, "names"}, {plus, "plus"}, {minus, "minus"}, {clickName, "clickName"}, {clickCount, "clickCount"}, {sound, "sound"}, {keys, "keys"}})
        p[k] = w->isChecked();
    QSettings().setValue("tally", QJsonDocument(QJsonObject{{"counters", a}, {"look", p}}).toJson(QJsonDocument::Compact));
}
QString Tally::report() const {
    QString s;
    for (const Counter &c : list)
        s += c.name + ": " + QString::number(c.value) + '\n';
    return s;
}
void Tally::add(int i, int times) {
    if (i >= list.size())
        return;
    list[i].value += times * list[i].step;
    if (i < shown.size())
        shown[i]->setText(QLocale(QLocale::English).toString(list[i].value));
    if (sound->isChecked())
        QApplication::beep();
    save();
}
void Tally::rebuild() {
    delete box;
    shown.clear();
    box = new QWidget;
    auto *v = new QVBoxLayout(box);
    v->setSpacing(14);
    QFont big = font();
    big.setPixelSize(size->value());
    for (int i = 0; i < list.size(); ++i) {
        auto *row = new QHBoxLayout;
        if (align->currentIndex() > 0)
            row->addStretch(1);
        QMap<QChar, QWidget *> parts;
        const auto button = [&](const QString &t, const QString &tip, int d, bool live) {
            auto *b = new QPushButton(t);
            b->setFont(big);
            b->setStyleSheet(QStringLiteral("font-size: %1px; padding: 4px 14px;").arg(size->value()) + (live ? "" : " border-color: transparent; background: transparent;"));
            b->setAccessibleName(tip);
            b->setFocusPolicy(Qt::TabFocus);
            if (live)
                connect(b, &QPushButton::clicked, this, [this, i, d] { add(i, d); });
            else
                b->setFocusPolicy(Qt::NoFocus);
            return b;
        };
        QPushButton *n = button(list[i].name, list[i].name, 1, clickName->isChecked());
        QPushButton *c = button(QLocale(QLocale::English).toString(list[i].value), tr("%1, count").arg(list[i].name), 1, clickCount->isChecked());
        shown << c;
        parts['1'] = n;
        parts['2'] = c;
        parts['3'] = button("+", tr("%1, add").arg(list[i].name), 1, true);
        parts['4'] = button("−", tr("%1, take off").arg(list[i].name), -1, true);
        n->setVisible(names->isChecked());
        for (QChar o : order->text() + "1234")
            if (QWidget *w = parts.take(o)) {
                row->addWidget(w);
                if ((o == '1' && !names->isChecked()) || (o == '3' && !plus->isChecked()) || (o == '4' && !minus->isChecked()))
                    w->hide();
            }
        if (align->currentIndex() < 2)
            row->addStretch(1);
        v->addLayout(row);
        if (!edit->isChecked())
            continue;
        auto *e = new QHBoxLayout;
        const auto field = [&](const QString &label, const QString &value, int width, auto set) {
            e->addWidget(new QLabel(label));
            auto *f = new QLineEdit(value);
            f->setFixedWidth(width);
            f->setAccessibleName(label);
            connect(f, &QLineEdit::textEdited, this, [this, i, set](const QString &s) {
                set(list[i], s);
                save();
            });
            e->addWidget(f);
            return f;
        };
        auto *nf = field(tr("Name"), list[i].name, 140, [](Counter &c, const QString &s) { c.name = s; });
        connect(nf, &QLineEdit::textEdited, n, &QPushButton::setText);
        field(tr("Start"), QString::number(list[i].start), 80, [](Counter &c, const QString &s) { c.start = s.toLongLong(); });
        field(tr("Step"), QString::number(list[i].step), 60, [](Counter &c, const QString &s) { c.step = s.isEmpty() ? 1 : s.toLongLong(); });
        field(tr("Key"), list[i].key, 36, [](Counter &c, const QString &s) { c.key = s.toLower(); })->setMaxLength(1);
        auto *r = new QToolButton;
        r->setText(tr("Reset"));
        connect(r, &QToolButton::clicked, this, [this, i] {
            list[i].value = list[i].start;
            add(i, 0);
        });
        e->addWidget(r);
        auto *x = new QToolButton;
        x->setText(tr("Remove"));
        x->setEnabled(list.size() > 1);
        connect(x, &QToolButton::clicked, this, [this, i] {
            list.removeAt(i);
            save();
            QMetaObject::invokeMethod(this, [this] { rebuild(); }, Qt::QueuedConnection);
        });
        e->addWidget(x);
        e->addStretch(1);
        v->addLayout(e);
    }
    v->addStretch(1);
    hold->addWidget(box);
}
void Tally::keyPressEvent(QKeyEvent *e) {
    if (keys->isChecked() && !e->text().isEmpty() && !(e->modifiers() & (Qt::ControlModifier | Qt::AltModifier)))
        for (int i = 0; i < list.size(); ++i)
            if (!list[i].key.isEmpty() && list[i].key == e->text().toLower())
                return add(i, 1);
    QWidget::keyPressEvent(e);
}
