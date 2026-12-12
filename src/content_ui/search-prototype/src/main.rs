//! Throwaway probe for #1156. Can SQLite and a typo dictionary replace the body index?
//! Feed each backend identical lowercase prose, outside the timed part. Return every
//! matching (document, tier), ordered by tier then document, without a UI or top-k limit.
mod sqlite;
use splat_content_ui::{
    content,
    library::presentation,
    matching::{Rank, TextWords, Typed, WordIndex},
};
use sqlite::{Index, Literal};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    sync::atomic::{AtomicIsize, Ordering::Relaxed},
    time::Instant,
};

type Hits = Vec<(u32, u8)>;
const QUERIES: &[&str] = &[
    "g",
    "gr",
    "grapple",
    "rappl",
    "grappld",
    "grpaple",
    "grappled",
    "ink cloud",
    "cloud ink",
    "fire damage",
    "damage fire",
    "hit roll",
    "hit ro",
    "the",
    "healing potion",
    "potion of healing",
    "potoin of healng",
    "underwaetr",
    "restrianad",
    "nonexistentzz",
    "é",
    "東京",
    "\"",
    "-",
    "%_",
    "[[",
    "a",
    "the in",
    "*",
    "a a",
    "a of the",
    "café",
    "façade",
    "résmué",
    "x-ray",
    "o’brien",
    "frost🐉",
    "or",
    "1d6+2",
    "x\"y",
    "e\u{301}",
    "0",
    "∩",
    "wlof",
];
const FIXTURE: &str =
    "café 東京 résumé façade 日本語 x-ray o’brien frost🐉 1d6+2 x\"y e\u{301} ∩ [[%_ wolf";
const NEW: &str = "paramnesia manticore zephyrxyz";
const MUTATIONS: &[&str] = &[
    "paramnesia",
    "zephyr manticore",
    "paramneisa",
    "zephyrxyz",
    "zephyryxz",
    "manticore",
    "grapple",
    "café",
];

struct Bytes;
static HEAP: AtomicIsize = AtomicIsize::new(0);
#[global_allocator]
static ALLOC: Bytes = Bytes;
// Track requested heap bytes. SQLite allocates outside Rust.
unsafe impl GlobalAlloc for Bytes {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(l) };
        if !p.is_null() {
            HEAP.fetch_add(l.size() as isize, Relaxed);
        }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        HEAP.fetch_sub(l.size() as isize, Relaxed);
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        let out = unsafe { System.realloc(p, l, n) };
        if !out.is_null() {
            HEAP.fetch_add(n as isize - l.size() as isize, Relaxed);
        }
        out
    }
}
fn heap() -> isize {
    HEAP.load(Relaxed) + unsafe { rusqlite::ffi::sqlite3_memory_used() } as isize
}

fn corpus(n: usize) -> Vec<String> {
    let entries = content::definitions::entries().unwrap();
    let prose: Vec<_> = entries
        .iter()
        .filter(|e| !matches!(e.kind.as_str(), "package" | "campaign" | "reference"))
        .map(|e| {
            let body = content::stat_blocks::reading_body(e, &e.body);
            presentation::reading_sections(&body, &e.name)
                .into_iter()
                .filter(|s| !content::has_data_marker(s.body))
                .map(|s| presentation::overview_markdown(s.body))
                .collect::<Vec<_>>()
                .join("\n")
                .to_lowercase()
        })
        .collect();
    println!("source_entries={}", prose.len());
    (0..n)
        .map(|i| {
            // Permute the numbers so new words don't all have the same long prefix.
            let mut x = (i as u64 * 2654435761) % 26u64.pow(8);
            let tag: String = (0..8)
                .map(|_| {
                    let c = (x % 26) as u8;
                    x /= 26;
                    (b'a' + c) as char
                })
                .collect();
            let sample = if i == 0 {
                FIXTURE
            } else {
                &prose[i % prose.len()]
            };
            format!("{sample}\n{tag}")
        })
        .collect()
}

