//! contiguous runs and span mutations in the authoritative tiled order

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::desktop) struct Entry<Id> {
    pub(in crate::desktop) id: Option<Id>,
    pub(in crate::desktop) participates: bool,
}

/// one run's place in the raw tiled order
#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::desktop) struct Run<Id> {
    pub(in crate::desktop) id: Option<Id>,
    pub(in crate::desktop) members: Vec<usize>,
    pub(in crate::desktop) start: usize,
    /// last raw index the run owns
    pub(in crate::desktop) end: usize,
}

/// groups participating entries into runs, retaining adjacent dormant entries
pub(in crate::desktop) fn runs<Id: Copy + Eq>(entries: &[Entry<Id>]) -> Vec<Run<Id>> {
    let mut runs: Vec<Run<Id>> = Vec::new();
    let mut closed: Vec<Id> = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        if !entry.participates {
            continue;
        }
        if let Some(open) = runs.last_mut()
            && open.id.is_some()
            && open.id == entry.id
        {
            open.members.push(index);
            open.end = index;
            continue;
        }
        if let Some(id) = runs.last().and_then(|run| run.id) {
            closed.push(id);
        }
        let id = entry.id.filter(|id| !closed.contains(id));
        runs.push(Run {
            id,
            members: vec![index],
            start: index,
            end: index,
        });
    }
    for run in &mut runs {
        let Some(id) = run.id else {
            continue;
        };
        let dormant_of = |index: usize| {
            entries
                .get(index)
                .is_some_and(|entry| !entry.participates && entry.id == Some(id))
        };
        while run.start > 0 && dormant_of(run.start - 1) {
            run.start -= 1;
        }
        while dormant_of(run.end + 1) {
            run.end += 1;
        }
    }
    runs
}

/// swaps two inclusive spans of "order", keeping whatever lies between them in
/// place
pub(in crate::desktop) fn swap_spans<T>(
    order: &mut [T],
    first: (usize, usize),
    second: (usize, usize),
) {
    let (first, second) = if first.0 <= second.0 {
        (first, second)
    } else {
        (second, first)
    };
    if first.0 > first.1 || second.0 > second.1 || first.1 >= second.0 || second.1 >= order.len() {
        return;
    }
    let span = &mut order[first.0..=second.1];
    let first_len = first.1 - first.0 + 1;
    let second_len = second.1 - second.0 + 1;
    let middle_len = span.len() - first_len - second_len;
    // [first][middle][second] -> [middle][second][first] -> [second][middle][first]
    span.rotate_left(first_len);
    span[..middle_len + second_len].rotate_right(second_len);
}

/// moves one inclusive span before or after the other, shifting intervening entries
pub(in crate::desktop) fn move_span<T>(order: &mut [T], from: (usize, usize), to: (usize, usize)) {
    // Both spans come from disjoint runs of this order.
    let len = from.1 - from.0 + 1;
    if from.1 < to.0 {
        order[from.0..=to.1].rotate_left(len);
    } else {
        order[to.0..=from.1].rotate_right(len);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: u64, participates: bool) -> Entry<u64> {
        Entry {
            id: Some(id),
            participates,
        }
    }

    #[test]
    fn a_run_splits_where_its_id_reappears_and_carries_adjacent_dormant_members() {
        let entries = [
            entry(1, false),
            entry(1, true),
            entry(2, true),
            entry(2, false),
            entry(2, true),
            entry(1, true),
            entry(3, false),
        ];
        let found = runs(&entries);
        assert_eq!(found.len(), 3);
        assert_eq!((found[0].start, found[0].end), (0, 1));
        // dormant member inside a run stays with that run
        assert_eq!(found[1].members, vec![2, 4]);
        assert_eq!((found[1].start, found[1].end), (2, 4));
        // column 1 already closed, so its later member needs a fresh column
        assert_eq!(found[2].id, None);
        assert_eq!((found[2].start, found[2].end), (5, 5));
    }

    #[test]
    fn swapping_spans_keeps_what_lies_between_them() {
        let mut order = ['a', 'b', 'x', 'c', 'd', 'e'];
        swap_spans(&mut order, (3, 5), (0, 1));
        assert_eq!(order, ['c', 'd', 'e', 'x', 'a', 'b']);
    }

    #[test]
    fn moving_a_span_preserves_the_order_of_intervening_entries() {
        let mut order = ['a', 'b', 'c', 'd', 'e', 'f'];
        move_span(&mut order, (0, 1), (4, 5));
        assert_eq!(order, ['c', 'd', 'e', 'f', 'a', 'b']);
        move_span(&mut order, (4, 5), (0, 0));
        assert_eq!(order, ['a', 'b', 'c', 'd', 'e', 'f']);
    }
}
