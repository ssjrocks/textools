#include "findbar.h"
#include "theme.h"
#include <QGridLayout>
#include <QKeyEvent>
#include <QLabel>
#include <QLineEdit>
#include <QPushButton>
#include <QStyle>
#include <QToolButton>

FindBar::FindBar(QWidget *parent) : QWidget(parent) {
    setObjectName("bar");
    setAttribute(Qt::WA_StyledBackground);
    auto *g = new QVBoxLayout(this);
    g->setContentsMargins(8, 6, 8, 6);
    g->setSpacing(6);
    auto *a = new QHBoxLayout;
    what = new QLineEdit;
    what->setPlaceholderText(tr("Find"));
    what->setAccessibleName(tr("Find"));
    what->setClearButtonEnabled(true);
    const auto toggle = [&](const QString &t, const QString &tip) {
        auto *b = new QToolButton;
        b->setText(t);
        b->setToolTip(tip);
        b->setAccessibleName(tip);
        b->setCheckable(true);
        connect(b, &QToolButton::toggled, this, &FindBar::changed);
        return b;
    };
    aa = toggle("Aa", tr("Match upper and lower case"));
    word = toggle("ab|", tr("Whole words only"));
    re = toggle(".*", tr("Regular expression"));
    const auto button = [&](const QString &i, const QString &tip) {
        auto *b = new QToolButton;
        b->setIcon(icon(i));
        b->setToolTip(tip);
        b->setAccessibleName(tip);
        return b;
    };
    auto *up = button("up", tr("Previous match (Shift+F3)")), *down = button("down", tr("Next match (F3)")), *x = button("close", tr("Close (Esc)"));
    connect(up, &QToolButton::clicked, this, [this] { find(true); });
    connect(down, &QToolButton::clicked, this, [this] { find(false); });
    connect(x, &QToolButton::clicked, this, &FindBar::close);
    info = new QLabel;
    info->setMinimumWidth(130);
    info->setProperty("dim", true);
    a->addWidget(what, 1);
    for (QWidget *w : {(QWidget *)aa, (QWidget *)word, (QWidget *)re, (QWidget *)up, (QWidget *)down, (QWidget *)info, (QWidget *)x})
        a->addWidget(w);
    g->addLayout(a);
    second = new QWidget;
    auto *b = new QHBoxLayout(second);
    b->setContentsMargins(0, 0, 0, 0);
    with = new QLineEdit;
    with->setPlaceholderText(tr("Replace with"));
    with->setAccessibleName(tr("Replace with"));
    one = new QPushButton(tr("Replace"));
    all = new QPushButton(tr("Replace all"));
    b->addWidget(with, 1);
    b->addWidget(one);
    b->addWidget(all);
    g->addWidget(second);
    connect(one, &QPushButton::clicked, this, &FindBar::replaceOne);
    connect(all, &QPushButton::clicked, this, [this] {
        if (what->text().isEmpty())
            return;
        emit replaceAll({{"find", what->text()}, {"replace", with->text()}, {"case", aa->isChecked()}, {"word", word->isChecked()}, {"regex", re->isChecked()}});
    });
    connect(what, &QLineEdit::textChanged, this, [this] {
        changed();
        // Typing goes to the first match from where the search began.
        if (what->hasFocus())
            search(origin, false, true);
    });
    what->installEventFilter(this);
    with->installEventFilter(this);
    later.setSingleShot(true);
    later.setInterval(180);
    connect(&later, &QTimer::timeout, this, &FindBar::count);
    hide();
}

QJsonObject FindBar::query() const {
    return {{"text", what->text()}, {"regex", re->isChecked()}, {"case", aa->isChecked()}, {"word", word->isChecked()}, {"crlf", ed && ed->eol().size() == 2}};
}
void FindBar::status(const QString &s, bool bad) {
    info->setText(s);
    info->setProperty("bad", bad);
    info->style()->unpolish(info);
    info->style()->polish(info);
}

void FindBar::setEditor(Editor *e) {
    if (ed)
        disconnect(ed, nullptr, this, nullptr);
    if (ed && ed != e)
        ed->setMatcher(nullptr);
    ed = e;
    searching.reset();
    counting.reset();
    replacing.reset();
    if (ed) {
        connect(ed, &Editor::changed, this, [this] { if (isVisible()) later.start(); });
        if (isVisible())
            changed();
    }
    setEnabled(ed);
}
void FindBar::open(bool replace) {
    second->setVisible(replace);
    show();
    if (ed) {
        const Sel s = ed->selection();
        origin = s.from();
        if (!s.empty() && s.size() < 200) {
            const QString t = QString::fromUtf8(ed->text().read(s.from(), s.size()));
            if (!t.contains('\n'))
                what->setText(t);
        }
    }
    what->setFocus();
    what->selectAll();
    changed();
}
void FindBar::stop() {
    searching.reset();
    counting.reset();
    replacing.reset();
    later.stop();
}
void FindBar::close() {
    stop();
    hide();
    if (ed) {
        ed->setMatcher(nullptr);
        ed->setFocus();
    }
}

