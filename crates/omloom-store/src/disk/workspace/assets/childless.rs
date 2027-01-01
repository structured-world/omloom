//! Resources that end the hierarchy: those that own nothing the caller may see.
use super::*;

/// Relations read at once. One owned resource settles its owner, so the next read has fewer
/// owners left, and a wide owner is read to its end only while nothing visible turns up.
const OWNED_READ: usize = 256;

impl Tx<'_> {
    /// The listed resources whose own level would be empty in every view. Kinds whose
    /// contents are not ownership are never among them. `parents` are keys of resources
    /// already known to own something the caller may see.
    pub(super) fn childless(
        &self,
        context: &Context,
        rows: &[Properties],
        parents: &BTreeSet<String>,
    ) -> Result<BTreeSet<AssetRef>> {
        let mut undecided = BTreeMap::new();
        let mut owners = [BTreeSet::new(), BTreeSet::new()];
        for (_, reverse, parent) in ownership_groups(None, &[], &[]).into_keys() {
            owners[usize::from(reverse)].insert(parent);
        }
        for row in rows {
            let kind = number(row, "kind")? as i32;
            let target = stored::resource(row)?;
            let key = asset_key(target);
            if owners.iter().any(|kinds| kinds.contains(&kind)) && !parents.contains(&key) {
                undecided.insert(key, (target, kind));
            }
        }
        for (reverse, parents) in [false, true].into_iter().zip(&owners) {
            if !undecided.values().any(|(_, kind)| parents.contains(kind)) {
                continue;
            }
            let mut values = HashMap::new();
            let owned = browse_clause(context, &mut values, Some(reverse), &[], &[]);
            let visible = visible_clause(context, None, &mut values);
            let owned = format!(
                "a.adoption={} AND {visible} AND {owned}",
                wire::Adoption::Adopted as i32
            );
            let [relations, resources] = ownership_steps(true, reverse, &[]);
            // The database follows every relation before a final limit applies, so the
            // relations are limited first.
            let some = format!(
                "UNWIND $keys AS key {relations} LIMIT {OWNED_READ} {resources} RETURN p.asset_id AS key, ({owned}) AS owned"
            );
            let all = format!(
                "UNWIND $keys AS key {relations} {resources} WHERE {owned} RETURN p.asset_id AS key, true AS owned LIMIT {OWNED_READ}"
            );
            let mut statement = &some;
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
                let read = self.raw(statement, values)?;
                let before = undecided.len();
                for row in &read {
                    if row.get("owned") == Some(&Value::Bool(true)) {
                        undecided.remove(&string(row, "key")?);
                    }
                }
                if read.len() < OWNED_READ {
                    break;
                }
                // Only hidden resources came up, and the same relations would come up again.
                if undecided.len() == before {
                    statement = &all;
                }
            }
        }
        Ok(undecided.into_values().map(|(target, _)| target).collect())
    }
}
