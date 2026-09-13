//! columns as contiguous runs of the one tiled order

use super::ColumnId;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Entry {
    pub(super) column: Option<ColumnId>,
    pub(super) participates: bool,
}

/// one column's place in the raw tiled order
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Run {
    pub(super) column: Option<ColumnId>,
    pub(super) members: Vec<usize>,
    pub(super) start: usize,
    /// last raw index the column owns
    pub(super) end: usize,
}

/// groups laid-out entries into columns, in order
pub(super) fn runs(entries: &[Entry]) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    let mut closed: Vec<ColumnId> = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        if !entry.participates {
            continue;
        }
        if let Some(open) = runs.last_mut()
            && open.column.is_some()
            && open.column == entry.column
        {
            open.members.push(index);
            open.end = index;
            continue;
        }
        if let Some(column) = runs.last().and_then(|run| run.column) {
            closed.push(column);
        }
        let column = entry.column.filter(|column| !closed.contains(column));
        runs.push(Run {
            column,
            members: vec![index],
            start: index,
            end: index,
        });
    }
    for run in &mut runs {
        let Some(column) = run.column else {
            continue;
        };
        let dormant_of = |index: usize| {
            entries
                .get(index)
                .is_some_and(|entry| !entry.participates && entry.column == Some(column))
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
pub(super) fn swap_spans<T>(order: &mut [T], first: (usize, usize), second: (usize, usize)) {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(column: u64, participates: bool) -> Entry {
        Entry {
            column: Some(ColumnId(column)),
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
        assert_eq!(found[2].column, None);
        assert_eq!((found[2].start, found[2].end), (5, 5));
    }

    #[test]
    fn swapping_spans_keeps_what_lies_between_them() {
        let mut order = ['a', 'b', 'x', 'c', 'd', 'e'];
        swap_spans(&mut order, (3, 5), (0, 1));
        assert_eq!(order, ['c', 'd', 'e', 'x', 'a', 'b']);
    }
}