void FindBar::changed() {
    searching.reset();
    counting.reset();
    total = -1;
    if (!ed)
        return;
    what->setToolTip({});
    if (what->text().isEmpty()) {
        ed->setMatcher(nullptr);
        status({});
        return;
    }
    QString err;
    auto m = Matcher::make(query(), &err);
    ed->setMatcher(m);
    if (!m) {
        status(tr("Not valid"), true);
        info->setToolTip(err);
        what->setToolTip(err);
        return;
    }
    info->setToolTip({});
    status(tr("Searching…"));
    later.start();
}
void FindBar::count() {
    if (!ed || what->text().isEmpty() || !isVisible())
        return;
    counting = std::make_unique<Job>(QJsonObject{{"job", "count"}, {"query", query()}}, QList<Text>{ed->text()}, nullptr);
    connect(counting.get(), &Job::finished, this, [this] {
        if (!counting->error().isEmpty()) {
            status(tr("Not valid"), true);
            info->setToolTip(counting->error());
            return;
        }
        total = counting->info()["count"].toInteger();
        status(total == 0 ? tr("No matches") : total == 1 ? tr("1 match") : tr("%1 matches").arg(engine::number(quint64(total))));
    });
}
void FindBar::find(bool back) {
    if (!ed || what->text().isEmpty())
        return open(second->isVisible());
    const Sel s = ed->selection();
    search(back ? s.from() : s.to(), back, false);
}
void FindBar::search(quint64 from, bool back, bool typing) {
    if (!ed || what->text().isEmpty() || !Matcher::make(query(), nullptr))
        return;
    if (total < 0)
        status(tr("Searching…"));
    searching = std::make_unique<Job>(QJsonObject{{"job", "search"}, {"query", query()}, {"from", qint64(from)}, {"back", back}}, QList<Text>{ed->text()}, nullptr);
    connect(searching.get(), &Job::finished, this, [this, typing] {
        const QJsonObject &r = searching->info();
        if (!searching->error().isEmpty()) {
            status(tr("Not valid"), true);
            info->setToolTip(searching->error());
        } else if (r["found"].toBool()) {
            ed->select({quint64(r["a"].toInteger()), quint64(r["b"].toInteger())}, true);
            if (!typing) {
                origin = quint64(r["a"].toInteger());
                if (r["wrapped"].toBool())
                    emit say(tr("Went on from the other end of the text."));
            }
        } else {
            status(tr("No matches"));
        }
    });
}
void FindBar::replaceOne() {
    if (!ed || what->text().isEmpty())
        return;
    const Sel s = ed->selection();
    // Only a match that is selected gets replaced; otherwise go to the next one first.
    bool hit = false;
    if (auto m = Matcher::make(query(), nullptr); m && !s.empty())
        for (const auto &[a, b] : m->in(ed->text(), s.from(), s.to(), 1))
            hit = a == s.from() && b == s.to();
    if (!hit)
        return find(false);
    if (ed->locked())
        return;
    replacing = std::make_unique<Job>(QJsonObject{{"job", "replace-one"}, {"query", query()}, {"with", with->text()}, {"a", qint64(s.from())}, {"b", qint64(s.to())}}, QList<Text>{ed->text()}, nullptr);
    connect(replacing.get(), &Job::finished, this, [this, s] {
        if (replacing->texts().isEmpty() || ed->selection().from() != s.from() || ed->selection().to() != s.to())
            return;
        const Text t = replacing->texts()[0];
        ed->replace(s.from(), s.to(), t, false);
        ed->select({s.from() + t.size(), s.from() + t.size()});
        find(false);
    });
}
void FindBar::keyPressEvent(QKeyEvent *e) {
    if (e->key() == Qt::Key_Escape)
        close();
    else
        QWidget::keyPressEvent(e);
}
bool FindBar::eventFilter(QObject *o, QEvent *e) {
    if (e->type() == QEvent::KeyPress) {
        auto *k = static_cast<QKeyEvent *>(e);
        if (k->key() == Qt::Key_Return || k->key() == Qt::Key_Enter) {
            if (o == with && !(k->modifiers() & Qt::ShiftModifier))
                replaceOne();
            else
                find(k->modifiers() & Qt::ShiftModifier);
            return true;
        }
    }
    return QWidget::eventFilter(o, e);
}
