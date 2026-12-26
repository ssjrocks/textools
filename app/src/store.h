#pragma once
#include <QVariant>

// The settings. Kept in memory and written by a thread of their own: writing waits until the disk has
// it, which can take seconds on a busy one, and the window must not wait with it.
// All of this is for the window's thread only.
namespace store {
QVariant get(const QString &key, const QVariant &otherwise = {});
void set(const QString &key, const QVariant &value);
void remove(const QString &key);
void clear();
void flush(); // waits until everything is written; also done when the program ends
}