struct Memory {
    texts: Vec<TextWords>,
    index: WordIndex,
}
impl Memory {
    fn new(docs: &[String]) -> Self {
        let texts: Vec<_> = docs.iter().cloned().map(TextWords::new).collect();
        let index = WordIndex::new(texts.len(), |i, add| add(texts[i].as_str()));
        Self { texts, index }
    }
    fn change(&mut self, id: usize, body: &str) {
        let old = std::mem::replace(&mut self.texts[id], TextWords::new(body.to_owned()));
        self.index.apply(id, |add| add(&old), |add| add(body));
    }
    fn search(&self, q: &str) -> Hits {
        let typed = Typed::new(q);
        let mut hits: Hits = self
            .index
            .candidates(&typed)
            .into_iter()
            .filter_map(|id| {
                let r = typed.with_text(None, &self.texts[id], 7)?;
                let tier = if r.typo {
                    3
                } else if r == Rank::typed(7) {
                    0
                } else if r == Rank::typed(8) {
                    1
                } else {
                    assert_eq!(r, Rank::typed(9));
                    2
                };
                Some((id as u32, tier))
            })
            .collect();
        hits.sort_unstable_by_key(|&(id, tier)| (tier, id));
        hits
    }
}

fn timed<T>(f: impl FnOnce() -> T) -> (T, f64) {
    let t = Instant::now();
    let v = f();
    (v, t.elapsed().as_secs_f64() * 1000.)
}

fn compare(name: &str, q: &str, got: &Hits, want: &Hits) {
    if want != got {
        let at = want
            .iter()
            .zip(got)
            .position(|(a, b)| a != b)
            .unwrap_or(want.len().min(got.len()));
        panic!(
            "{name} {q:?} difference at {at}, expected {:?} of {}, got {:?} of {}",
            want.get(at),
            want.len(),
            got.get(at),
            got.len()
        );
    }
}

fn measure(
    name: &str,
    rounds: usize,
    search: impl Fn(&str) -> Hits,
    reference: Option<&[Hits]>,
) -> Vec<Hits> {
    let expected: Vec<_> = QUERIES.iter().map(|q| search(q)).collect();
    if let Some(reference) = reference {
        for (i, q) in QUERIES.iter().enumerate() {
            compare(name, q, &expected[i], &reference[i]);
        }
    }
    let mut times = vec![vec![]; QUERIES.len()];
    for round in 0..rounds {
        for step in 0..QUERIES.len() {
            let i = (step + round * 7) % QUERIES.len();
            let (hits, ms) = timed(|| search(QUERIES[i]));
            compare(name, QUERIES[i], &hits, &expected[i]);
            times[i].push(ms);
        }
    }
    for (i, t) in times.iter_mut().enumerate() {
        t.sort_by(f64::total_cmp);
        println!(
            "query {name} {:?} {} {:.3} {:.3}",
            QUERIES[i],
            expected[i].len(),
            t[rounds / 2],
            t[rounds - 1]
        );
    }
    expected
}

