#include "log.h"
#include "engine.h"
#include <QCoreApplication>
#include <QDateTime>
#include <QDir>
#include <QFile>
#include <QMutex>
#include <QStandardPaths>
#include <exception>
#ifdef Q_OS_WIN
#include <windows.h>
#include <io.h>
#else
#include <csignal>
#include <fcntl.h>
#include <unistd.h>
#if __has_include(<execinfo.h>)
#include <execinfo.h>
#define HAVE_BACKTRACE
#endif
#endif

static QFile *file = nullptr;

QString logPath() { return QStandardPaths::writableLocation(QStandardPaths::AppLocalDataLocation) + "/log.txt"; }

static void put(const QString &s) {
    static QMutex m;
    const QMutexLocker l(&m);
    if (file) {
        file->write((QDateTime::currentDateTime().toString("yyyy-MM-dd HH:mm:ss ") + s + '\n').toUtf8());
        file->flush();
    }
}
static void message(QtMsgType t, const QMessageLogContext &, const QString &s) {
    if (t != QtDebugMsg && t != QtInfoMsg)
        put(s);
    fprintf(stderr, "%s\n", qPrintable(s));
}

#ifdef Q_OS_WIN
static LONG WINAPI fault(EXCEPTION_POINTERS *e) {
    if (file) {
        char b[160];
        const auto base = reinterpret_cast<quintptr>(GetModuleHandleW(nullptr));
        const int n = snprintf(b, sizeof b, "Crash: code %08lx at textools+0x%llx\n", e->ExceptionRecord->ExceptionCode,
                               static_cast<unsigned long long>(reinterpret_cast<quintptr>(e->ExceptionRecord->ExceptionAddress) - base));
        _write(file->handle(), b, unsigned(n));
    }
    return EXCEPTION_CONTINUE_SEARCH;
}
#else
static void fault(int sig) {
    // Only calls that are safe in a signal handler.
    if (file) {
        const int fd = file->handle();
        char b[] = "Crash: signal 00\n";
        b[14] = char('0' + sig / 10);
        b[15] = char('0' + sig % 10);
        [[maybe_unused]] auto r = write(fd, b, sizeof b - 1);
#ifdef HAVE_BACKTRACE
        void *f[64];
        backtrace_symbols_fd(f, backtrace(f, 64), fd);
#endif
    }
    signal(sig, SIG_DFL);
    raise(sig);
}
#endif

void startLog() {
    const QString p = logPath();
    QDir().mkpath(QFileInfo(p).path());
    if (QFileInfo(p).size() > 1 << 20) {
        QFile::remove(p + ".old");
        QFile::rename(p, p + ".old");
    }
    file = new QFile(p);
    if (!file->open(QIODevice::Append)) {
        delete file;
        file = nullptr;
    }
    put(QStringLiteral("Textools %1 started").arg(engine::version()));
    qInstallMessageHandler(message);
#ifdef Q_OS_WIN
    SetUnhandledExceptionFilter(fault);
#else
#ifdef HAVE_BACKTRACE
    void *f[2];
    backtrace(f, 2); // loads what it needs now, not in the middle of a crash
#endif
    for (int s : {SIGSEGV, SIGBUS, SIGFPE, SIGILL, SIGABRT})
        signal(s, fault);
#endif
}
