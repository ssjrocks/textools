#include "engine.h"
#include "log.h"
#include "mainwindow.h"
#include "theme.h"
#include <QApplication>
#include <QFileInfo>
#include <QLocalServer>
#include <QLocalSocket>
#include <cstdio>

// One window for everything: a second start hands its files to the first.
static QString door() {
    return "textools-" + QString::fromLocal8Bit(qgetenv(
#ifdef Q_OS_WIN
        "USERNAME"
#else
        "USER"
#endif
    ));
}
static bool handOver(const QStringList &files) {
    QLocalSocket s;
    s.connectToServer(door());
    if (!s.waitForConnected(300))
        return false;
    QByteArray b = files.join('\n').toUtf8() + '\n';
    b += qgetenv("XDG_ACTIVATION_TOKEN") + '\0';
    s.write(b);
    s.waitForBytesWritten(1000);
    // The answer shows that somebody is really there.
    return s.waitForReadyRead(1500);
}

int main(int argc, char **argv) {
    for (int i = 1; i < argc; ++i)
        if (!qstrcmp(argv[i], "--version")) {
            printf("Textools %s\n", qPrintable(engine::version()));
            return 0;
        }
    QCoreApplication::setOrganizationName("Textools");
    QCoreApplication::setApplicationName("Textools");
    QGuiApplication::setDesktopFileName("textools");
    QApplication app(argc, argv);
    app.setApplicationVersion(engine::version());
    app.setWindowIcon(QIcon(":/textools.png"));
    QStringList files;
    bool own = false;
    for (const QString &a : app.arguments().mid(1)) {
        if (a == "--new-window")
            own = true;
        else if (!a.startsWith("--"))
            files << QFileInfo(a.startsWith("file://") ? QUrl(a).toLocalFile() : a).absoluteFilePath();
    }
    if (!own && handOver(files))
        return 0;
    startLog();
    const Prefs p = Prefs::load();
    p.apply();
    applyTheme(app, p.theme);
    MainWindow w;
    QLocalServer server;
    if (!own) {
        QLocalServer::removeServer(door());
        server.setSocketOptions(QLocalServer::UserAccessOption);
        server.listen(door());
        QObject::connect(&server, &QLocalServer::newConnection, &w, [&] {
            QLocalSocket *s = server.nextPendingConnection();
            QObject::connect(s, &QLocalSocket::disconnected, s, &QObject::deleteLater);
            auto got = std::make_shared<QByteArray>();
            QObject::connect(s, &QLocalSocket::readyRead, &w, [&w, s, got] {
                *got += s->readAll();
                if (!got->endsWith('\0'))
                    return;
                got->chop(1);
                s->write("ok");
                s->flush();
                QStringList f = QString::fromUtf8(*got).split('\n');
                const QString token = f.takeLast();
                f.removeAll(QString());
                if (!token.isEmpty())
                    qputenv("XDG_ACTIVATION_TOKEN", token.toUtf8());
                w.openFiles(f);
                w.setWindowState(w.windowState() & ~Qt::WindowMinimized);
                w.show();
                w.raise();
                w.activateWindow();
            });
        });
    }
    w.show();
    w.openFiles(files);
    return app.exec();
}
