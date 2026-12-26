#pragma once
#include <QObject>
#include <QUrl>
class QNetworkAccessManager;
class QNetworkReply;
class QFile;

// Looks for a newer release on GitHub and installs it. Nothing about you or your texts is sent.
class Updater : public QObject {
    Q_OBJECT
public:
    explicit Updater(QObject *parent = nullptr);
    void check(bool asked);
    void install();
    void cancel();
    QString version, notes, page;
    static bool newer(const QString &a, const QString &b);
    // Which file of a release fits this installation; empty if it has to be done by hand.
    static QString assetEnd();
signals:
    void available(const QString &version);
    void nothing(const QString &message);
    void progress(double part);
    void installed(bool restart);
    void failed(const QString &message);
    void quitWanted(); // the installer needs the program closed

private:
    void got(bool asked);
    void finish(const QString &file);
    QNetworkAccessManager *net;
    QNetworkReply *reply = nullptr;
    QUrl asset;
    QString digest, name;
};