fn main() -> rusqlite::Result<()> {
    let args: Vec<_> = std::env::args().collect();
    let n = args.get(1).map_or(100_000, |s| s.parse().unwrap());
    let rounds = args.get(2).map_or(5, |s| s.parse().unwrap());
    assert!(n >= 2065 && rounds > 0);
    let docs = corpus(n);
    println!(
        "arch={} os={}",
        std::env::consts::ARCH,
        std::env::consts::OS
    );
    println!(
        "n={n} rounds={rounds} sqlite={} body_bytes={}",
        rusqlite::version(),
        docs.iter().map(String::len).sum::<usize>()
    );
    let typical = docs
        .iter()
        .position(|s| (600..=650).contains(&s.len()))
        .unwrap();
    let updated = format!("{} {NEW}", docs[typical]);
    println!(
        "edit_doc_bytes={} replacement_bytes={}",
        docs[typical].len(),
        updated.len()
    );
    let start = heap();
    let (mut memory, ms) = timed(|| Memory::new(&docs));
    println!("Memory build_ms={ms:.1} heap_bytes={}", heap() - start);
    println!("query format: backend, query, hits, median_ms, worst_ms");
    let expected = measure("Memory", rounds, |q| memory.search(q), None);
    assert!(!expected[2].is_empty() && expected[4].iter().any(|h| h.1 == 3));
    assert!(expected[7].iter().any(|h| h.1 == 0));
    assert!(expected[8].iter().any(|h| h.1 == 1));
    assert!(expected[12].iter().any(|h| h.1 == 2));
    let mut changes = Vec::new();
    let mut edits = vec![];
    for step in 0..22 {
        let (_, ms) = timed(|| {
            memory.change(
                typical,
                if step % 2 == 0 {
                    &updated
                } else {
                    &docs[typical]
                },
            )
        });
        edits.push(ms);
    }
    edits.sort_by(f64::total_cmp);
    println!("Memory edit_ms={:.3} worst_ms={:.3}", edits[11], edits[21]);
    for body in [NEW, "", &docs[0]] {
        memory.change(0, body);
        changes.push(
            MUTATIONS
                .iter()
                .map(|q| memory.search(q))
                .collect::<Vec<_>>(),
        );
    }
    assert!(changes[0][2].contains(&(0, 3)));
    assert!(!changes[1][2].iter().any(|h| h.0 == 0));
    drop(memory);
    let modes = [Literal::Characters, Literal::Trigrams, Literal::Prefix];
    for arg in args.iter().skip(3) {
        assert!(
            modes.iter().any(|m| format!("{m:?}") == *arg),
            "unknown backend {arg}"
        );
    }
    for mode in modes {
        let name = format!("{mode:?}");
        if args.len() > 3 && !args[3..].contains(&name) {
            continue;
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("PROTOTYPE-wipe-me.sqlite");
        let (built, ms) = timed(|| Index::create(&path, mode, &docs));
        built?;
        let disk = path.metadata().unwrap().len();
        let start = heap();
        let (db, open) = timed(|| Index::open(&path, mode));
        let mut db = db?;
        let (first, first_ms) = timed(|| db.search("grapple"));
        compare(&name, "grapple", &first?, &expected[2]);
        println!(
            "{name} build_ms={ms:.1} disk_bytes={disk} vocabulary={} open_ms={open:.2} first_ms={first_ms:.3} heap_bytes={}",
            db.vocabulary(),
            heap() - start
        );
        drop(measure(
            &name,
            rounds,
            |q| db.search(q).unwrap(),
            Some(&expected),
        ));
        println!("{name} warm_heap_bytes={}", heap() - start);
        let mut edits = vec![];
        for step in 0..22 {
            let (result, ms) = timed(|| {
                db.change(
                    typical as u32,
                    Some(if step % 2 == 0 {
                        &updated
                    } else {
                        &docs[typical]
                    }),
                )
            });
            result?;
            edits.push(ms);
        }
        edits.sort_by(f64::total_cmp);
        println!("{name} edit_ms={:.3} worst_ms={:.3}", edits[11], edits[21]);
        for (i, body) in [Some(NEW), None, Some(docs[0].as_str())]
            .into_iter()
            .enumerate()
        {
            db.change(0, body)?;
            for reopen in [false, true] {
                if reopen {
                    drop(db);
                    db = Index::open(&path, mode)?;
                }
                for (j, q) in MUTATIONS.iter().enumerate() {
                    compare(&name, q, &db.search(q)?, &changes[i][j]);
                }
            }
        }
        println!(
            "{name} parity OK across {} queries and edit, delete, reinsert before and after reopen",
            QUERIES.len()
        );
    }
    Ok(())
}
