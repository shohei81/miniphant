//! What a mistyped name was meant to be.

/// How many letters are to be added, taken away, changed, or to change places
/// with the next.
pub(crate) fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut last: Vec<usize> = Vec::new();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for at in 1..=a.len() {
        let mut next = vec![at; b.len() + 1];
        for to in 1..=b.len() {
            let changed = row[to - 1] + usize::from(a[at - 1] != b[to - 1]);
            next[to] = changed.min(row[to] + 1).min(next[to - 1] + 1);
            if at > 1 && to > 1 && a[at - 1] == b[to - 2] && a[at - 2] == b[to - 1] {
                next[to] = next[to].min(last[to - 2] + 1);
            }
        }
        last = std::mem::replace(&mut row, next);
    }
    row[b.len()]
}

/// The one of `names` that `wanted` was meant to be; none when none is like it.
pub(crate) fn nearest(wanted: &str, names: impl Iterator<Item = String>) -> Option<String> {
    let length = wanted.chars().count();
    names
        .map(|name| (distance(wanted, &name), name))
        .filter(|(far, name)| far * 3 < name.chars().count().max(length))
        .min_by_key(|(far, _)| *far)
        .map(|(_, name)| name)
}
