//! A value worked out once per change of what it reads, never per frame. A [`Revised`] holds a
//! value and the [`Revision`] of its last change; a [`Memo`] keeps a result for the revisions it
//! was worked out from. Every revision is new in this run of the app, so two values never share one.
use std::num::NonZeroU64;

/// The answer of [`Revised::revise`].
#[must_use]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Changed {
    No,
    Yes,
}

impl From<bool> for Changed {
    fn from(changed: bool) -> Self {
        if changed { Self::Yes } else { Self::No }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Revision(NonZeroU64);

impl Revision {
    pub(in crate::design) fn next() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Self(NonZeroU64::new(n).expect("a revision count never wraps"))
    }

    pub(in crate::design) fn value(self) -> u64 {
        self.0.get()
    }
}

/// A clone is the same version. The value is `Sync`, so no `Cell` in it can change it through `&`.
#[derive(Clone, Debug)]
pub struct Revised<T: Sync> {
    value: T,
    revision: Revision,
}

impl<T: Sync> Revised<T> {
    pub fn new(value: T) -> Self {
        let revision = Revision::next();
        Self { value, revision }
    }

    pub fn revision(&self) -> Revision {
        self.revision
    }

    pub fn revise(&mut self, change: impl FnOnce(&mut T) -> Changed) {
        if change(&mut self.value) == Changed::Yes {
            self.revision = Revision::next();
        }
    }

    pub fn set(&mut self, value: T)
    where
        T: Eq,
    {
        if self.value != value {
            *self = Self::new(value);
        }
    }
}

impl<T: Sync + Default> Default for Revised<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}

impl<T: Sync> std::ops::Deref for Revised<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.value
    }
}

/// Revisions only: an address or a frame count does not say that a value changed.
pub trait Key: Copy + Eq {}
impl Key for Revision {}
impl Key for (Revision, Revision) {}
impl Key for (Revision, Revision, Revision) {}
impl Key for (Revision, Revision, Revision, Revision) {}

pub struct Memo<K: Key, T: Sync>(Option<(K, T)>);

impl<K: Key, T: Sync> Default for Memo<K, T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: Key, T: Sync> Memo<K, T> {
    pub const fn new() -> Self {
        Self(None)
    }

    pub fn get_or(&mut self, key: K, build: impl FnOnce() -> T) -> &T {
        if self.get(key).is_none() {
            self.0 = Some((key, build()));
        }
        &self.0.as_ref().expect("kept just now").1
    }

    /// The kept value, only when it was worked out for `key`.
    pub fn get(&self, key: K) -> Option<&T> {
        let kept = self.0.as_ref().filter(|(seen, _)| *seen == key);
        kept.map(|(_, value)| value)
    }

    pub fn forget(&mut self) {
        self.0 = None;
    }
}

/// The value of one key, for a key with more than revisions in it.
pub type Kept<K, T> = Option<(K, T)>;

/// Another key makes the value again.
pub fn kept<K: PartialEq, T>(slot: &mut Kept<K, T>, key: K, make: impl FnOnce(&K) -> T) -> &mut T {
    if slot.as_ref().is_none_or(|(old, _)| *old != key) {
        let value = make(&key);
        *slot = Some((key, value));
    }
    &mut slot.as_mut().expect("kept just now").1
}

#[test]
fn a_memo_works_once_per_change() {
    let builds = std::cell::Cell::new(0);
    let mut memo: Memo<Revision, usize> = Memo::new();
    let mut lines = |text: &Revised<String>| {
        *memo.get_or(text.revision(), || {
            builds.set(builds.get() + 1);
            text.lines().count()
        })
    };
    let mut draft = Revised::new(String::from("a"));
    assert_eq!(
        (lines(&draft), lines(&draft), lines(&draft.clone())),
        (1, 1, 1)
    );
    draft.revise(|_| Changed::No);
    draft.set(String::from("a"));
    assert_eq!((lines(&draft), builds.get()), (1, 1), "no change, no work");
    draft.revise(|text| {
        text.push_str("\nb");
        Changed::Yes
    });
    assert_eq!((lines(&draft), builds.get()), (2, 2));
    assert_eq!(
        (lines(&Revised::new(String::from("a\nb"))), builds.get()),
        (2, 3),
        "another value"
    );
}
