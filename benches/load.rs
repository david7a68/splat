//! Run with `cargo bench -p splat --bench load`. Set `SPLAT_BENCH_SETTINGS` to a settings file
//! and `SPLAT_BENCH_PHASE` to a phase to measure a campaign instead of the two fixtures.
//! Phases:
//! - `app` (default): every page loader at once, as opening a campaign starts them.
//! - `builtin`: the embedded SRD and definitions.
//! - `read`: one read of each package and campaign folder.
//! - `library`, `packages`: one page's loader.
//! - `library-ui`: first visit, reload, then reload with Lookup arriving late.
//!   Times page state and the first 24 rows, without GPUI layout or paint.
//!
//! Add `+warm` to load built-in content first, as a running app already has. Add `+read`
//! to read every folder first, as when a page loads again. To count work on a busy
//! computer, run the benchmark under `perf stat -e instructions:u` with
//! `RAYON_NUM_THREADS=1`, so idle worker threads add nothing.
use splat_campaign_packages::campaign_content;
use splat_content_ui::{campaigns, content_workspace, lookup, persistence, requests};
use splat_design::state_context;
use splat_encounters_ui::encounters;
use splat_library_page::library::{self, presentation::Section};
use std::time::Instant;
use std::{fs, path::Path};

fn time<T>(label: &str, run: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let value = run();
    eprintln!("{label}: {:?}", start.elapsed());
    value
}

fn main() {
    // Cargo also starts custom benchmarks for test --all-targets.
    if !std::env::args().any(|arg| arg == "--bench") {
        return;
    }
    if let Some(path) = std::env::var_os("SPLAT_BENCH_SETTINGS") {
        campaign(Path::new(&path));
        return;
    }
    // Measure the cold load before making the editable copy.
    library_load(None, 2065);
    let temp = tempfile::tempdir().unwrap();
    let module =
        library::create_module(&temp.path().join("package"), "User package", "user").unwrap();
    copy_notes(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("builtin/dnd2024-definitions")
            .as_path(),
        &module.path,
    );
    library_load(Some(&module), 2066);
}

#[allow(
    clippy::disallowed_methods,
    reason = "copy the benchmark fixture into a new temporary folder"
)]
fn copy_notes(source: &Path, destination: &Path) {
    fs::create_dir_all(destination).unwrap();
    for item in fs::read_dir(source).unwrap() {
        let path = item.unwrap().path();
        let target = destination.join(path.file_name().unwrap());
        if path.is_dir() {
            copy_notes(&path, &target);
        } else if path.extension().is_some_and(|ext| ext == "md") {
            fs::copy(path, target).unwrap();
        }
    }
}

fn library_load(module: Option<&persistence::Module>, expected: usize) {
    let label = if module.is_some() {
        "User package"
    } else {
        "SRD"
    };
    for run in 0..3 {
        let start = Instant::now();
        let loaded = library::load(module).unwrap();
        let load = start.elapsed();
        assert_eq!(loaded.notes.len(), expected);
        if module.is_some() {
            assert!(loaded.notes.iter().all(|note| note.entry.is_some()));
        }
        let _ = loaded.subtitles();
        let _ = loaded.count(Section::All);
        let elapsed = start.elapsed();
        eprintln!("{label} run {run}: load={load:?}, ready={elapsed:?}");
        assert!(
            elapsed.as_secs_f64() < 1.0,
            "{label} library must load in <1s"
        );
    }
}

fn campaign(path: &Path) {
    let data = persistence::Store::at(path.to_owned()).load().unwrap();
    let campaign = data
        .campaigns
        .iter()
        .find(|c| Some(c.id) == data.active_campaign_id)
        .or(data.campaigns.first())
        .cloned()
        .expect("The settings name a campaign");
    let campaign = content_workspace::CampaignDocument::load(&campaign)
        .unwrap()
        .campaign;
    let modules = data.modules.clone();
    let phase = std::env::var("SPLAT_BENCH_PHASE").unwrap_or_else(|_| "app".into());
    let mut parts = phase.split('+');
    let phase = parts.next().unwrap_or_default();
    let options: Vec<_> = parts.collect();
    let roots: Vec<_> = modules
        .iter()
        .map(|m| &m.path)
        .chain([&campaign.path])
        .collect();
    if phase == "builtin" || options.contains(&"warm") {
        time("builtin", || {
            splat::content::builtin::entries();
            splat::content::definitions::entries().unwrap();
        });
    }
    if options.contains(&"read") {
        for root in &roots {
            splat::content::read_directory(root).unwrap();
        }
    }
    let (modules, campaign) = (&modules, &campaign);
    match phase {
        "builtin" => {}
        "read" => {
            for root in &roots {
                time("read", || splat::content::read_directory(root).unwrap());
            }
        }
        "library" => {
            time("library", || library::load_all(modules, Some(campaign))).unwrap();
        }
        "library-ui" => {
            // Accepting a renamed package can update its name in settings.
            let temp = tempfile::tempdir().unwrap();
            let settings = temp.path().join("settings.json");
            let mut store = persistence::Store::at(settings.clone());
            store.load().unwrap();
            store.save(&data).unwrap();
            let mut campaigns = campaigns::Campaigns::at(settings);
            let ctx = state_context::StateContext::new();
            let index = std::sync::Arc::new(
                time("lookup", || {
                    lookup::ContentIndex::load(modules, Some(campaign))
                })
                .unwrap(),
            );
            let mut library = library::Library::default();
            for late in [false, false, true] {
                ctx.put(requests::LINK_INDEX, (!late).then(|| index.clone()));
                time("start", || {
                    library.refresh_destination(&campaign.path, &ctx, &campaigns);
                    library.begin(&ctx, &mut campaigns);
                });
                time("worker", || library.wait_for_load());
                time("accept", || library.begin(&ctx, &mut campaigns));
                if late {
                    time("before lookup", || library.header(&campaigns, None, true));
                    ctx.set(requests::LINK_INDEX, index.clone());
                }
                time("header", || library.header(&campaigns, Some(&index), true));
                let list = time("list", || {
                    library.list_view(&campaigns, Some(&index), false, 1060.0)
                })
                .unwrap();
                time("rows", || {
                    for i in 0..list.rows.min(24) {
                        std::hint::black_box(library.entry_row(i, Some(&index))).unwrap();
                    }
                });
                time("next frame", || library.begin(&ctx, &mut campaigns));
                assert!(
                    !library.loading(),
                    "opening after a refresh loaded the Library twice"
                );
            }
        }
        "packages" => {
            time("packages", || {
                campaign_content::load_snapshot(campaign, modules)
            })
            .1
            .unwrap();
        }
        "app" => time("app", || {
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    time("  library", || library::load_all(modules, Some(campaign))).unwrap();
                });
                scope.spawn(|| {
                    time("  packages", || {
                        campaign_content::load_snapshot(campaign, modules)
                    })
                    .1
                    .unwrap();
                });
                scope.spawn(|| {
                    time("  lookup", || {
                        lookup::ContentIndex::load(modules, Some(campaign))
                    })
                    .unwrap();
                });
                scope.spawn(|| {
                    time("  encounters", || {
                        encounters::load_for_bench(campaign, modules)
                    })
                    .unwrap();
                });
                scope.spawn(|| {
                    time("  package check", || {
                        content_workspace::destinations(&campaign.path, modules)
                    });
                });
            });
        }),
        other => panic!("Unknown phase {other}"),
    }
}
