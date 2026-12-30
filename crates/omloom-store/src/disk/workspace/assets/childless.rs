//! Resources that end the hierarchy: those that own nothing the caller may see.
use super::*;

/// Owned resources read at once. One of them settles its owner, so a full read leaves
/// fewer owners for the next one, and a wide owner is never read to its end.
const OWNED_READ: usize = 256;

impl Tx<'_> {
    /// The listed resources whose own level would be empty in every view. Kinds whose
    /// contents are not ownership are never among them.
    pub(super) fn childless(
        &self,
        context: &Context,
        rows: &[Properties],
    ) -> Result<BTreeSet<AssetRef>> {
        let mut undecided = BTreeMap::new();
        let mut owners = [BTreeSet::new(), BTreeSet::new()];
        for (_, reverse, parent) in ownership_groups(None, &[], &[]).into_keys() {
            owners[usize::from(reverse)].insert(parent);
        }
        for row in rows {
            let kind = number(row, "kind")? as i32;
            if owners.iter().any(|kinds| kinds.contains(&kind)) {
                undecided.insert(string(row, "key")?, (target(row)?, kind));
            }
        }
        for (reverse, parents) in [false, true].into_iter().zip(&owners) {
            if !undecided.values().any(|(_, kind)| parents.contains(kind)) {
                continue;
            }
            let mut values = HashMap::new();
            let owned = browse_clause(context, &mut values, Some(reverse), &[], &[]);
            let visible = visible_clause(context, None, &mut values);
            let statement = format!(
                "UNWIND $keys AS key MATCH {} WHERE a.parent='assets' AND a.adoption={} AND {visible} AND {owned} RETURN p.key AS key LIMIT {OWNED_READ}",
                ownership_path(true, reverse),
                wire::Adoption::Adopted as i32
            );
            loop {
                let keys: Vec<_> = undecided
                    .iter()
                    .filter(|(_, (_, kind))| parents.contains(kind))
                    .map(|(key, _)| text(key))
                    .collect();
                if keys.is_empty() {
                    break;
                }
                let mut values = values.clone();
                values.insert("keys".into(), Value::Array(keys));
                let found = self.raw(&statement, values)?;
                for row in &found {
                    undecided.remove(&string(row, "key")?);
                }
                if found.len() < OWNED_READ {
                    break;
                }
            }
        }
        Ok(undecided.into_values().map(|(target, _)| target).collect())
    }
}
