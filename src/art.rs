//! Finds art: images from registered packages. The index is in the state context, so each reader
//! finds art wherever it is shown.
use crate::persistence::Module;
use crate::state_context::{Slot, StateContext};
use splat::content::{Entry, art::ArtIndex};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
};

#[derive(Default)]
pub struct Loader {
    roots: Vec<PathBuf>,
    pending: Option<mpsc::Receiver<ArtIndex>>,
}

impl Loader {
    #[cfg(any(test, feature = "test-support"))]
    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn wait_for_load(&mut self) {
        if let Some(pending) = &mut self.pending {
            crate::state_context::wait_for_answer(pending);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn load_from(&mut self, pending: mpsc::Receiver<ArtIndex>) {
        self.pending = Some(pending);
    }

    pub fn poll(&mut self, ctx: &StateContext, modules: &[Module]) {
        if !modules.iter().map(|m| &m.path).eq(self.roots.iter()) {
            self.roots = modules.iter().map(|m| m.path.clone()).collect();
            let roots = self.roots.clone();
            let load = move || ArtIndex::load(roots.iter().map(PathBuf::as_path));
            self.pending = Some(ctx.background(load));
        }
        if let Some(index) = self.pending.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.pending = None;
            ctx.set(INDEX, Arc::new(index));
        }
    }
}

const INDEX: Slot<Arc<ArtIndex>> = Slot::new("art_index");

/// The art for an entry: its own, the art of what it was copied from, or for a creature, the
/// default picture for its type.
pub fn entry_art(ctx: &StateContext, entry: &Entry) -> Option<PathBuf> {
    let index = ctx.get(INDEX)?;
    let field = |field: &str, part: &str| entry.fields.get(field)?.get(part)?.as_str();
    let own = entry.key.as_deref().and_then(|key| index.entry(key));
    own.or_else(|| index.entry(field("splat_origin", "key")?))
        .or_else(|| index.creature_type(field("splat_creature", "type")?))
        .map(Path::to_path_buf)
}

pub fn generation(ctx: &StateContext) -> Option<u64> {
    Some(ctx.get(INDEX)?.generation())
}

pub fn link_art(ctx: &StateContext, url: &str) -> Option<PathBuf> {
    ctx.get(INDEX)?.link(url).map(Path::to_path_buf)
}

#[cfg(any(test, feature = "test-support"))]
pub fn use_index(ctx: &StateContext, index: Arc<ArtIndex>) {
    ctx.set(INDEX, index);
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::*;
    use std::fs;

    fn package(files: &[&str], index: &str) -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        for name in files {
            let picture = image::DynamicImage::new_rgb8(4, 4);
            picture.save(root.path().join(name)).unwrap();
        }
        let text = format!("```json\n{index}\n```\n");
        fs::write(root.path().join(splat::content::art::ART_FILE), text).unwrap();
        root
    }

    #[test]
    fn the_loader_follows_the_registered_packages() {
        let index = r#"{"splat_art":1,"links":{"https://a/map.png":"map.png"}}"#;
        let root = package(&["map.png"], index);
        let ctx = StateContext::new();
        let mut loader = Loader::default();
        let module = Module {
            id: uuid::Uuid::new_v4(),
            name: "Art".into(),
            path: root.path().to_path_buf(),
        };
        for (modules, shown) in [(std::slice::from_ref(&module), true), (&[][..], false)] {
            let found = (0..500).any(|_| {
                loader.poll(&ctx, modules);
                std::thread::sleep(std::time::Duration::from_millis(10));
                link_art(&ctx, "https://a/map.png").is_some() == shown
            });
            assert!(found, "shown: {shown}");
        }
    }

    #[test]
    fn a_creature_falls_back_to_its_origin_and_then_to_its_type() {
        let index = r#"{"splat_art":1,"entries":{"pack:creatures/own":"own.png","pack:creatures/origin":"origin.png"},"creature_types":{"beast":"beast.png"}}"#;
        let root = package(&["own.png", "origin.png", "beast.png"], index);
        let ctx = StateContext::new();
        ctx.set(INDEX, Arc::new(ArtIndex::load([root.path()])));
        let origin = "splat_key: pack:creatures/copy\nsplat_origin: {key: pack:creatures/origin}\n";
        for (keys, kind, expected) in [
            ("splat_key: pack:creatures/own\n", "beast", Some("own.png")),
            (origin, "beast", Some("origin.png")),
            ("", "beast", Some("beast.png")),
            ("", "ooze", None),
        ] {
            let id = uuid::Uuid::new_v4();
            let fields = format!(
                "splat_id: {id}\nsplat_kind: creature\nsplat_name: C\n{keys}splat_creature: {{size: medium, type: {kind}}}\n"
            );
            let text = splat::content::formats::fixture("Fixture.md", &fields, "").unwrap();
            let art = entry_art(&ctx, &Entry::parse("c.md", &text).unwrap());
            let name = art.as_deref().and_then(|path| path.file_name());
            assert_eq!(name.and_then(|name| name.to_str()), expected);
        }
    }
}
