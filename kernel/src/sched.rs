//! Choose a ready task without modifying queue membership. The platform
//! supplies its eligible order and performs the actual owner transition.
pub fn first_ready(
    candidates: impl IntoIterator<Item = u32>,
    mut eligible: impl FnMut(u32) -> bool,
    mut ready: impl FnMut(u32) -> bool,
) -> Option<u32> {
    candidates
        .into_iter()
        .find(|&task| eligible(task) && ready(task))
}

#[test]
fn skipped_candidates_are_never_queried_and_selection_stops_at_first_ready() {
    let mut visited = Vec::new();
    let picked = first_ready(
        [3, 1, 2, 4],
        |id| id != 1,
        |id| {
            visited.push(id);
            id == 2
        },
    );
    assert_eq!(picked, Some(2));
    assert_eq!(visited, [3, 2]);
}
