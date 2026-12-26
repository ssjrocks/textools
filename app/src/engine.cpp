#include "engine.h"
#include <QJsonArray>
#include <QJsonDocument>
#include <QLocale>

extern "C" {
struct TtBuf {
    char *data;
    size_t len, cap;
};
struct TtPart {
    quint64 start, end;
    bool first, last;
};
void tt_buf_free(TtBuf);
TtBuf tt_version();
TtBuf tt_catalog();
TtBuf tt_encodings();
void tt_config(const char *, size_t);
TtBuf tt_temp_info();
TtText *tt_text_new(const char *, size_t);
void tt_text_free(TtText *);
quint64 tt_text_len(const TtText *);
bool tt_text_same(const TtText *, const TtText *);
bool tt_text_read(const TtText *, quint64, size_t, char *);
TtText *tt_text_slice(const TtText *, quint64, quint64);
qint64 tt_text_newlines(const TtText *);
qint64 tt_text_newlines_before(const TtText *, quint64);
qint64 tt_text_line_start(const TtText *, quint64);
qint64 tt_text_find_nl(const TtText *, quint64, quint64);
qint64 tt_text_rfind_nl(const TtText *, quint64, quint64);
bool tt_text_part(const TtText *, quint64, TtPart *);
bool tt_text_uses(const TtText *, const char *, size_t);
bool tt_text_changed_on_disk(const TtText *);
TtDoc *tt_doc_new(const TtText *);
void tt_doc_free(TtDoc *);
TtText *tt_doc_text(const TtDoc *);
void tt_doc_edit(TtDoc *, quint64, quint64, const char *, size_t, int, quint64, quint64);
void tt_doc_insert(TtDoc *, quint64, quint64, const TtText *, const quint64 *, const quint64 *);
bool tt_doc_undo(TtDoc *, bool, quint64 *);
int tt_doc_flags(const TtDoc *);
void tt_doc_mark_unsaved(TtDoc *);
void tt_doc_saved(TtDoc *, const TtText *, const TtText *);
void tt_doc_forget(TtDoc *);
quint64 tt_doc_history_bytes(const TtDoc *);
TtMatcher *tt_matcher_new(const char *, size_t, TtBuf *);
void tt_matcher_free(TtMatcher *);
size_t tt_matcher_in(const TtMatcher *, const TtText *, quint64, quint64, quint64 *, size_t);
TtJob *tt_job_start(const char *, size_t, const TtText *const *, size_t);
bool tt_job_wait(const TtJob *, quint32);
TtBuf tt_job_progress(const TtJob *, quint64 *, quint64 *);
void tt_job_cancel(const TtJob *);
void tt_job_free(TtJob *);
TtBuf tt_job_info(const TtJob *);
TtText *tt_job_text(const TtJob *, size_t);
TtDiff *tt_job_diff(const TtJob *);
void tt_diff_free(TtDiff *);
quint64 tt_diff_rows(const TtDiff *, bool);
int tt_diff_row(const TtDiff *, quint64, bool, qint64 *, qint64 *);
qint64 tt_diff_jump(const TtDiff *, quint64, bool, bool);
}

static QByteArray take(TtBuf b) {
    QByteArray r(b.data, qsizetype(b.len));
    tt_buf_free(b);
    return r;
}
static QByteArray json(const QJsonObject &o) { return QJsonDocument(o).toJson(QJsonDocument::Compact); }

Text::Text() : Text(tt_text_new(nullptr, 0)) {}
Text::Text(const QByteArray &b) : Text(tt_text_new(b.constData(), size_t(b.size()))) {}
Text::Text(TtText *p) : t(p, tt_text_free) {}
quint64 Text::size() const { return tt_text_len(t.get()); }
QByteArray Text::read(quint64 a, quint64 n, bool *ok) const {
    const quint64 len = size();
    a = qMin(a, len);
    n = qMin(n, len - a);
    QByteArray r(qsizetype(n), Qt::Uninitialized);
    const bool good = tt_text_read(t.get(), a, size_t(n), r.data());
    if (ok)
        *ok = good;
    return good ? r : QByteArray();
}
Text Text::slice(quint64 a, quint64 b) const {
    TtText *p = tt_text_slice(t.get(), a, b);
    return p ? Text(p) : Text();
}
qint64 Text::newlines() const { return tt_text_newlines(t.get()); }
qint64 Text::newlinesBefore(quint64 p) const { return tt_text_newlines_before(t.get(), p); }
qint64 Text::lineStart(quint64 line) const { return tt_text_line_start(t.get(), line); }
qint64 Text::findNewline(quint64 p, quint64 limit) const { return tt_text_find_nl(t.get(), p, limit); }
qint64 Text::rfindNewline(quint64 p, quint64 limit) const { return tt_text_rfind_nl(t.get(), p, limit); }
Part Text::partAt(quint64 p) const {
    TtPart x{};
    if (!tt_text_part(t.get(), p, &x)) {
        // The file can't be read right now. Pretend there is one row here.
        const quint64 a = qMin(p, size()) / 4096 * 4096;
        return {a, qMin(a + 4096, size()), a == 0, false};
    }
    return {x.start, x.end, x.first, x.last};
}
bool Text::uses(const QString &path) const {
    const QByteArray b = path.toUtf8();
    return tt_text_uses(t.get(), b.constData(), size_t(b.size()));
}
bool Text::changedOnDisk() const { return tt_text_changed_on_disk(t.get()); }
bool Text::sameAs(const Text &o) const { return tt_text_same(t.get(), o.t.get()); }

