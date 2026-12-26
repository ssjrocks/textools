#include "updater.h"
#include "engine.h"
#include <QCoreApplication>
#include <QCryptographicHash>
#include <QDir>
#include <QFile>
#include <QJsonArray>
#include <QJsonDocument>
#include <QNetworkAccessManager>
#include <QNetworkReply>
#include <QProcess>
#include <QStandardPaths>
#include <QVersionNumber>

static QUrl latest() {
    // The tests point this at a server of their own.
    const QString t = qEnvironmentVariable("TEXTOOLS_UPDATE_URL");
    return t.isEmpty() ? QUrl("https://api.github.com/repos/ssjrocks/textools/releases/latest") : QUrl(t);
}

Updater::Updater(QObject *parent) : QObject(parent), net(new QNetworkAccessManager(this)) {}

bool Updater::newer(const QString &a, const QString &b) {
    return QVersionNumber::fromString(a) > QVersionNumber::fromString(b);
}
QString Updater::assetEnd() {
#ifdef Q_OS_WIN
    // The portable copy has no uninstaller beside it.
    return QFile::exists(QCoreApplication::applicationDirPath() + "/uninstall.exe") ? "-setup.exe" : QString();
#else
    if (!qEnvironmentVariable("APPIMAGE").isEmpty())
        return "-x86_64.AppImage";
    if (QCoreApplication::applicationDirPath().startsWith("/usr/") && !QStandardPaths::findExecutable("pkexec").isEmpty() && QFile::exists("/usr/bin/apt-get"))
        return "_amd64.deb";
    return {};
#endif
}

void Updater::check(bool asked) {
    if (reply)
        return;
    QNetworkRequest r(latest());
    r.setRawHeader("Accept", "application/vnd.github+json");
    r.setHeader(QNetworkRequest::UserAgentHeader, "Textools/" + engine::version());
    r.setTransferTimeout(20000);
    reply = net->get(r);
    connect(reply, &QNetworkReply::finished, this, [this, asked] { got(asked); });
}
void Updater::got(bool asked) {
    QNetworkReply *r = std::exchange(reply, nullptr);
    r->deleteLater();
    if (r->error() != QNetworkReply::NoError) {
        if (asked)
            emit nothing(tr("Couldn't look for updates: %1").arg(r->errorString()));
        return;
    }
    const QJsonObject o = QJsonDocument::fromJson(r->readAll()).object();
    version = o["tag_name"].toString();
    if (version.startsWith('v'))
        version.remove(0, 1);
    notes = o["body"].toString();
    page = o["html_url"].toString();
    asset.clear();
    if (!newer(version, engine::version())) {
        if (asked)
            emit nothing(tr("You have the latest version (%1).").arg(engine::version()));
        return;
    }
    const QString end = assetEnd();
    for (const auto &v : o["assets"].toArray()) {
        const QString n = v[QLatin1String("name")].toString();
        if (!end.isEmpty() && n.endsWith(end)) {
            name = n;
            asset = QUrl(v[QLatin1String("browser_download_url")].toString());
            digest = v[QLatin1String("digest")].toString();
        }
    }
    emit available(version);
}

void Updater::install() {
    if (reply)
        return;
    if (asset.isEmpty()) {
        emit failed(tr("This copy can't update itself. The new version is on the download page."));
        return;
    }
    const QString dir = QStandardPaths::writableLocation(QStandardPaths::CacheLocation) + "/update";
    QDir().mkpath(dir);
    // An AppImage has to end up on the disk it is started from.
    const QString app = qEnvironmentVariable("APPIMAGE");
    const QString path = app.isEmpty() ? dir + '/' + name : app + ".new";
    auto *f = new QFile(path);
    if (!f->open(QIODevice::WriteOnly | QIODevice::Truncate)) {
        emit failed(tr("Can't write %1: %2").arg(path, f->errorString()));
        delete f;
        return;
    }
    auto *hash = new QCryptographicHash(QCryptographicHash::Sha256);
    QNetworkRequest q(asset);
    q.setHeader(QNetworkRequest::UserAgentHeader, "Textools/" + engine::version());
    q.setTransferTimeout(60000);
    reply = net->get(q);
    f->setParent(reply);
    connect(reply, &QNetworkReply::readyRead, this, [this, f, hash] {
        const QByteArray b = reply->readAll();
        hash->addData(b);
        if (f->write(b) != b.size())
            reply->abort();
    });
    connect(reply, &QNetworkReply::downloadProgress, this, [this](qint64 a, qint64 b) { emit progress(b > 0 ? double(a) / double(b) : 0); });
    connect(reply, &QNetworkReply::finished, this, [this, f, hash, path] {
        QNetworkReply *r = std::exchange(reply, nullptr);
        const QString sum = "sha256:" + QString::fromLatin1(hash->result().toHex());
        delete hash;
        const bool wrote = f->error() == QFile::NoError && f->flush();
        f->close();
        r->deleteLater();
        if (r->error() != QNetworkReply::NoError || !wrote) {
            QFile::remove(path);
            emit failed(wrote ? tr("The download failed: %1").arg(r->errorString()) : tr("The download couldn't be saved. Is the disk full?"));
            return;
        }
        if (sum != digest) {
            QFile::remove(path);
            emit failed(tr("The download arrived damaged and was thrown away. Try again later."));
            return;
        }
        finish(path);
    });
}
void Updater::cancel() {
    if (reply)
        reply->abort();
}

void Updater::finish(const QString &file) {
#ifdef Q_OS_WIN
    // The installer waits until this program is closed, then starts the new one.
    if (QProcess::startDetached(file, {"/S", "/UPDATE"}))
        emit quitWanted();
    else
        emit failed(tr("The installer couldn't be started."));
#else
    const QString app = qEnvironmentVariable("APPIMAGE");
    if (!app.isEmpty()) {
        QFile::setPermissions(file, QFile::permissions(app) | QFile::ExeOwner | QFile::ReadOwner);
        if (::rename(QFile::encodeName(file).constData(), QFile::encodeName(app).constData()) == 0)
            emit installed(true);
        else
            emit failed(tr("%1 couldn't be replaced.").arg(app));
        return;
    }
    auto *p = new QProcess(this);
    connect(p, &QProcess::errorOccurred, this, [this, p](QProcess::ProcessError e) {
        if (e == QProcess::FailedToStart) {
            p->deleteLater();
            emit failed(tr("The installer couldn't be started."));
        }
    });
    connect(p, &QProcess::finished, this, [this, p, file](int code) {
        const QString out = QString::fromUtf8(p->readAll()).trimmed();
        p->deleteLater();
        QFile::remove(file);
        if (code == 0)
            emit installed(true);
        else if (code == 126 || code == 127)
            emit failed(tr("The update was not installed because it wasn't allowed."));
        else
            emit failed(tr("The update couldn't be installed: %1").arg(out.section('\n', -1)));
    });
    p->setProcessChannelMode(QProcess::MergedChannels);
    p->start("pkexec", {"/usr/bin/apt-get", "install", "-y", "--allow-downgrades", file});
#endif
}
