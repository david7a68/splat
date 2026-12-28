#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static POSTINGS_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Tests count the entries that a search takes from an index.
pub(super) fn took(count: usize) {
    #[cfg(any(test, feature = "test-support"))]
    POSTINGS_READ.with(|read| read.set(read.get() + count));
    let _ = count;
}
