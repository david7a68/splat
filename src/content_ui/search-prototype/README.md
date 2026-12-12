# Can SQLite handle Splat’s body search and keep its typo rules?

Throwaway prototype for [#1156](https://github.com/david7a68/splat/issues/1156), based on
`81f500e6f`. Open [the results](results.html) and choose a query. Expand **Full benchmark
output** to see the measurements.

**Use FTS5 trigrams with short word prefixes for the next integration experiment.**
It returned the same ordered body matches as Splat in this sample. It was faster on 40 of 44
queries. The four slower cases each cost less than 0.01 ms extra. The main cost is the first
build. Build in the background, then reuse the index across launches and campaigns.

## Repeat the measurement

Run this from the Splat root. This crate has its own workspace and lockfile. It uses a disposable
database under the system temporary directory and reads only built-in entries.

```sh
~/.claude/skills/offload/offload.sh run -- devenv shell -- cargo run --locked --release \
  --manifest-path src/content_ui/search-prototype/Cargo.toml \
  --target-dir target/search-prototype -- 100000 7
```

The arguments are the document count (at least 2,065) and warm repetitions per query. Use an odd
repeat count. To run only one SQLite variant, append `Characters`, `Trigrams` or `Prefix`.
The in-memory reference always runs. The HTML captures one run and does not update on its own.

## Measured costs

One release run on dd-dev, Linux x86-64, bundled SQLite 3.50.2. MB are decimal. Query time
is the median of the 44 per-query medians. Each query had one warm-up and seven timed runs
in rotating order. Edits alternated a 607-byte note and its 638-byte replacement 22 times.
The edit column gives the upper middle observation. Build and reopen each ran once per variant.

| Body search | Heap MB | Disk MB | Build s | Reopen ms | Query ms | Edit ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Splat WordIndex and TextWords | 218.2 | — | 1.63 | rebuild | 6.80 | 0.035 |
| FTS5 character positions | 10.1 | 96.7 | 4.14 | 136 | 45.23 | 0.110 |
| FTS5 trigrams | 10.1 | 210.3 | 16.47 | 139 | 1.24 | 0.296 |
| FTS5 trigrams and prefixes | 10.1 | 218.2 | 19.74 | 138 | 1.16 | 0.331 |

The extra prefix indexes help when a short word is part of a longer query. For example,
`o’brien` splits into `o` and `brien`. Prefixes cut the median from 25.42 to 0.51 ms.
For `a a`, the median dropped from 34.20 to 11.26 ms. Even with prefixes, `a of the`
returned 83,174 matches and took 18.43 ms. Keep searches off the UI thread.

- The baseline applies Splat’s existing [body ranking](../../../crates/content/src/matching.rs)
  and word index to all entries. Today neither page searches creature prose. These are costs
  of adding that capability. They do not measure the current app’s memory use.
- The sample cycles through prose from 2,065 built-in entries, substitutes a Unicode and
  punctuation fixture for row zero, and adds a distinct eight-letter word to each row.
  It has 63,797,043 UTF-8 bytes and 107,071 distinct words. Repeated prose makes the
  distribution artificial. It also compresses well. Skipping sections with data markers
  approximates reader prose and can omit text in mixed sections.
- Heap counts live bytes requested from Rust’s system allocator and SQLite’s own memory
  counter. It excludes the common input, saved reference answers, OS file cache, allocator
  overhead and transient build peaks. The prototype counts allocations during timing.
  SQLite uses an 8 MiB page cache target with memory mapping disabled. Disk is the database
  size after optimization and close. Temporary files and the write-ahead log can add peak space.
- Reopen rebuilds the compact spelling dictionary with a warm OS file cache. It excludes
  Markdown parsing and validation. Queries return every matching document and rank, with
  document number as the tie-breaker. Name ranking, filters, snippets, file discovery and
  drawing are outside the measurement.

## Who owns the search logic?

[SQLite](src/sqlite.rs) keeps two contentless FTS5 tables. One handles exact words, prefixes
and intersections. The other finds literal substrings, including spaces and punctuation.
The native trigram tokenizer needs three characters. The word table also stores single
characters and pairs for shorter searches. The smaller character variant uses one token
per character and does expensive position checks for longer phrases.

The `fst` and `levenshtein_automata` crates find alternate spellings in the vocabulary.
SQLite searches for those spellings with OR. Splat still chooses the thresholds, skips filler
words, and ranks literal text, whole words, prefixes and typo matches in that order. In an
integration, expose those policies from `Typed` to avoid a second definition.

Tokei counted 210 Rust code lines in the SQLite adapter for all three variants. The existing
[word index](../../../crates/content/src/matching/index.rs) and
[sorted blocks](../../../crates/content/src/matching/blocks.rs) have 420 and 100 code
lines before their test modules, including instrumentation. Their interfaces are broader.
**No production lines were removed.** Sessions, Timeline, package selection, loot and name
pickers still use the in-memory machinery. A smaller first target for deletion is the custom
typo walk and edit bands if the same dictionary can serve those callers. Account for cache
ownership and synchronization before claiming a net reduction.

## Verification and limits

[The harness](src/main.rs) compared every document number and rank against Splat for 44
queries, including transpositions, two edits, punctuation and Unicode. It checked eight
queries after each replacement, deletion and reinsertion, both immediately and after
reopening each database. Disabling adjacent swaps broke `grpaple`. Dropping new spellings
from the live dictionary broke `paramneisa` after an edit. Both faults were removed.
The final run passed, as did formatting and release Clippy with warnings denied.

This prototype only tests the search engine. It uses fixed row numbers and one writer.
New spellings accumulate in a set that each typo search checks until reopen. Measure long
edit sessions and bound that cost before shipping. Test real packages and cold storage,
including the effect of large imports on database size and query times.

For integration, use Splat’s per-user cache directory outside the campaign and package
folders. Share one index per source folder, identify files by root and relative path,
and validate file changes before reusing cached results. Keep Markdown authoritative.
Rebuild missing, incompatible or corrupt caches. Give Library and Lookup the same entry
search while keeping each page’s scope and filters. A cache does not by itself fix the
full reloads in [#1060](https://github.com/david7a68/splat/issues/1060).
