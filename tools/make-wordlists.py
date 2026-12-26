#!/usr/bin/env python3
"""Builds the word lists in engine/data from SCOWL and WordNet.

Get the sources (nothing is installed):
    apt-get download scowl wordnet-base
    dpkg -x scowl_*.deb build/wordsrc/x-scowl
    dpkg -x wordnet-base_*.deb build/wordsrc/x-wordnet-base
"""
import re
from pathlib import Path

root = Path(__file__).resolve().parent.parent
scowl = root / "build/wordsrc/x-scowl/usr/share/dict/scowl"
wn = root / "build/wordsrc/x-wordnet-base/usr/share/wordnet"
out = root / "engine/data"

level = {}
for n in (10, 20, 35, 40, 50):
    for kind in ("english", "american"):
        for w in (scowl / f"{kind}-words.{n}").read_text("latin-1").split():
            if re.fullmatch(r"[a-z]+", w) and (len(w) > 1 or w in "ai"):
                level.setdefault(w, n)

# How often each word was seen per part of speech, and which ones are rude.
POS = {"n": "noun", "v": "verb", "a": "adj", "s": "adj", "r": "adv"}
count, rude, coarse = {}, set(), set()
sense_total = {}
for line in (wn / "cntlist.rev").read_text().splitlines():
    key, _, n = line.split()
    lemma, rest = key.split("%")
    p = {"1": "noun", "2": "verb", "3": "adj", "5": "adj", "4": "adv"}[rest[0]]
    count[lemma, p] = count.get((lemma, p), 0) + int(n)
    sense_total[lemma] = sense_total.get(lemma, 0) + int(n)
known = {}
for p in ("noun", "verb", "adj", "adv"):
    for line in (wn / f"index.{p}").read_text().splitlines():
        if not line.startswith("  "):
            known.setdefault(line.split()[0], set()).add(p)
    for line in (wn / f"data.{p}").read_text().splitlines():
        if line.startswith("  "):
            continue
        head, gloss = line.split(" | ", 1)
        f = head.split()
        words = [f[4 + 2 * i].lower().split("(")[0] for i in range(int(f[3], 16))]
        if re.search(r"\b(obscene|ethnic slur|slur)\b", gloss):
            rude.update(words)
        if re.search(r"\b(vulgar|obscen\w*|slurs?|offensive (term|name|word)|disparag\w+|derogatory|"
                     r"sexual\w*|genital\w*|penis|vagina|coitus|copulat\w*|prostitut\w*|excrement|feces|"
                     r"suicide|rape|murder|genocide|homosexual\w*|insulting|terms? of abuse)\b", gloss):
            coarse.update(words)

# Everything stays in the big list (it only answers what people type in), but rude words come last.
bad = {w for w in level if sense_total.get(w, 0) < 20 and any(w == r + e for r in rude for e in ("", "s", "es", "ed", "ing", "er", "ers", "y"))}
common = sorted(level, key=lambda w: (w in bad, level[w], -sense_total.get(w, 0), len(w), w))
(out / "words.txt").write_text("\n".join(common) + "\n")

skip = coarse | bad | rude
for p, name in (("noun", "nouns"), ("verb", "verbs"), ("adj", "adjectives")):
    v = []
    for w in common:
        if level[w] > 35 or w in skip or len(w) < 3 or p not in known.get(w, ()):
            continue
        c = {q: count.get((w, q), 0) for q in known[w]}
        # Mostly used as this kind of word.
        if c[p] * 2 >= sum(c.values()) and (c[p] > 0 or len(known[w]) == 1):
            v.append(w)
    (out / f"{name}.txt").write_text("\n".join(v) + "\n")
    print(name, len(v), v[:12], v[-5:])
print("words", len(common), "rude ones last", len(bad))
