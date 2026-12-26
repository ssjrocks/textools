#pragma once
#include <QWidget>
class QCheckBox;
class QComboBox;
class QLineEdit;
class QSpinBox;
class QVBoxLayout;

// Counters you click up and down.
class Tally : public QWidget {
    Q_OBJECT
public:
    explicit Tally(QWidget *parent = nullptr);
signals:
    void newText(const QString &title, const QString &text);

protected:
    void keyPressEvent(QKeyEvent *) override;

private:
    struct Counter {
        QString name, key;
        qint64 value = 0, start = 0, step = 1;
    };
    void rebuild();
    void add(int i, int times);
    void load();
    void save() const;
    QString report() const;
    QList<Counter> list;
    QVBoxLayout *hold;
    QWidget *box = nullptr;
    QCheckBox *edit, *names, *plus, *minus, *clickName, *clickCount, *sound, *keys;
    QComboBox *align;
    QLineEdit *order;
    QSpinBox *size;
    QList<class QPushButton *> shown;
};
