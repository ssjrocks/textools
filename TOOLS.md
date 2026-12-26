# Tools

74 tools and a tally counter. The names in `code` are for the command line.

## Lines and lists

| Tool | | What it does |
| --- | --- | --- |
| Sort lines | `sort-lines` | Sort alphabetically, naturally, by number or by length, or shuffle. |
| Reverse list | `reverse-list` | Turn the list upside down: the last line comes first. |
| Remove duplicate lines | `remove-duplicate-lines` | Keep the first of each identical line. The order stays the same. |
| Remove empty lines | `remove-empty-lines` | Delete lines with nothing in them. |
| Remove lines containing | `remove-lines-containing` | Delete or keep the lines that contain certain words. |
| Add prefix and suffix | `add-prefix-suffix` | Put text at the start and end of every line. |
| Number lines | `number-lines` | Number each line with digits, letters or roman numerals. |
| Pick random lines | `random-lines` | Draw lines at random, each at most once. |

## Clean up

| Tool | | What it does |
| --- | --- | --- |
| Remove extra spaces | `remove-extra-spaces` | Trim lines and squeeze runs of spaces. |
| Add spaces | `add-spaces` | Insert spaces after a number of characters, after certain text or after each line. |
| Remove letter accents | `remove-accents` | é becomes e, ñ becomes n, ø becomes o. |
| Remove unwanted characters | `remove-characters` | Delete any characters you choose, or whole kinds of them. |
| Remove punctuation | `remove-punctuation` | Delete commas, periods, quotes and other marks. |
| Disemvowel | `remove-vowels` | Remove the vowels, or any other letters. |
| Re-emvowel | `restore-vowels` | Guess the full words from words without vowels. |
| Remove emojis | `remove-emojis` | Take out emojis, symbols or everything beyond plain ASCII. |
| Strip HTML tags | `strip-html` | Keep only the text of a web page or snippet. |
| Add commas to numbers | `add-commas` | 1234567 becomes 1,234,567. |
| Smart and straight quotes | `smart-quotes` | Turn curly quotes into straight ones or the other way round. |
| Tabs to spaces | `tabs-to-spaces` | Replace tabs with a fixed number of spaces. |
| Spaces to tabs | `spaces-to-tabs` | Replace runs of spaces with tabs. |
| Convert line endings | `line-endings` | Switch between Unix, Windows and old Mac line endings. |

## Words and letters

| Tool | | What it does |
| --- | --- | --- |
| Find and replace | `find-replace` | Replace text everywhere, plain or with regular expressions. |
| Change letter case | `convert-case` | Upper case, lower case, titles, sentences, snake_case and more. |
| Reverse letters | `reverse-letters` | Write the text backwards, whole or line by line. |
| Reverse words | `reverse-words` | Put the words in the opposite order. |
| Reverse the letters of each word | `reverse-word-letters` | Spell every word backwards and keep the word order. |
| Remove duplicate words | `remove-duplicate-words` | Keep only the first of each repeated word. |
| Scramble words | `scramble-words` | Mix up the letters inside each word. |
| Descramble words | `descramble-words` | Turn scrambled letters back into common English words. |
| Randomize strings | `shuffle-line-parts` | Shuffle the letters or the parts of each line. |
| Count words and characters | `count-text` | Words, characters, sentences, paragraphs, lines and your own search. |
| Word frequency | `word-frequency` | List every different word with how often it occurs. |

## Columns and lists

| Tool | | What it does |
| --- | --- | --- |
| Merge texts line by line | `merge-lines` | Put line 1 of every text side by side, then line 2, and so on. |
| Split text | `split-text` | Split lines into columns, or put every part on its own line. |
| Extract a column | `extract-column` | Keep one column of a table and drop the rest. |
| Swap columns | `swap-columns` | Exchange two columns of a table. |
| Repeat text | `repeat-text` | Write the text many times, side by side and in rows. |
| Compare lists | `compare-lists` | Find what lists have in common and what is only in one of them. |
| Compare texts | `compare-texts` | See what was added, removed or changed between two texts. |
| Combinations | `combinations` | Every way to pick a number of items from a list. |
| Permutations | `permutations` | Every order the lines can be put in. |
| Combine lists | `line-combinations` | Every line of one list with every line of the others. |

## Layout

| Tool | | What it does |
| --- | --- | --- |
| Add line breaks | `add-line-breaks` | Break lines at certain text or after a number of characters, or double the spacing. |
| Remove line breaks | `remove-line-breaks` | Join lines, with or without something in between. |
| Wrap text | `word-wrap` | Break long lines at a width, in one or more columns. |
| Justify text | `justify-text` | Wrap text and stretch the lines so both edges are straight. |
| Center text | `center-text` | Center each line within a width. |
| Pad text | `pad-text` | Fill lines up to a width on the left or right. |

## Letter styles

| Tool | | What it does |
| --- | --- | --- |
| Bold text | `bold-text` | 𝗕𝗼𝗹𝗱 letters that work anywhere text does. |
| Italic text | `italic-text` | 𝘐𝘵𝘢𝘭𝘪𝘤 letters that work anywhere text does. |
| Cursive text | `cursive-text` | 𝒞𝓊𝓇𝓈𝒾𝓋ℯ handwriting letters. |
| Old English text | `old-english-text` | 𝔒𝔩𝔡 𝔈𝔫𝔤𝔩𝔦𝔰𝔥 blackletter letters. |
| Upside down text | `upside-down-text` | Turn text ɯop ǝpᴉsdn, and back again. |
| Normalize Unicode text | `normalize-unicode` | Turn bold, cursive, circled and other fancy letters back into plain ones. |
| ROT13 and Caesar cipher | `rot13` | Shift every letter along the alphabet. |

## Convert

