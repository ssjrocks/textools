// The chosen tool: its options, a live preview and the button that runs it. Everything here is
// built from the engine's catalogue.
#pragma once
#include "engine.h"
#include <QJsonArray>
#include <QWidget>
#include <functional>
class QButtonGroup;
class QComboBox;
class QFormLayout;
class QLabel;
class QPlainTextEdit;
class QProgressBar;
class QPushButton;
class QRadioButton;
class QToolButton;
class QVBoxLayout;

struct OpenText {
    QString title;
    quint64 id = 0; // which tab
};
struct ToolRun {
    QString id, name;
    QJsonObject options;
    bool selection = false; // only the selected part
    bool newTab = false;
    bool report = false;
    QList<quint64> inputs; // tabs, when the tool takes several texts
};

class ToolPanel : public QWidget {
    Q_OBJECT
public:
    explicit ToolPanel(const QJsonArray &catalog, QWidget *parent = nullptr);
    void setTool(const QString &id);
    QString tool() const { return cur["id"].toString(); }
    void setTexts(const QList<OpenText> &open, quint64 current, quint64 selected);
    void textChanged();
    // Gives the text of a tab; with `selection`, only what is selected there.
    std::function<Text(quint64 id, bool selection)> textOf;

    void setRunning(const Job *job); // null when nothing runs
    void showResult(const QString &message, const QJsonArray &stats, bool bad = false, bool undo = false);
    void setPreviewFont(const QFont &f);
    void start();
    void setOption(const QString &key, const QJsonValue &v);

protected:
    bool eventFilter(QObject *, QEvent *) override;

signals:
    void run(const ToolRun &r);
    void cancel();
    void undo();
    void openFileFor(int slot);

private:
    struct Field {
        QString key, type;
        QWidget *widget, *box;
        QString ifKey;
        QJsonArray ifValues;
        std::function<QJsonValue()> get;
        std::function<void(const QJsonValue &)> set;
        QJsonValue normal;
    };
    void build();
    void buildSlots();
    void showFields();
    QJsonObject options(bool forFile = false) const;
    void optionChanged();
    void preview();
    void tick();
    bool takesOne() const;
    bool generates() const;

    QJsonArray tools;
    QJsonObject cur;
    QList<Field> fields;
    QList<QComboBox *> inputs;
    QList<quint64> wanted;
    QList<OpenText> open;
    quint64 current = 0, selected = 0;
    const Job *running = nullptr;

    QLabel *name, *summary, *result, *stats, *phase, *previewTitle, *scopeLabel;
    QWidget *body = nullptr, *slotBox = nullptr;
    QVBoxLayout *hold;
    QRadioButton *whole, *part, *here, *tab;
    QWidget *scopeRow, *destRow, *busy;
    QPushButton *go, *stop;
    QToolButton *undoButton, *more = nullptr;
    QProgressBar *bar;
    QPlainTextEdit *sample;
    QTimer later, ticker;
    std::unique_ptr<Job> trial;
};
