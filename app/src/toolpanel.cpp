#include "toolpanel.h"
#include <QButtonGroup>
#include <QCheckBox>
#include <QEvent>
#include <QComboBox>
#include <QFormLayout>
#include <QJsonDocument>
#include <QLabel>
#include <QLineEdit>
#include <QPlainTextEdit>
#include <QProgressBar>
#include <QPushButton>
#include <QRadioButton>
#include <QScrollArea>
#include <QSettings>
#include <QSpinBox>
#include <QStyle>
#include <QToolButton>
#include <QVBoxLayout>

static constexpr quint64 Sample = 12 << 10;    // how much text the preview works on
static constexpr quint64 LiveCount = 48 << 20; // texts up to this size are counted as you type

static QLabel *dim(const QString &s) {
    auto *l = new QLabel(s);
    l->setProperty("dim", true);
    l->setWordWrap(true);
    return l;
}

ToolPanel::ToolPanel(const QJsonArray &catalog, QWidget *parent) : QWidget(parent), tools(catalog) {
    setObjectName("tool");
    setAttribute(Qt::WA_StyledBackground);
    auto *l = new QVBoxLayout(this);
    l->setContentsMargins(14, 12, 14, 12);
    l->setSpacing(8);
    name = new QLabel;
    name->setObjectName("name");
    name->setWordWrap(true);
    summary = dim({});
    l->addWidget(name);
    l->addWidget(summary);

    auto *scroll = new QScrollArea;
    scroll->setWidgetResizable(true);
    scroll->setHorizontalScrollBarPolicy(Qt::ScrollBarAlwaysOff);
    auto *w = new QWidget;
    hold = new QVBoxLayout(w);
    hold->setContentsMargins(0, 4, 6, 4);
    hold->addStretch(1);
    scroll->setWidget(w);
    l->addWidget(scroll, 3);

    const auto pair = [&](const QString &label, QRadioButton *&a, const QString &an, QRadioButton *&b, const QString &bn, QLabel **keep = nullptr) {
        auto *r = new QWidget;
        auto *h = new QHBoxLayout(r);
        h->setContentsMargins(0, 0, 0, 0);
        auto *t = new QLabel(label);
        t->setProperty("dim", true);
        t->setMinimumWidth(64);
        if (keep)
            *keep = t;
        a = new QRadioButton(an);
        b = new QRadioButton(bn);
        auto *g = new QButtonGroup(r);
        g->addButton(a);
        g->addButton(b);
        a->setChecked(true);
        h->addWidget(t);
        h->addWidget(a);
        h->addWidget(b);
        h->addStretch(1);
        l->addWidget(r);
        return r;
    };
    scopeRow = pair(tr("Use on"), whole, tr("Whole text"), part, tr("Selection"), &scopeLabel);
    destRow = pair(tr("Result"), here, tr("Replace the text"), tab, tr("New tab"));
    connect(part, &QRadioButton::toggled, this, &ToolPanel::optionChanged);

    go = new QPushButton;
    go->setObjectName("go");
    go->setToolTip(tr("Ctrl+Enter"));
    connect(go, &QPushButton::clicked, this, &ToolPanel::start);
    l->addWidget(go);

    busy = new QWidget;
    auto *b = new QGridLayout(busy);
    b->setContentsMargins(0, 0, 0, 0);
    phase = dim({});
    bar = new QProgressBar;
    bar->setTextVisible(false);
    stop = new QPushButton(tr("Cancel"));
    connect(stop, &QPushButton::clicked, this, &ToolPanel::cancel);
    b->addWidget(phase, 0, 0);
    b->addWidget(stop, 0, 1, 2, 1);
    b->addWidget(bar, 1, 0);
    b->setColumnStretch(0, 1);
    busy->hide();
    l->addWidget(busy);

    auto *res = new QHBoxLayout;
    result = new QLabel;
    result->setWordWrap(true);
    result->setTextInteractionFlags(Qt::TextSelectableByMouse);
    undoButton = new QToolButton;
    undoButton->setText(tr("Undo"));
    connect(undoButton, &QToolButton::clicked, this, [this] {
        undoButton->hide();
        result->clear();
        emit undo();
    });
    undoButton->hide();
    res->addWidget(result, 1);
    res->addWidget(undoButton);
    l->addLayout(res);
    stats = new QLabel;
    stats->setTextInteractionFlags(Qt::TextSelectableByMouse);
    stats->setTextFormat(Qt::RichText);
    stats->setWordWrap(true);
    stats->hide();
    l->addWidget(stats);

    previewTitle = dim(tr("Preview"));
    sample = new QPlainTextEdit;
    sample->setReadOnly(true);
    sample->setAccessibleName(tr("Preview"));
    sample->setLineWrapMode(QPlainTextEdit::NoWrap);
    sample->setMinimumHeight(90);
    sample->setUndoRedoEnabled(false);
    l->addWidget(previewTitle);
    l->addWidget(sample, 2);

    later.setSingleShot(true);
    later.setInterval(140);
    connect(&later, &QTimer::timeout, this, &ToolPanel::preview);
    connect(&ticker, &QTimer::timeout, this, &ToolPanel::tick);
}

