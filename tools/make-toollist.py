#!/usr/bin/env python3
"""Write TOOLS.md from the catalogue: every tool, and where the tools of the two websites ended up."""
import json, os, re, subprocess
root = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..')
cli = root + '/target/release/textools-cli'
cat, tools, order = '', {}, []
for line in subprocess.run([cli, 'list'], capture_output=True, text=True, check=True).stdout.split('\n'):
    if line and not line.startswith(' '):
        cat = line
        order.append(cat)
    elif line.strip():
        i, s = line.split(None, 1)
        name = subprocess.run([cli, 'help', i], capture_output=True, text=True, check=True).stdout.split('\n')[0]
        tools[i] = (cat, name.split(': ')[0].strip(), s.strip())
TT = """add-commas-to-numbers:add-commas add-line-breaks:add-line-breaks add-line-numbers:number-lines add-prefix-suffix:add-prefix-suffix
bold-text-generator:bold-text center-text:center-text concatenate-text:merge-lines convert-case:convert-case cursive-text-generator:cursive-text
difference-checker:compare-texts email-extractor:extract-emails extract-column:extract-column filler-text:filler-text find-and-replace:find-replace
html-encode-decode:html-encode html-escape-unescape:html-escape italic-text-generator:italic-text justify-text:justify-text
normalize-unicode-text:normalize-unicode old-english-text-generator:old-english-text pad-text:pad-text password-generator:password
pronounceable-password-generator:pronounceable-password random-email-generator:random-emails random-number-generator:random-numbers
random-string-generator:random-strings random-word-generator:random-words remove-duplicate-lines:remove-duplicate-lines remove-emojis:remove-emojis
remove-empty-lines:remove-empty-lines remove-extra-spaces:remove-extra-spaces remove-letter-accents:remove-accents remove-line-breaks:remove-line-breaks
remove-lines-containing:remove-lines-containing remove-unwanted-characters:remove-characters replace-smart-straight-quotes:smart-quotes
reverse-letters:reverse-letters reverse-list:reverse-list reverse-words:reverse-words sort-text:sort-lines spaces-to-tabs:spaces-to-tabs
split-text:split-text strip-html-tags:strip-html swap-columns:swap-columns tabs-to-spaces:tabs-to-spaces unique-username-generator:usernames
upside-down-text:upside-down-text url-encode-decode:url-encode url-extractor:extract-urls word-count:count-text word-wrap:word-wrap"""
TM = """add-prefixsuffix-into-line:add-prefix-suffix addremove-line-breaks:add-line-breaks,remove-line-breaks add-repeats-tool:repeat-text
ascii-unicode-converter:character-codes binary-code-translator:binary-code combination-generator:combinations convert-timestamp-unix-tool:convert-timestamps
count-characters-words-lines:count-text delimited-column-extractor:extract-column disemvowel-tool:remove-vowels,restore-vowels
encryption-generator:encrypt-text find-and-replace-text:find-replace generate-list-numbers:number-list letter-case-converter:convert-case
line-combination-generator:line-combinations lists-comparison-tool:compare-lists merge-text-line-line:merge-lines number-each-line:number-lines
online-tally-counter:* permutation-generator:permutations random-line-picker:random-lines random-number-generator:random-numbers
random-string-generator:random-strings remove-duplicate-lines:remove-duplicate-lines remove-duplicate-words:remove-duplicate-words
remove-empty-lines:remove-empty-lines remove-extra-spaces:remove-extra-spaces remove-letter-accents:remove-accents
remove-lines-containing:remove-lines-containing remove-punctuation-tool:remove-punctuation reverse-text-generator:reverse-letters,reverse-words,reverse-word-letters,upside-down-text
rot13-caesar-cipher:rot13 sort-text-lines:sort-lines string-randomizer:shuffle-line-parts text-manipulation-notepad:** word-scramblerunscrambler:scramble-words,descramble-words"""
for site, m in (('tt', TT), ('tm', TM)):
    f = root + f'/build/sites/{site}.txt'
    if os.path.exists(f):  # every page that was looked at has a place
        pages = set(re.findall(r'^===== (\S+)', open(f).read(), re.M))
        assert pages == {x.split(':')[0] for x in m.split()}, pages ^ {x.split(':')[0] for x in m.split()}
out = ['# Tools', '', f'{len(tools)} tools and a tally counter. The names in `code` are for the command line.', '']
for c in order:
    out += [f'## {c}', '', '| Tool | | What it does |', '| --- | --- | --- |']
    out += [f'| {n} | `{i}` | {s.replace("|", chr(92) + "|")} |' for i, (k, n, s) in tools.items() if k == c] + ['']
def table(m):
    r = ['| On the site | In Textools |', '| --- | --- |']
    for x in m.split():
        a, b = x.split(':')
        t = 'Tally counter (Tools menu)' if b == '*' else 'the editor itself' if b == '**' else ', '.join(tools[i][1] for i in b.split(','))
        r.append(f'| {a} | {t} |')
    return r + ['']
out += ['## Coming from texttools.org', ''] + table(TT) + ['## Coming from textmechanic.com', ''] + table(TM)
out += ['Textools is an independent program and has nothing to do with either site.', '']
open(root + '/TOOLS.md', 'w').write('\n'.join(out))
print(len(tools), 'tools', len(TT.split()), '+', len(TM.split()), 'pages')
