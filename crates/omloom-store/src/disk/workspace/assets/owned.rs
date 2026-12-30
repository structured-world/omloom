//! Resources one level below the chosen owners.
use super::{level::*, *};

/// Reading a resource in sequence costs about a fifth of finding it by its key, and a
/// resource holds at least two inventory rows. So scanning all resources pays off while
/// the inventory stays within this many rows a child.
const SCANNED_ROWS_PER_CHILD: u64 = 10;

impl Tx<'_> {
    /// The permitted direct children of the owners.
    pub(super) fn owned(
        &self,
        read: &LevelRead<'_>,
        owners: &[(AssetRef, wire::AssetKind)],
        child_kinds: &[wire::AssetKind],
    ) -> Result<Vec<Candidate>> {
        let owners: HashMap<_, _> = owners
            .iter()
            .filter(|(target, kind)| {
                read.context
                    .field(*target, *kind as i32, "relations", false)
            })
            .map(|(target, kind)| {
                (
                    target.asset.to_string(),
                    (target.incarnation.to_string(), *kind),
                )
            })
            .collect();
        if owners.is_empty() {
            return Ok(Vec::new());
        }
        let parent_kinds: Vec<_> = owners.values().map(|(_, kind)| *kind).collect();
        let groups = ownership_groups(None, &parent_kinds, child_kinds);
        // Each child with the kinds its relation to an owner allows it to have.
        let mut children = HashMap::<String, Vec<(String, &[i32])>>::new();
        for reverse in [false, true] {
            let relations: BTreeSet<_> = groups
                .keys()
                .filter(|(_, direction, _)| *direction == reverse)
                .map(|(relation, _, _)| *relation)
                .collect();
            if relations.is_empty() {
                continue;
            }
            let ends = owners.keys().map(text).collect();
            for edge in self.find_relations(ends, !reverse, &relations)? {
                let (child, end) = edge.child_and_owner(reverse);
                let (incarnation, kind) = owners.get(&end.asset).ok_or(Error::Corrupt)?;
                if end.incarnation != *incarnation || child.asset == end.asset {
                    continue;
                }
                if let Some(kinds) = groups.get(&(edge.kind, reverse, *kind as i32)) {
                    children
                        .entry(child.asset.clone())
                        .or_default()
                        .push((child.incarnation.clone(), kinds));
                }
            }
        }
        if children.is_empty() {
            return Ok(Vec::new());
        }
        let inventory = usage(&self.root)?.rows[Class::Inventory as usize];
        let mut values = read.values.clone();
        let entry = if inventory <= children.len() as u64 * SCANNED_ROWS_PER_CHILD {
            "MATCH (a:OmRow {parent:'assets'})".to_owned()
        } else {
            let keys = children
                .keys()
                .map(|asset| text(format!("asset/{asset}")))
                .collect();
            let keys = parameter(&mut values, Value::Array(keys));
            format!("UNWIND {keys} AS child_key MATCH (a:OmRow {{key:child_key}})")
        };
        let mut candidates = self.candidates(read, &entry, values)?;
        candidates.retain(|candidate| {
            candidate.readable
                && children.get(&candidate.asset).is_some_and(|relations| {
                    relations.iter().any(|(incarnation, kinds)| {
                        *incarnation == candidate.incarnation && kinds.contains(&candidate.kind)
                    })
                })
        });
        Ok(candidates)
    }
}
