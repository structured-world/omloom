//! Resources one level below the chosen owners.
use super::{level::*, *};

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
        let mut candidates = self.candidates_among(read, &children)?;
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