Doc::Doc(const Text &t) : d(tt_doc_new(t.get()), tt_doc_free) { refresh(); }
void Doc::refresh() { now = Text(tt_doc_text(d.get())); }
int Doc::flags() const { return tt_doc_flags(d.get()); }
void Doc::edit(quint64 a, quint64 b, const QByteArray &s, Kind k, Sel before) {
    tt_doc_edit(d.get(), a, b, s.constData(), size_t(s.size()), k, before.anchor, before.cursor);
    refresh();
}
void Doc::insert(quint64 a, quint64 b, const Text &t, Sel before, Sel after) {
    const quint64 x[2] = {before.anchor, before.cursor}, y[2] = {after.anchor, after.cursor};
    tt_doc_insert(d.get(), a, b, t.get(), x, y);
    refresh();
}
bool Doc::undo(Sel *s, bool redo) {
    quint64 x[2] = {0, 0};
    if (!tt_doc_undo(d.get(), redo, x))
        return false;
    refresh();
    *s = {x[0], x[1]};
    return true;
}
void Doc::markUnsaved() { tt_doc_mark_unsaved(d.get()); }
void Doc::saved(const Text &text, const Text *n) {
    tt_doc_saved(d.get(), text.get(), n ? n->get() : nullptr);
    refresh();
}
void Doc::forgetHistory() { tt_doc_forget(d.get()); }
quint64 Doc::historyBytes() const { return tt_doc_history_bytes(d.get()); }

std::shared_ptr<Matcher> Matcher::make(const QJsonObject &query, QString *error) {
    const QByteArray q = json(query);
    TtBuf err;
    TtMatcher *p = tt_matcher_new(q.constData(), size_t(q.size()), &err);
    const QByteArray e = take(err);
    if (error)
        *error = QString::fromUtf8(e);
    if (!p)
        return nullptr;
    auto r = std::make_shared<Matcher>();
    r->m = std::shared_ptr<TtMatcher>(p, tt_matcher_free);
    return r;
}
std::vector<std::pair<quint64, quint64>> Matcher::in(const Text &t, quint64 a, quint64 b, int max) const {
    std::vector<quint64> v(size_t(max) * 2);
    const size_t n = tt_matcher_in(m.get(), t.get(), a, b, v.data(), size_t(max));
    std::vector<std::pair<quint64, quint64>> r;
    r.reserve(n);
    for (size_t i = 0; i < n; ++i)
        r.emplace_back(v[i * 2], v[i * 2 + 1]);
    return r;
}

Diff::Diff(TtDiff *p) : d(p, tt_diff_free) {}
quint64 Diff::rows(bool inl) const { return tt_diff_rows(d.get(), inl); }
Diff::Kind Diff::row(quint64 r, bool inl, qint64 *a, qint64 *b) const {
    *a = *b = -1;
    return Kind(tt_diff_row(d.get(), r, inl, a, b));
}
qint64 Diff::jump(quint64 row, bool back, bool inl) const { return tt_diff_jump(d.get(), row, back, inl); }

Job::Job(const QJsonObject &request, const QList<Text> &texts, QObject *parent) : QObject(parent) {
    const QByteArray q = json(request);
    std::vector<const TtText *> v;
    for (const Text &t : texts)
        v.push_back(t.get());
    clock.start();
    j = tt_job_start(q.constData(), size_t(q.size()), v.data(), v.size());
    connect(&timer, &QTimer::timeout, this, &Job::poll);
    timer.start(3); // small texts are done by then
}
Job::~Job() { tt_job_free(j); }
bool Job::wait(int ms) { return ended || tt_job_wait(j, quint32(ms)); }
void Job::cancel() { tt_job_cancel(j); }
void Job::poll() {
    if (!tt_job_wait(j, 0)) {
        timer.setInterval(qMin(40, timer.interval() * 2));
        return;
    }
    timer.stop();
    collect();
    emit finished();
}
void Job::collect() {
    took = clock.elapsed();
    ended = true;
    result = QJsonDocument::fromJson(take(tt_job_info(j))).object();
    for (size_t i = 0;; ++i) {
        TtText *t = tt_job_text(j, i);
        if (!t)
            break;
        out.append(Text(t));
    }
    if (TtDiff *p = tt_job_diff(j))
        cmp = std::make_shared<Diff>(p);
}
double Job::progress(QString *phase) const {
    quint64 d = 0, t = 0;
    const QByteArray p = take(tt_job_progress(j, &d, &t));
    if (phase)
        *phase = QString::fromUtf8(p);
    return t ? qBound(0.0, double(d) / double(t), 1.0) : -1;
}

namespace engine {
QString version() { return QString::fromUtf8(take(tt_version())); }
QJsonArray catalog() { return QJsonDocument::fromJson(take(tt_catalog())).array(); }
QStringList encodings() { return QString::fromUtf8(take(tt_encodings())).split('\n'); }
void configure(const QString &temp, quint64 memory, int threads) {
    const QByteArray b = json({{"temp", temp}, {"memory", qint64(memory)}, {"threads", threads}});
    tt_config(b.constData(), size_t(b.size()));
}
QJsonObject tempInfo() { return QJsonDocument::fromJson(take(tt_temp_info())).object(); }
QString number(quint64 n) { return QLocale(QLocale::English).toString(n); }
QString size(quint64 n) {
    if (n < 1000)
        return n == 1 ? QStringLiteral("1 byte") : QStringLiteral("%1 bytes").arg(n);
    static const char *u[] = {"KB", "MB", "GB", "TB", "PB"};
    double v = double(n) / 1000;
    int i = 0;
    while (v >= 999.5 && i < 4) {
        v /= 1000;
        ++i;
    }
    return QStringLiteral("%1 %2").arg(v, 0, 'f', v < 10 ? 2 : 1).arg(u[i]);
}
}
