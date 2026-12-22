use super::*;

fn world_file(id: Uuid, name: &str, world: &str, body: &str) -> String {
    let fields =
        format!("splat_id: {id}\nsplat_kind: world\nsplat_name: {name}\nsplat_world:\n{world}");
    splat::content::formats::fixture("World.md", &fields, body).unwrap()
}

#[test]
#[ignore]
#[allow(clippy::disallowed_methods, reason = "outside edits")]
fn measure_follow() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let campaign = Campaign::local(Uuid::new_v4(), "Test", root);
    let mut seed = 7u64;
    let mut next = |n: u64| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) % n
    };
    let vocab: Vec<String> = (0..4000)
        .map(|at| {
            let a = [
                "bar", "cor", "dun", "fel", "gor", "hal", "ist", "jor", "kel", "lor",
            ];
            format!(
                "{}{}{}{}",
                a[at % 10],
                a[at / 10 % 10],
                a[at / 100 % 10],
                a[at / 1000]
            )
        })
        .collect();
    let mut prose = |links: usize, words: usize| {
        let mut out = String::new();
        for at in 0..words {
            out.push_str(&vocab[next(4000) as usize]);
            out.push(if at % 12 == 11 { '\n' } else { ' ' });
            if links > 0 && at % (words / links).max(1) == 0 {
                out.push_str(&format!("[[Place {}]] ", next(20_000)));
            }
        }
        out
    };
    std::fs::create_dir_all(root.join("Places")).unwrap();
    std::fs::create_dir_all(root.join("Sessions")).unwrap();
    for at in 0..20_000 {
        let kind = ["location", "npc", "faction", "item"][at % 4];
        let text = world_file(
            Uuid::new_v4(),
            &format!("Place {at}"),
            &format!("  type: {kind}\n  in: '[[Place {}]]'\n", at / 20 * 4),
            &format!("{}\n\n## Log\n\n- {}\n", prose(3, 150), prose(1, 20)),
        );
        std::fs::write(root.join(format!("Places/Place {at}.md")), text).unwrap();
    }
    for at in 0..1_500 {
        std::fs::write(
            root.join(format!("Sessions/Session {at}.md")),
            format!("# Session {at}\n\n{}", prose(20, 1500)),
        )
        .unwrap();
    }
    let start = std::time::Instant::now();
    let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
    eprintln!(
        "items {} world {} load {:?}",
        index.items.len(),
        index.tables.world.len(),
        start.elapsed()
    );
    index.link_words();
    index.note_faults();
    let path = "Places/Place 77.md";
    let file = root.join(path);
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(
        &file,
        text.replace("## Log", "One more line near [[Place 5]].\n\n## Log"),
    )
    .unwrap();
    let paths = BTreeSet::from([path.to_owned()]);
    let start = std::time::Instant::now();
    let edited = index.followed(&paths).unwrap();
    eprintln!(
        "edit in place {} {:?}",
        edited.change.is_some(),
        start.elapsed()
    );
    std::fs::write(
        root.join("Places/Zorava.md"),
        world_file(
            Uuid::new_v4(),
            "Zorava",
            "  type: npc\n",
            "Hello [[Place 5]].\n",
        ),
    )
    .unwrap();
    let paths = BTreeSet::from(["Places/Zorava.md".to_owned()]);
    let start = std::time::Instant::now();
    let made = edited.followed(&paths).unwrap();
    eprintln!(
        "create in place {} {:?}",
        made.change.is_none(),
        start.elapsed()
    );
    std::fs::rename(&file, root.join("Places/Renamed.md")).unwrap();
    let paths = BTreeSet::from([path.to_owned(), "Places/Renamed.md".to_owned()]);
    let start = std::time::Instant::now();
    let made = made.followed(&paths).unwrap();
    eprintln!(
        "rename in place {} {:?}",
        made.change.is_none(),
        start.elapsed()
    );
}