bool ToolPanel::takesOne() const { return cur["inputs"][1].toInt() == 1; }
bool ToolPanel::generates() const { return cur["inputs"][1].toInt() == 0; }

void ToolPanel::setTool(const QString &id) {
    if (id == tool())
        return;
    for (const auto &v : std::as_const(tools))
        if (v[QLatin1String("id")].toString() == id)
            cur = v.toObject();
    wanted.clear();
    build();
    showResult({}, {});
    setTexts(open, current, selected);
    textChanged();
}

void ToolPanel::build() {
    trial.reset();
    delete body;
    fields.clear();
    inputs.clear();
    slotBox = nullptr;
    name->setText(cur["name"].toString());
    summary->setText(cur["summary"].toString());
    go->setText(cur["button"].toString());
    body = new QWidget;
    auto *v = new QVBoxLayout(body);
    v->setContentsMargins(0, 0, 0, 0);
    v->setSpacing(9);
    if (cur["inputs"][1].toInt() > 1) {
        slotBox = new QWidget;
        v->addWidget(slotBox);
        for (int i = 0; i < cur["inputs"][0].toInt(); ++i)
            wanted << 0;
        buildSlots();
    }
    const QJsonObject kept = QJsonDocument::fromJson(QSettings().value("tools/" + tool()).toByteArray()).object();
    for (const auto &x : cur["options"].toArray()) {
        const QJsonObject o = x.toObject();
        Field f;
        f.key = o["key"].toString();
        f.type = o["type"].toString();
        f.normal = o["default"];
        f.box = new QWidget;
        auto *b = new QVBoxLayout(f.box);
        b->setContentsMargins(0, 0, 0, 0);
        b->setSpacing(3);
        const QString label = o["label"].toString(), help = o["help"].toString();
        const auto changed = [this] { optionChanged(); };
        QLabel *t = nullptr;
        if (f.type != "bool")
            b->addWidget(t = new QLabel(label));
        if (f.type == "bool") {
            auto *w = new QCheckBox(label);
            f.widget = w;
            f.get = [w] { return w->isChecked(); };
            f.set = [w](const QJsonValue &v) { w->setChecked(v.toBool()); };
            connect(w, &QCheckBox::toggled, this, changed);
        } else if (f.type == "choice") {
            auto *w = new QComboBox;
            for (const auto &i : o["items"].toArray())
                w->addItem(i[1].toString(), i[0].toString());
            w->setSizeAdjustPolicy(QComboBox::AdjustToMinimumContentsLengthWithIcon);
            w->setMinimumContentsLength(12);
            f.widget = w;
            f.get = [w] { return w->currentData().toString(); };
            f.set = [w](const QJsonValue &v) { w->setCurrentIndex(qMax(0, w->findData(v.toString()))); };
            connect(w, &QComboBox::currentIndexChanged, this, changed);
        } else if (f.type == "int" && qAbs(o["max"].toInteger()) <= 1'000'000'000 && qAbs(o["min"].toInteger()) <= 1'000'000'000) {
            auto *w = new QSpinBox;
            w->setRange(o["min"].toInt(), o["max"].toInt());
            w->setGroupSeparatorShown(true);
            f.widget = w;
            f.get = [w] { return w->value(); };
            f.set = [w](const QJsonValue &v) { w->setValue(int(v.toInteger())); };
            connect(w, &QSpinBox::valueChanged, this, changed);
        } else if (f.type == "lines") {
            auto *w = new QPlainTextEdit;
            w->setFixedHeight(QFontMetrics(w->font()).lineSpacing() * 3 + 16);
            w->setTabChangesFocus(true);
            w->setLineWrapMode(QPlainTextEdit::NoWrap);
            f.widget = w;
            f.get = [w] { return w->toPlainText(); };
            f.set = [w](const QJsonValue &v) { w->setPlainText(v.toString()); };
            connect(w, &QPlainTextEdit::textChanged, this, changed);
        } else {
            auto *w = new QLineEdit;
            if (f.type == "password")
                w->setEchoMode(QLineEdit::Password);
            if (f.type == "text")
                w->setToolTip(tr("Write \\n for a line break and \\t for a tab."));
            f.widget = w;
            const bool number = f.type == "int";
            f.get = [w, number]() -> QJsonValue {
                bool ok = false;
                const qint64 n = w->text().remove(',').trimmed().toLongLong(&ok);
                return number && ok ? QJsonValue(n) : QJsonValue(w->text());
            };
            f.set = [w, number](const QJsonValue &v) { w->setText(number ? QString::number(v.toInteger()) : v.toString()); };
            connect(w, &QLineEdit::textChanged, this, changed);
            connect(w, &QLineEdit::returnPressed, this, &ToolPanel::start);
        }
        // The wheel scrolls the options; it must not change one that happens to pass by.
        if (f.type != "lines") {
            f.widget->setFocusPolicy(Qt::StrongFocus);
            f.widget->installEventFilter(this);
        }
        if (t) {
            t->setBuddy(f.widget);
            f.widget->setAccessibleName(label);
        }
        b->addWidget(f.widget);
        if (!help.isEmpty())
            b->addWidget(dim(help));
        if (o.contains("show_if")) {
            f.ifKey = o["show_if"][0].toString();
            f.ifValues = o["show_if"][1].toArray();
        }
        {
            const QSignalBlocker q(f.widget);
            f.set(kept.contains(f.key) ? kept[f.key] : f.normal);
        }
        v->addWidget(f.box);
        fields << f;
    }
    if (!fields.isEmpty()) {
        auto *r = new QToolButton;
        r->setText(tr("Reset options"));
        connect(r, &QToolButton::clicked, this, [this] {
            for (const Field &f : std::as_const(fields))
                f.set(f.normal);
        });
        v->addWidget(r, 0, Qt::AlignLeft);
    }
    hold->insertWidget(0, body);
    showFields();
    const bool report = cur["report"].toBool();
    scopeRow->setVisible(takesOne());
    destRow->setVisible(takesOne() && !report);
    (cur["fresh"].toBool() ? tab : here)->setChecked(true);
    const bool peek = !report;
    previewTitle->setVisible(peek);
    sample->setVisible(peek);
    sample->clear();
}

