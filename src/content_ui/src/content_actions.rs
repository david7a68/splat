use crate::design;
/// `N content issues to repair`: the words of a page's collapsing content issue count.
pub fn content_issue_count(count: usize) -> String {
    design::count(count, "content issue to repair", "content issues to repair")
}
