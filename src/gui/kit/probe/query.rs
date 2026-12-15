//! A name locates a control only if it identifies one part. An element's GPUI path
//! includes the keyed row and pane, even when their children paint in another order.
use super::{PAINTED, TARGETS, Target};
use gpui::{Bounds, ElementId, Pixels, Role};

#[derive(Debug)]
pub(crate) struct Query<'a> {
    name: &'a str,
    under: Option<ElementId>,
    role: Option<Role>,
}

impl<'a, S: AsRef<str> + ?Sized> From<&'a S> for Query<'a> {
    fn from(name: &'a S) -> Self {
        Self {
            name: name.as_ref(),
            under: None,
            role: None,
        }
    }
}

impl<'a> Query<'a> {
    pub(crate) fn menu(name: &'a str) -> Self {
        Self::from(name).role(Role::MenuItem)
    }

    pub(crate) fn link(name: &'a str) -> Self {
        Self::from(name).role(Role::Link)
    }

    pub(crate) fn under(key: impl Into<ElementId>, name: &'a str) -> Self {
        Self {
            under: Some(key.into()),
            ..Self::from(name)
        }
    }

    pub(crate) fn child(
        parent: impl Into<ElementId>,
        child: impl Into<gpui::SharedString>,
        name: &'a str,
    ) -> Self {
        Self::under(
            ElementId::NamedChild(std::sync::Arc::new(parent.into()), child.into()),
            name,
        )
    }

    pub(crate) fn role(mut self, role: Role) -> Self {
        self.role = Some(role);
        self
    }

    fn includes(&self, part: &Target) -> bool {
        self.role.is_none_or(|role| part.role == Some(role))
            && self.under.as_ref().is_none_or(|key| {
                // The last id belongs to the probe itself.
                part.path[..part.path.len() - 1].iter().any(|id| {
                    let mut ancestor = id;
                    while let ElementId::NamedChild(parent, _) = ancestor {
                        if ancestor == key {
                            return true;
                        }
                        ancestor = parent;
                    }
                    ancestor == key
                })
            })
    }

    pub(crate) fn starting(&self) -> Option<String> {
        TARGETS.with_borrow(|parts| {
            unique(parts, |part| {
                self.includes(part) && part.name.starts_with(self.name)
            })
            .map(|part| part.name.to_string())
        })
    }

    fn require<'t>(&self, parts: &'t [Target], reason: &str) -> &'t Target {
        unique(parts, |part| {
            self.includes(part) && part.name.as_ref() == self.name
        })
        .unwrap_or_else(|| {
            let same_name = parts.iter().filter(|part| part.name.as_ref() == self.name);
            let mut candidates = describe(same_name);
            if candidates.is_empty() {
                candidates = describe(parts.iter());
            }
            panic!("{reason}. No match for {self:?}. Candidates: {candidates:#?}")
        })
    }

    pub(crate) fn control(&self) -> (Bounds<Pixels>, Bounds<Pixels>) {
        TARGETS.with_borrow(|parts| {
            let part = self.require(parts, "expected a control");
            (part.bounds, part.view)
        })
    }

    pub(crate) fn bounds(&self, reason: &str) -> Bounds<Pixels> {
        TARGETS.with_borrow(|parts| self.require(parts, reason).bounds)
    }

    pub(crate) fn text(&self) -> Bounds<Pixels> {
        PAINTED.with_borrow(|parts| self.require(parts, "expected visible text").bounds)
    }
}

fn describe<'a>(parts: impl Iterator<Item = &'a Target>) -> Vec<String> {
    parts
        .map(|part| {
            format!(
                "{:?} {:?} at {} {:?}",
                part.name, part.role, part.path, part.bounds
            )
        })
        .collect()
}

pub(super) fn unique(
    parts: &[Target],
    mut matches: impl FnMut(&Target) -> bool,
) -> Option<&Target> {
    let mut found = parts.iter().filter(|part| matches(part));
    let first = found.next()?;
    if let Some(second) = found.next() {
        let candidates = describe([first, second].into_iter().chain(found));
        panic!("Ambiguous match. Candidates: {candidates:#?}");
    }
    Some(first)
}
