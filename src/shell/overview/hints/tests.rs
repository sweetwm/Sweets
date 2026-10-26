use std::collections::HashSet;

use super::{MAX_HINTS, labels};

#[test]
fn labels_remain_unique_and_prefix_free_at_capacity_boundaries() {
    for alphabet in ["ab", "asdfghjklqwertyuiopzxcvbnm"] {
        for count in [1, 2, 3, 26, 27, MAX_HINTS] {
            let labels = labels(count, alphabet);
            assert_eq!(labels.iter().collect::<HashSet<_>>().len(), count);
            assert!(labels.iter().all(|label| label.len() == labels[0].len()));
            assert!(labels.iter().all(|label| {
                label
                    .bytes()
                    .all(|key| alphabet.bytes().any(|candidate| candidate == key))
            }));
        }
    }
}
