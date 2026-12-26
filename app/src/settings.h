#pragma once
#include <QDialog>
#include <QFont>

struct Prefs {
    QFont font;
    QString theme, temp;
    int tab = 4, threads = 0;
    double memory = 0; // GB, 0 = work it out
    bool wrap = true, updates = true;
    static Prefs load();
    void store() const;
    void apply() const; // the parts the engine needs
};

class SettingsDialog : public QDialog {
    Q_OBJECT
public:
    SettingsDialog(const Prefs &p, QWidget *parent);
    Prefs prefs() const;

private:
    class QFontComboBox *family;
    class QSpinBox *size, *tab, *threads;
    class QComboBox *look;
    class QLineEdit *temp;
    class QDoubleSpinBox *memory;
    class QCheckBox *wrap, *updates;
};
