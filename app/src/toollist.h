#pragma once
#include <QJsonArray>
#include <QWidget>
class QLineEdit;
class QTreeWidget;
class QTreeWidgetItem;

// All tools by category, with a search field.
class ToolList : public QWidget {
    Q_OBJECT
public:
    explicit ToolList(const QJsonArray &catalog, QWidget *parent = nullptr);
    void focusSearch();
    void setCurrent(const QString &id);
signals:
    void chosen(const QString &id);

protected:
    bool eventFilter(QObject *, QEvent *) override;

private:
    void filter(const QString &s);
    QLineEdit *search;
    QTreeWidget *tree;
    bool quiet = false;
};