| Tool | | What it does |
| --- | --- | --- |
| HTML encode and decode | `html-encode` | Turn symbols into HTML entities such as &copy;, and back. |
| HTML escape and unescape | `html-escape` | Escape only & < > so code can be shown on a web page, and back. |
| URL encode and decode | `url-encode` | Turn special characters into %20 and the like, and back. |
| Unicode character codes | `character-codes` | Write characters as codes for HTML, C++ or UTF-16, and back. |
| Binary code translator | `binary-code` | Turn text into ones and zeros, and back. |
| Encrypt and decrypt | `encrypt-text` | Protect text with a password. |
| Convert timestamps | `convert-timestamps` | Unix timestamps to dates and back, one on each line. |

## Find and extract

| Tool | | What it does |
| --- | --- | --- |
| Extract email addresses | `extract-emails` | List every email address in a text or web page. |
| Extract web addresses | `extract-urls` | List every link in a text or web page. |

## Generate

| Tool | | What it does |
| --- | --- | --- |
| Number list | `number-list` | Count from one number to another. |
| Random numbers | `random-numbers` | Random whole numbers from a range. |
| Random strings | `random-strings` | Strings of random characters, or of your own pieces. |
| Random words | `random-words` | Common English words picked at random. |
| Strong passwords | `password` | Random passwords with every kind of character. |
| Pronounceable passwords | `pronounceable-password` | Passwords that can be said out loud and remembered. |
| Filler text | `filler-text` | Lorem ipsum for layouts and tests. |
| Random email addresses | `random-emails` | Made-up addresses for tests and examples. |
| Usernames | `usernames` | Ideas for usernames. |

## Coming from texttools.org

| On the site | In Textools |
| --- | --- |
| add-commas-to-numbers | Add commas to numbers |
| add-line-breaks | Add line breaks |
| add-line-numbers | Number lines |
| add-prefix-suffix | Add prefix and suffix |
| bold-text-generator | Bold text |
| center-text | Center text |
| concatenate-text | Merge texts line by line |
| convert-case | Change letter case |
| cursive-text-generator | Cursive text |
| difference-checker | Compare texts |
| email-extractor | Extract email addresses |
| extract-column | Extract a column |
| filler-text | Filler text |
| find-and-replace | Find and replace |
| html-encode-decode | HTML encode and decode |
| html-escape-unescape | HTML escape and unescape |
| italic-text-generator | Italic text |
| justify-text | Justify text |
| normalize-unicode-text | Normalize Unicode text |
| old-english-text-generator | Old English text |
| pad-text | Pad text |
| password-generator | Strong passwords |
| pronounceable-password-generator | Pronounceable passwords |
| random-email-generator | Random email addresses |
| random-number-generator | Random numbers |
| random-string-generator | Random strings |
| random-word-generator | Random words |
| remove-duplicate-lines | Remove duplicate lines |
| remove-emojis | Remove emojis |
| remove-empty-lines | Remove empty lines |
| remove-extra-spaces | Remove extra spaces |
| remove-letter-accents | Remove letter accents |
| remove-line-breaks | Remove line breaks |
| remove-lines-containing | Remove lines containing |
| remove-unwanted-characters | Remove unwanted characters |
| replace-smart-straight-quotes | Smart and straight quotes |
| reverse-letters | Reverse letters |
| reverse-list | Reverse list |
| reverse-words | Reverse words |
| sort-text | Sort lines |
| spaces-to-tabs | Spaces to tabs |
| split-text | Split text |
| strip-html-tags | Strip HTML tags |
| swap-columns | Swap columns |
| tabs-to-spaces | Tabs to spaces |
| unique-username-generator | Usernames |
| upside-down-text | Upside down text |
| url-encode-decode | URL encode and decode |
| url-extractor | Extract web addresses |
| word-count | Count words and characters |
| word-wrap | Wrap text |

## Coming from textmechanic.com

| On the site | In Textools |
| --- | --- |
| add-prefixsuffix-into-line | Add prefix and suffix |
| addremove-line-breaks | Add line breaks, Remove line breaks |
| add-repeats-tool | Repeat text |
| ascii-unicode-converter | Unicode character codes |
| binary-code-translator | Binary code translator |
| combination-generator | Combinations |
| convert-timestamp-unix-tool | Convert timestamps |
| count-characters-words-lines | Count words and characters |
| delimited-column-extractor | Extract a column |
| disemvowel-tool | Disemvowel, Re-emvowel |
| encryption-generator | Encrypt and decrypt |
| find-and-replace-text | Find and replace |
| generate-list-numbers | Number list |
| letter-case-converter | Change letter case |
| line-combination-generator | Combine lists |
| lists-comparison-tool | Compare lists |
| merge-text-line-line | Merge texts line by line |
| number-each-line | Number lines |
| online-tally-counter | Tally counter (Tools menu) |
| permutation-generator | Permutations |
| random-line-picker | Pick random lines |
| random-number-generator | Random numbers |
| random-string-generator | Random strings |
| remove-duplicate-lines | Remove duplicate lines |
| remove-duplicate-words | Remove duplicate words |
| remove-empty-lines | Remove empty lines |
| remove-extra-spaces | Remove extra spaces |
| remove-letter-accents | Remove letter accents |
| remove-lines-containing | Remove lines containing |
| remove-punctuation-tool | Remove punctuation |
| reverse-text-generator | Reverse letters, Reverse words, Reverse the letters of each word, Upside down text |
| rot13-caesar-cipher | ROT13 and Caesar cipher |
| sort-text-lines | Sort lines |
| string-randomizer | Randomize strings |
| text-manipulation-notepad | the editor itself |
| word-scramblerunscrambler | Scramble words, Descramble words |

Textools is an independent program and has nothing to do with either site.
