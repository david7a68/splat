//! Export each creature as Splat reads it for `scripts/check_creatures.py`.
use serde_json::json;
use splat_content_ui::{
    file_batch,
    library::{
        local_module,
        spells::{caster, groups, line, ordered_actions, references},
        view::Links,
    },
    lookup::{ContentIndex, Folder, Origin, entry_origin},
    rolls::{Chip, tile_words},
};
use std::{
    env, fs,
    path::{Path, PathBuf},
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args_os().skip(1);
    let out = PathBuf::from(
        args.next()
            .ok_or("Usage: dump-creatures OUTPUT [PACKAGE ...]")?,
    );
    let modules = args
        .map(|path| local_module(Path::new(&path)))
        .collect::<Result<Vec<_>, _>>()?;
    let index = ContentIndex::load(&modules, None)?;
    fs::create_dir_all(&out)?;
    if fs::read_dir(&out)?.next().is_some() {
        return Err("Choose an empty output folder.".into());
    }
    let tile = |chip: &Chip| {
        let (numbers, facts) = tile_words(chip);
        json!({ "label": chip.label, "numbers": numbers, "facts": facts })
    };
    let mut written = 0;
    // The --owner filter takes the package name, without a display-only folder.
    let names: std::collections::HashMap<_, _> =
        modules.iter().map(|m| (m.id, m.name.as_str())).collect();
    for (at, item) in index
        .items
        .iter()
        .enumerate()
        .filter(|(_, item)| item.entry.kind == "creature")
    {
        let entry = &item.entry;
        let owner = match index.folder_of(at) {
            Folder::Package(id) => names.get(&id).copied(),
            Folder::Builtin => modules.first().map(|m| m.name.as_str()),
            Folder::Campaign => None,
        }
        .filter(|_| entry_origin(Some(entry), false) == Origin::Book)
        .unwrap_or(&item.owner);
        let references = references(entry, &index);
        let groups: Vec<_> = groups(&entry.body)
            .into_iter()
            .map(|(spellcasting, lists)| {
                let caster = caster(entry, spellcasting);
                let lines: Vec<_> = lists
                    .iter()
                    .flat_map(|list| list.lines())
                    .filter_map(|text| {
                        let line = line(text, caster, &references, &index)?;
                        Some(json!({
                            "printed": text,
                            "label": line.label,
                            "missing": line.missing,
                            "spells": line.tiles.iter().map(|spell| json!({
                                "name": spell.name,
                                "opens": index.entry(spell.open).map(|e| e.key.clone().unwrap_or_else(|| e.name.clone())),
                                "facts": spell.facts,
                                "rolls": spell.chip.as_ref().map(&tile),
                                "hit_or_miss": spell.hit_or_miss.as_ref().map(&tile),
                                "casting_facts": spell.display.facts,
                                "spell_text": spell.text,
                                "spell_record": index
                                    .entry(spell.open)
                                    .and_then(|e| e.fields.get("splat_spell"))
                                    .and_then(|v| serde_json::to_value(v).ok()),
                            })).collect::<Vec<_>>(),
                        }))
                    })
                    .collect();
                json!({
                    "spellcasting": spellcasting,
                    "save_dc": caster.rolls.dc,
                    "spell_attack": caster.rolls.attack,
                    "lines": lines,
                })
            })
            .collect();
        let record = json!({
            "name": entry.name,
            "key": entry.key,
            "path": entry.path,
            "owner": owner,
            "actions": ordered_actions(entry, None).iter().map(&tile).collect::<Vec<_>>(),
            "spellcasting": groups,
            "run_order": ordered_actions(entry, Some(&index))
                .into_iter()
                .map(|chip| chip.label)
                .collect::<Vec<_>>(),
            "references": references
                .iter()
                .map(|found| found.as_ref().ok().map(|(_, name)| name.clone()))
                .collect::<Vec<_>>(),
            "body": entry.body,
        });
        let slug: String = format!("{} {}", entry.name, &entry.id.to_string()[..8])
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '_'
                }
            })
            .collect();
        file_batch::create(
            &out.join(format!("{slug}.json")),
            &serde_json::to_vec_pretty(&record)?,
        )?;
        written += 1;
    }
    if written == 0 {
        return Err("No creatures found.".into());
    }
    eprintln!("Wrote {written} creatures to {}", out.display());
    Ok(())
}
