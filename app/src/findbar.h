#pragma once
#include "editor.h"
#include <QPointer>
#include <QWidget>
class QLabel;
class QLineEdit;
class QToolButton;
class QPushButton;

// Find and replace for the text in front.
class FindBar : public QWidget {
    Q_OBJECT
public:
    explicit FindBar(QWidget *parent = nullptr);
    void setEditor(Editor *e);
    void open(bool replace);
    void find(bool back);
    void close();
    void stop(); // whatever is searching or counting
    QJsonObject query() const;
signals:
    void replaceAll(const QJsonObject &options);
    void say(const QString &);

protected:
    void keyPressEvent(QKeyEvent *) override;
    bool eventFilter(QObject *, QEvent *) override;

private:
    void changed();
    void count();
    void replaceOne();
    void search(quint64 from, bool back, bool typing);
    void status(const QString &s, bool bad = false);
    QPointer<Editor> ed;
    QLineEdit *what, *with;
    QToolButton *aa, *word, *re;
    QWidget *second;
    QLabel *info;
    QPushButton *one, *all;
    std::unique_ptr<Job> searching, counting, replacing;
    QTimer later;
    qint64 total = -1;
    quint64 origin = 0;
};
