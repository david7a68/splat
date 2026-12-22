use crate::design;
pub fn content_issue_count(count: usize) -> String {
    design::count(count, "content issue to repair", "content issues to repair")
}