void ToolPanel::buildSlots() {
    delete slotBox->layout();
    qDeleteAll(slotBox->findChildren<QWidget *>(Qt::FindDirectChildrenOnly));
    inputs.clear();
    auto *g = new QGridLayout(slotBox);
    g->setContentsMargins(0, 0, 0, 0);
    g->setColumnStretch(1, 1);
    const QJsonArray names = cur["input_names"].toArray();
    const int min = cur["inputs"][0].toInt(), max = cur["inputs"][1].toInt();
    for (int i = 0; i < wanted.size(); ++i) {
        const QString n = i < names.size() ? names[i].toString() : tr("Text %1").arg(i + 1);
        auto *t = new QLabel(n);
        auto *c = new QComboBox;
        c->setAccessibleName(n);
        c->setSizeAdjustPolicy(QComboBox::AdjustToMinimumContentsLengthWithIcon);
        c->setMinimumContentsLength(10);
        t->setBuddy(c);
        connect(c, &QComboBox::activated, this, [this, c, i] {
            const quint64 id = c->currentData().toULongLong();
            if (!id) {
                emit openFileFor(i);
                setTexts(open, current, selected);
                return;
            }
            wanted[i] = id;
            optionChanged();
        });
        g->addWidget(t, i, 0);
        g->addWidget(c, i, 1);
        inputs << c;
    }
    if (max > min) {
        auto *r = new QHBoxLayout;
        auto *add = new QToolButton, *less = new QToolButton;
        add->setText(tr("Add another text"));
        less->setText(tr("One fewer"));
        less->setVisible(wanted.size() > min);
        add->setEnabled(wanted.size() < max);
        const auto change = [this](int d) {
            if (d > 0)
                wanted << 0;
            else
                wanted.removeLast();
            // Not from inside the click of a button that is about to go.
            QTimer::singleShot(0, this, [this] {
                buildSlots();
                setTexts(open, current, selected);
                optionChanged();
            });
        };
        connect(add, &QToolButton::clicked, this, [change] { change(1); });
        connect(less, &QToolButton::clicked, this, [change] { change(-1); });
        r->addWidget(add);
        r->addWidget(less);
        r->addStretch(1);
        g->addLayout(r, int(wanted.size()), 0, 1, 2);
    }
}

