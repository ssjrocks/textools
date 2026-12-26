#include "store.h"
#include <QCoreApplication>
#include <QHash>
#include <QMutex>
#include <QSettings>
#include <QThreadPool>

namespace {
struct Store {
    QHash<QString, QVariant> all;
    QMutex lock; // for what follows
    QHash<QString, QVariant> changed; // still to be written; without a value: to be removed
    bool wipe = false, queued = false;
    QThreadPool pool;

    Store() {
        pool.setMaxThreadCount(1);
        const QSettings s;
        for (const QString &k : s.allKeys())
            all[k] = s.value(k);
        qAddPostRoutine(store::flush);
    }
    void change(const QString &key, const QVariant &value) {
        const QMutexLocker l(&lock);
        changed[key] = value;
        queue();
    }
    void queue() {
        if (!queued)
            pool.start([this] { write(); });
        queued = true;
    }
    void write() {
        QHash<QString, QVariant> c;
        bool w;
        {
            const QMutexLocker l(&lock);
            c.swap(changed);
            w = std::exchange(wipe, false);
            queued = false;
        }
        QSettings s;
        if (w)
            s.clear();
        for (auto i = c.cbegin(); i != c.cend(); ++i)
            i->isValid() ? s.setValue(i.key(), *i) : s.remove(i.key());
        s.sync();
    }
};
Store &it() {
    static Store s;
    return s;
}
}

QVariant store::get(const QString &key, const QVariant &otherwise) { return it().all.value(key, otherwise); }
void store::set(const QString &key, const QVariant &value) {
    QVariant &v = it().all[key];
    if (v.isValid() && v == value)
        return;
    v = value;
    it().change(key, value);
}
void store::remove(const QString &key) {
    if (it().all.remove(key))
        it().change(key, {});
}
void store::clear() {
    Store &s = it();
    s.all.clear();
    const QMutexLocker l(&s.lock);
    s.changed.clear();
    s.wipe = true;
    s.queue();
}
void store::flush() { it().pool.waitForDone(); }
