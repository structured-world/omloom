//! The condition that a resource is named by a grant.
use super::*;
use std::ops::Range;

/// Resources one comparison list holds. Every row copies the one list it is compared with,
/// and every list adds a step to the statement.
const LISTED: usize = 32;

/// Holds for exactly the `targets` of the grant at `position`, whose incarnations count.
///
/// The database nests a chain of `OR` one level deeper per term and copies a whole list for
/// each row compared with it. A search over ordered short lists does neither: its depth and
/// the comparisons of a row grow with the logarithm of the grant.
pub(super) fn targets_clause(
    targets: &[AssetRef],
    position: usize,
    values: &mut HashMap<String, Value>,
    alias: &str,
) -> String {
    if targets.is_empty() {
        return "false".into();
    }
    // The conditions of several fields share the lists of their grant.
    if !values.contains_key(&format!("grant{position}_0")) {
        // Identities are of a fixed length, so a joined pair reads only one way.
        let mut pairs: Vec<_> = targets
            .iter()
            .map(|target| format!("{}{}", asset_key(*target), target.incarnation))
            .collect();
        pairs.sort_unstable();
        for (index, listed) in pairs.chunks(LISTED).enumerate() {
            if index > 0 {
                values.insert(
                    format!("grant{position}_{index}_from"),
                    text(listed[0].as_str()),
                );
            }
            values.insert(
                format!("grant{position}_{index}"),
                Value::Array(listed.iter().map(text).collect()),
            );
        }
    }
    let pair = format!("({alias}.asset_id+{alias}.incarnation)");
    listed_within(0..targets.len().div_ceil(LISTED), position, &pair)
}

/// Looks for `pair` in these `lists` of the grant at `position`, never an empty range.
fn listed_within(lists: Range<usize>, position: usize, pair: &str) -> String {
    if lists.len() == 1 {
        return format!("({pair} IN $grant{position}_{})", lists.start);
    }
    let middle = lists.start + lists.len() / 2;
    format!(
        "(CASE WHEN {pair}<$grant{position}_{middle}_from THEN {} ELSE {} END)",
        listed_within(lists.start..middle, position, pair),
        listed_within(middle..lists.end, position, pair)
    )
}
