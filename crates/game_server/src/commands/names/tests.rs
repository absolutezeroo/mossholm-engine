use super::*;

fn names(count: usize) -> Vec<String> {
    (0..count).map(|index| format!("c{index:03}")).collect()
}

#[test]
fn parts_hold_at_most_their_bound_and_only_the_first_is_marked() {
    let split = parts(&names(MAX_COMMAND_NAMES_PER_PART * 2 + 1));
    let shape: Vec<(bool, usize)> = split
        .iter()
        .map(|(first, part)| (*first, part.as_slice().len()))
        .collect();
    assert_eq!(
        shape,
        [
            (true, MAX_COMMAND_NAMES_PER_PART),
            (false, MAX_COMMAND_NAMES_PER_PART),
            (false, 1)
        ]
    );
    let back: Vec<String> = split
        .iter()
        .flat_map(|(_, part)| part.as_slice().iter().map(|name| name.as_str().to_owned()))
        .collect();
    assert_eq!(back, names(MAX_COMMAND_NAMES_PER_PART * 2 + 1), "in order");
}

/// Nothing runnable is still a list: one empty first part, so the client forgets the old one.
#[test]
fn an_empty_list_is_one_empty_first_part() {
    let split = parts(&[]);
    assert_eq!(split.len(), 1);
    assert!(split[0].0 && split[0].1.as_slice().is_empty());
}
