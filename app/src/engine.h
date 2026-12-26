// C++ side of the text engine (see ffi/src/lib.rs).
#pragma once
#include <QByteArray>
#include <QElapsedTimer>
#include <QJsonObject>
#include <QList>
#include <QObject>
#include <QString>
#include <QTimer>
#include <memory>
#include <vector>

struct TtText;
struct TtDoc;
struct TtJob;
struct TtDiff;
struct TtMatcher;

// One stretch of text that is laid out together: a line, or part of a very long one.
struct Part {
    quint64 start = 0, end = 0;
    bool first = false, last = false;
    bool operator==(const Part &) const = default;
};

// A text of any size that never changes. Copies are free.
class Text {
public:
    Text();
    explicit Text(const QByteArray &);
    explicit Text(TtText *);
    quint64 size() const;
    bool isEmpty() const { return size() == 0; }
    // Fewer bytes than asked for only if the text ends or the file can't be read.
    QByteArray read(quint64 a, quint64 n, bool *ok = nullptr) const;
    Text slice(quint64 a, quint64 b) const;
    qint64 newlines() const;
    qint64 newlinesBefore(quint64 p) const;
    qint64 lineStart(quint64 line) const;
    qint64 findNewline(quint64 p, quint64 limit) const;
    qint64 rfindNewline(quint64 p, quint64 limit) const;
    Part partAt(quint64 p) const;
    bool uses(const QString &path) const;
    bool changedOnDisk() const;
    bool sameAs(const Text &) const;
    const TtText *get() const { return t.get(); }

private:
    std::shared_ptr<TtText> t;
};

struct Sel {
    quint64 anchor = 0, cursor = 0;
    quint64 from() const { return qMin(anchor, cursor); }
    quint64 to() const { return qMax(anchor, cursor); }
    quint64 size() const { return to() - from(); }
    bool empty() const { return anchor == cursor; }
    bool operator==(const Sel &) const = default;
};

class Doc {
public:
    enum Kind { Typing, Deleting, Other };
    explicit Doc(const Text &t = {});
    const Text &text() const { return now; }
    void edit(quint64 a, quint64 b, const QByteArray &s, Kind k, Sel before);
    void insert(quint64 a, quint64 b, const Text &t, Sel before, Sel after);
    bool undo(Sel *s, bool redo = false);
    bool modified() const { return flags() & 1; }
    bool canUndo() const { return flags() & 2; }
    bool canRedo() const { return flags() & 4; }
    void markUnsaved();
    void saved(const Text &text, const Text *now);
    void forgetHistory();
    quint64 historyBytes() const;

private:
    int flags() const;
    void refresh();
    std::shared_ptr<TtDoc> d;
    Text now;
};

class Matcher {
public:
    // Null if the search can't be used; `error` says why.
    static std::shared_ptr<Matcher> make(const QJsonObject &query, QString *error);
    std::vector<std::pair<quint64, quint64>> in(const Text &t, quint64 a, quint64 b, int max = 5000) const;

private:
    std::shared_ptr<TtMatcher> m;
};

class Diff {
public:
    enum Kind { Error = -1, Same, Added, Removed, Changed };
    explicit Diff(TtDiff *);
    quint64 rows(bool inl) const;
    Kind row(quint64 r, bool inl, qint64 *a, qint64 *b) const;
    qint64 jump(quint64 row, bool back, bool inl) const;

private:
    std::shared_ptr<TtDiff> d;
};

// Work done in the background. Deleting it cancels it.
class Job : public QObject {
    Q_OBJECT
public:
    Job(const QJsonObject &request, const QList<Text> &texts, QObject *parent);
    ~Job() override;
    bool wait(int ms);
    void cancel();
    bool done() const { return ended; }
    const QJsonObject &info() const { return result; }
    QString error() const { return result["error"].toString(); }
    bool cancelled() const { return result["cancelled"].toBool(); }
    QList<Text> texts() const { return out; }
    std::shared_ptr<Diff> diff() const { return cmp; }
    qint64 elapsed() const { return ended ? took : clock.elapsed(); }
    // -1 while there is nothing to measure.
    double progress(QString *phase) const;
signals:
    void finished();

private:
    void poll();
    void collect();
    TtJob *j;
    QTimer timer;
    QElapsedTimer clock;
    qint64 took = 0;
    bool ended = false;
    QJsonObject result;
    QList<Text> out;
    std::shared_ptr<Diff> cmp;
};

namespace engine {
QString version();
QJsonArray catalog();
QStringList encodings();
void configure(const QString &temp, quint64 memory, int threads);
QJsonObject tempInfo();
QString size(quint64 bytes);
QString number(quint64 n);
}