void ToolPanel::setTexts(const QList<OpenText> &o, quint64 c, quint64 s) {
    open = o;
    const bool had = selected > 0;
    current = c;
    selected = s;
    part->setEnabled(s > 0);
    if (!s)
        whole->setChecked(true);
    else if (!had)
        part->setChecked(true); // somebody who selects text means that text
    part->setText(s ? tr("Selection (%1)").arg(engine::size(s)) : tr("Selection"));
    // Texts that aren't chosen yet: the one in front first, then the others in order.
    const auto exists = [&](quint64 id) {
        return id && std::any_of(open.begin(), open.end(), [&](const OpenText &t) { return t.id == id; });
    };
    for (quint64 &w : wanted)
        if (!exists(w))
            w = 0;
    for (quint64 &w : wanted) {
        if (w)
            continue;
        if (!wanted.contains(current) && exists(current))
            w = current;
        else
            for (const OpenText &t : std::as_const(open))
                if (!wanted.contains(t.id)) {
                    w = t.id;
                    break;
                }
    }
    for (int i = 0; i < inputs.size(); ++i) {
        QComboBox *b = inputs[i];
        const QSignalBlocker q(b);
        b->clear();
        if (!wanted[i])
            b->addItem(tr("Choose a text"), 0);
        for (const OpenText &t : std::as_const(open))
            b->addItem(t.title, t.id);
        b->insertSeparator(b->count());
        b->addItem(tr("Open a file…"), 0);
        b->setCurrentIndex(wanted[i] ? b->findData(wanted[i]) : 0);
    }
    if (!running)
        go->setEnabled(generates() || (takesOne() ? current != 0 : !wanted.contains(0)));
}

