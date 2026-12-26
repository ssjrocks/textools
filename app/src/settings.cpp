#include "settings.h"
#include "engine.h"
#include "store.h"
#include <QCheckBox>
#include <QComboBox>
#include <QDialogButtonBox>
#include <QFileDialog>
#include <QFontComboBox>
#include <QFontDatabase>
#include <QFormLayout>
#include <QHBoxLayout>
#include <QLabel>
#include <QLineEdit>
#include <QPushButton>
#include <QSpinBox>
#include <QThread>

Prefs Prefs::load() {
    Prefs p;
    p.font = QFontDatabase::systemFont(QFontDatabase::FixedFont);
    if (p.font.pointSizeF() < 6)
        p.font.setPointSizeF(11);
    if (const QString f = ::store::get("font").toString(); !f.isEmpty())
        p.font.setFamily(f);
    p.font.setPointSizeF(qBound(5.0, ::store::get("fontSize", p.font.pointSizeF()).toDouble(), 72.0));
    p.theme = ::store::get("theme", "system").toString();
    p.temp = ::store::get("temp").toString();
    p.tab = qBound(1, ::store::get("tab", 4).toInt(), 32);
    p.threads = ::store::get("threads", 0).toInt();
    p.memory = ::store::get("memory", 0).toDouble();
    p.wrap = ::store::get("wrap", true).toBool();
    p.updates = ::store::get("updates", true).toBool();
    return p;
}
void Prefs::store() const {
    ::store::set("font", font.family());
    ::store::set("fontSize", font.pointSizeF());
    ::store::set("theme", theme);
    ::store::set("temp", temp);
    ::store::set("tab", tab);
    ::store::set("threads", threads);
    ::store::set("memory", memory);
    ::store::set("wrap", wrap);
    ::store::set("updates", updates);
}
void Prefs::apply() const { engine::configure(temp, quint64(memory * 1e9), threads); }

SettingsDialog::SettingsDialog(const Prefs &p, QWidget *parent) : QDialog(parent) {
    setWindowTitle(tr("Settings"));
    auto *f = new QFormLayout(this);
    f->setContentsMargins(18, 16, 18, 14);
    f->setVerticalSpacing(10);
    f->setHorizontalSpacing(16);
    const auto note = [&](const QString &s) {
        auto *l = new QLabel(s);
        l->setProperty("dim", true);
        l->setWordWrap(true);
        f->addRow(QString(), l);
    };
    auto *fr = new QHBoxLayout;
    family = new QFontComboBox;
    family->setFontFilters(QFontComboBox::MonospacedFonts);
    family->setCurrentFont(p.font);
    family->setAccessibleName(tr("Font"));
    size = new QSpinBox;
    size->setRange(5, 72);
    size->setValue(qRound(p.font.pointSizeF()));
    size->setSuffix(tr(" pt"));
    size->setAccessibleName(tr("Font size"));
    fr->addWidget(family, 1);
    fr->addWidget(size);
    f->addRow(tr("Font"), fr);
    look = new QComboBox;
    look->addItem(tr("Same as the system"), "system");
    look->addItem(tr("Light"), "light");
    look->addItem(tr("Dark"), "dark");
    look->setCurrentIndex(qMax(0, look->findData(p.theme)));
    f->addRow(tr("Appearance"), look);
    tab = new QSpinBox;
    tab->setRange(1, 32);
    tab->setValue(p.tab);
    f->addRow(tr("Tab width"), tab);
    wrap = new QCheckBox(tr("Wrap long lines on screen"));
    wrap->setChecked(p.wrap);
    f->addRow(QString(), wrap);

    const QJsonObject info = engine::tempInfo();
    auto *tr_ = new QHBoxLayout;
    temp = new QLineEdit(p.temp);
    temp->setPlaceholderText(info["folder"].toString());
    temp->setMinimumWidth(340);
    auto *pick = new QPushButton(tr("Choose…"));
    connect(pick, &QPushButton::clicked, this, [this] {
        const QString d = QFileDialog::getExistingDirectory(this, tr("Folder for working files"), temp->text());
        if (!d.isEmpty())
            temp->setText(d);
    });
    tr_->addWidget(temp, 1);
    tr_->addWidget(pick);
    f->addRow(tr("Working files"), tr_);
    note(tr("Results too big for memory are kept here until you close them. %1 free now. A fast disk helps.").arg(engine::size(quint64(info["free"].toInteger()))));
    memory = new QDoubleSpinBox;
    memory->setRange(0, 4096);
    memory->setDecimals(1);
    memory->setSuffix(tr(" GB"));
    memory->setSpecialValueText(tr("Automatic (%1 now)").arg(engine::size(quint64(info["memory"].toInteger()))));
    memory->setValue(p.memory);
    f->addRow(tr("Memory for tools"), memory);
    threads = new QSpinBox;
    threads->setRange(0, 256);
    threads->setSpecialValueText(tr("Automatic (%1)").arg(QThread::idealThreadCount()));
    threads->setValue(p.threads);
    f->addRow(tr("Threads"), threads);
    updates = new QCheckBox(tr("Look for updates when starting"));
    updates->setChecked(p.updates);
    f->addRow(QString(), updates);
    note(tr("Asks GitHub for the newest version. Your texts never leave this computer."));
    auto *b = new QDialogButtonBox(QDialogButtonBox::Ok | QDialogButtonBox::Cancel);
    connect(b, &QDialogButtonBox::accepted, this, &QDialog::accept);
    connect(b, &QDialogButtonBox::rejected, this, &QDialog::reject);
    f->addRow(b);
}
Prefs SettingsDialog::prefs() const {
    Prefs p;
    p.font = family->currentFont();
    p.font.setPointSizeF(size->value());
    p.theme = look->currentData().toString();
    p.temp = temp->text().trimmed();
    p.tab = tab->value();
    p.threads = threads->value();
    p.memory = memory->value();
    p.wrap = wrap->isChecked();
    p.updates = updates->isChecked();
    return p;
}
