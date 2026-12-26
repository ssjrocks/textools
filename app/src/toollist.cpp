#include "toollist.h"
#include "theme.h"
#include <QHeaderView>
#include <QJsonObject>
#include <QKeyEvent>
#include <QLineEdit>
#include <QTreeWidget>
#include <QVBoxLayout>

ToolList::ToolList(const QJsonArray &catalog, QWidget *parent) : QWidget(parent) {
    setObjectName("side");
    setAttribute(Qt::WA_StyledBackground);
    auto *l = new QVBoxLayout(this);
    l->setContentsMargins(8, 8, 4, 0);
    search = new QLineEdit;
    search->setPlaceholderText(tr("Search %1 tools (Ctrl+K)").arg(catalog.size()));
    search->setAccessibleName(tr("Search tools"));
    search->setClearButtonEnabled(true);
    search->installEventFilter(this);
    tree = new QTreeWidget;
    tree->setAccessibleName(tr("Tools"));
    tree->header()->hide();
    tree->setIndentation(0);
    tree->setRootIsDecorated(false);
    tree->setHorizontalScrollBarPolicy(Qt::ScrollBarAlwaysOff);
    tree->setVerticalScrollMode(QAbstractItemView::ScrollPerPixel);
    tree->setUniformRowHeights(false);
    QMap<QString, QTreeWidgetItem *> groups;
    // Tools that aren't text in, text out sit with the others all the same.
    QJsonArray all = catalog;
    for (const auto &v : std::as_const(all)) {
        const QJsonObject t = v.toObject();
        const QString c = t["category"].toString();
        QTreeWidgetItem *&g = groups[c];
        if (!g) {
            g = new QTreeWidgetItem(tree, {c});
            g->setFlags(Qt::ItemIsEnabled);
            QFont f = font();
            f.setBold(true);
            g->setFont(0, f);
        }
        auto *i = new QTreeWidgetItem(g, {t["name"].toString()});
        i->setData(0, Qt::UserRole, t["id"].toString());
        i->setData(0, Qt::UserRole + 1, QString(t["name"].toString() + ' ' + t["summary"].toString() + ' ' + t["also"].toString() + ' ' + c).toLower());
        i->setToolTip(0, t["summary"].toString());
    }
    tree->expandAll();
    l->addWidget(search);
    l->addWidget(tree, 1);
    connect(search, &QLineEdit::textChanged, this, &ToolList::filter);
    connect(tree, &QTreeWidget::currentItemChanged, this, [this](QTreeWidgetItem *i) {
        const QString id = i ? i->data(0, Qt::UserRole).toString() : QString();
        if (!id.isEmpty() && !quiet)
            emit chosen(id);
    });
    connect(tree, &QTreeWidget::itemClicked, this, [this](QTreeWidgetItem *i) {
        if (i->childCount())
            i->setExpanded(!i->isExpanded());
        else
            emit chosen(i->data(0, Qt::UserRole).toString());
    });
}
void ToolList::focusSearch() {
    search->setFocus();
    search->selectAll();
}
void ToolList::filter(const QString &s) {
    const QStringList words = s.toLower().split(' ', Qt::SkipEmptyParts);
    QTreeWidgetItem *best = nullptr;
    int bestScore = 0;
    for (int g = 0; g < tree->topLevelItemCount(); ++g) {
        QTreeWidgetItem *top = tree->topLevelItem(g);
        bool any = false;
        for (int k = 0; k < top->childCount(); ++k) {
            QTreeWidgetItem *i = top->child(k);
            const QString hay = i->data(0, Qt::UserRole + 1).toString(), name = i->text(0).toLower();
            int score = 1;
            for (const QString &w : words) {
                if (!hay.contains(w)) {
                    score = 0;
                    break;
                }
                score += name.startsWith(w) ? 4 : name.contains(w) ? 2 : 0;
            }
            i->setHidden(!score);
            any |= score > 0;
            if (score > bestScore) {
                bestScore = score;
                best = i;
            }
        }
        top->setHidden(!any);
        if (any && !words.isEmpty())
            top->setExpanded(true);
    }
    quiet = true;
    if (!words.isEmpty())
        tree->setCurrentItem(best);
    quiet = false;
}
void ToolList::setCurrent(const QString &id) {
    quiet = true;
    for (int g = 0; g < tree->topLevelItemCount(); ++g)
        for (int k = 0; k < tree->topLevelItem(g)->childCount(); ++k)
            if (tree->topLevelItem(g)->child(k)->data(0, Qt::UserRole).toString() == id) {
                tree->setCurrentItem(tree->topLevelItem(g)->child(k));
                tree->scrollToItem(tree->topLevelItem(g)->child(k));
            }
    quiet = false;
}
bool ToolList::eventFilter(QObject *o, QEvent *e) {
    if (o == search && e->type() == QEvent::KeyPress) {
        const int k = static_cast<QKeyEvent *>(e)->key();
        if (k == Qt::Key_Down || k == Qt::Key_Up) {
            tree->setFocus();
            QCoreApplication::sendEvent(tree, e);
            return true;
        }
        if ((k == Qt::Key_Return || k == Qt::Key_Enter) && tree->currentItem()) {
            const QString id = tree->currentItem()->data(0, Qt::UserRole).toString();
            if (!id.isEmpty())
                emit chosen(id);
            return true;
        }
        if (k == Qt::Key_Escape && !search->text().isEmpty()) {
            search->clear();
            return true;
        }
    }
    return QWidget::eventFilter(o, e);
}