void ToolPanel::showFields() {
    QHash<QString, QJsonValue> now;
    for (const Field &f : std::as_const(fields))
        now[f.key] = f.get();
    for (const Field &f : std::as_const(fields)) {
        // An option can hang on one that is itself hidden.
        bool on = true;
        const Field *p = &f;
        for (int depth = 0; p && !p->ifKey.isEmpty() && depth < 5; ++depth) {
            on = on && p->ifValues.contains(now[p->ifKey]);
            const Field *up = nullptr;
            for (const Field &g : std::as_const(fields))
                if (g.key == p->ifKey)
                    up = &g;
            p = up;
        }
        f.box->setVisible(on);
    }
}
QJsonObject ToolPanel::options(bool forFile) const {
    QJsonObject o;
    for (const Field &f : fields)
        if (!forFile || f.type != "password")
            o[f.key] = f.get();
    return o;
}
void ToolPanel::setOption(const QString &key, const QJsonValue &v) {
    for (const Field &f : std::as_const(fields))
        if (f.key == key)
            f.set(v);
}
void ToolPanel::optionChanged() {
    showFields();
    if (!tool().isEmpty())
        QSettings().setValue("tools/" + tool(), QJsonDocument(options(true)).toJson(QJsonDocument::Compact));
    later.start();
}
void ToolPanel::textChanged() { later.start(); }

bool ToolPanel::eventFilter(QObject *o, QEvent *e) {
    if (e->type() == QEvent::Wheel && !static_cast<QWidget *>(o)->hasFocus()) {
        e->ignore();
        return true;
    }
    return QWidget::eventFilter(o, e);
}

void ToolPanel::start() {
    if (running || !go->isEnabled() || cur.isEmpty())
        return;
    ToolRun r;
    r.id = tool();
    r.name = cur["name"].toString();
    r.options = options();
    r.selection = takesOne() && part->isChecked() && selected;
    r.report = cur["report"].toBool();
    r.newTab = !takesOne() || tab->isChecked();
    r.inputs = takesOne() ? QList<quint64>{current} : wanted;
    emit run(r);
}

void ToolPanel::preview() {
    trial.reset();
    if (cur.isEmpty() || !isVisible())
        return;
    const bool count = tool() == "count-text";
    if (!sample->isVisibleTo(this) && !count)
        return;
    QJsonObject o = options();
    QList<Text> in;
    bool cut = false;
    if (generates()) {
        // Enough to see what comes out, whatever the number asked for.
        if (o.contains("count") && o["count"].toInteger() > 30) {
            o["count"] = 30;
            cut = true;
        }
        if (tool() == "number-list" && o["to"].isDouble() && o["from"].isDouble()) {
            const qint64 a = o["from"].toInteger(), b = o["to"].toInteger(), s = qMax<qint64>(1, o["step"].toInteger());
            if (b > a && (b - a) / s > 30) {
                if (o["order"].toString() != "reverse")
                    o["to"] = a + 30 * s;
                else
                    o["from"] = b - 30 * s;
                cut = true;
            }
        }
        if (o.contains("length") && o["length"].toInteger() > 200)
            o["length"] = 200;
    } else {
        for (quint64 id : takesOne() ? QList<quint64>{current} : wanted) {
            if (!id || !textOf)
                return sample->clear();
            Text t = textOf(id, part->isChecked() && takesOne());
            const quint64 most = count ? LiveCount : Sample;
            if (t.size() > most) {
                if (count) {
                    showResult({}, {});
                    return; // the button counts texts this big
                }
                const qint64 nl = t.rfindNewline(most, most);
                quint64 e = nl > 0 ? quint64(nl) + 1 : most;
                while (nl <= 0 && e > 0 && (uchar(t.read(e, 1).at(0)) & 0xC0) == 0x80)
                    --e;
                t = t.slice(0, e);
                cut = true;
            }
            // Some results grow so fast that a few lines have to do.
            if (tool() == "combinations" || tool() == "permutations" || tool() == "line-combinations") {
                const QByteArray b = t.read(0, t.size());
                qsizetype e = -1;
                for (int i = 0; i < 6 && (e = b.indexOf('\n', e + 1)) >= 0; ++i) {}
                if (e >= 0 && e + 1 < b.size()) {
                    t = t.slice(0, quint64(e));
                    cut = true;
                }
            }
            in << t;
        }
        // Repeating and combining grow fast.
        for (const auto &[k, most] : {std::pair{"times", 20}, {"rows", 20}, {"size", 4}})
            if (o.contains(k) && o[k].toInteger() > most) {
                o[k] = most;
                cut = true;
            }
    }
    previewTitle->setText(cut ? tr("Preview of the beginning") : tr("Preview"));
    trial = std::make_unique<Job>(QJsonObject{{"job", "tool"}, {"id", tool()}, {"options", o}}, in, nullptr);
    connect(trial.get(), &Job::finished, this, [this, count] {
        const QString e = trial->error();
        if (count) {
            if (!running)
                showResult(e, trial->info()["stats"].toArray(), !e.isEmpty());
            return;
        }
        if (!e.isEmpty()) {
            sample->setPlainText(e);
            return;
        }
        const QList<Text> t = trial->texts();
        const QJsonArray names = trial->info()["names"].toArray();
        QString s;
        for (int i = 0; i < t.size() && s.size() < 20000; ++i) {
            if (t.size() > 1)
                s += (i ? "\n" : "") + QStringLiteral("── %1 ──\n").arg(names[i].toString().isEmpty() ? tr("Result") : names[i].toString());
            QString x = QString::fromUtf8(t[i].read(0, t.size() > 1 ? 4000 : 20000));
            s += x;
        }
        sample->setPlainText(s);
    });
    // Something in here grows without end: give up instead of filling the disk.
    QTimer::singleShot(1500, trial.get(), [t = trial.get()] { t->cancel(); });
}
void ToolPanel::setPreviewFont(const QFont &f) {
    QFont g = f;
    g.setPointSizeF(qMax(7.0, f.pointSizeF() - 1));
    sample->setFont(g);
}

void ToolPanel::setRunning(const Job *job) {
    running = job;
    busy->setVisible(job);
    go->setVisible(!job);
    if (job) {
        undoButton->hide();
        result->clear();
        stats->hide();
        bar->setRange(0, 0);
        phase->setText(tr("Working…"));
        ticker.start(100);
    } else {
        ticker.stop();
        setTexts(open, current, selected);
    }
}
void ToolPanel::tick() {
    if (!running)
        return;
    QString p;
    const double f = running->progress(&p);
    if (f < 0) {
        bar->setRange(0, 0);
    } else {
        bar->setRange(0, 1000);
        bar->setValue(int(f * 1000));
    }
    const qint64 s = running->elapsed() / 1000;
    const QString time = s < 60 ? tr("%1 s").arg(s) : tr("%1:%2 min").arg(s / 60).arg(s % 60, 2, 10, QChar('0'));
    phase->setText((p.isEmpty() ? tr("Working") : p) + (f >= 0 ? QStringLiteral(", %1 %").arg(int(f * 100)) : QString()) + (s >= 2 ? QStringLiteral(" · ") + time : QString()));
}
void ToolPanel::showResult(const QString &m, const QJsonArray &s, bool bad, bool undo) {
    result->setText(m);
    result->setVisible(!m.isEmpty());
    result->setProperty("bad", bad);
    result->style()->unpolish(result);
    result->style()->polish(result);
    undoButton->setVisible(undo);
    QString h;
    for (const auto &r : s)
        h += QStringLiteral("<tr><td style='padding:2px 14px 2px 0'>%1</td><td align='right'><b>%2</b></td></tr>").arg(r[0].toString().toHtmlEscaped(), r[1].toString().toHtmlEscaped());
    stats->setText(h.isEmpty() ? QString() : "<table>" + h + "</table>");
    stats->setVisible(!h.isEmpty());
}
