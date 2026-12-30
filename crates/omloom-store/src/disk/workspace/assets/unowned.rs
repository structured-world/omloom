//! Resources that start the hierarchy: those without an owner the caller may see.
use super::*;

/// Reading a relation in sequence costs several times less than finding one by its
/// endpoint, so a scan pays off while it stays within this many relations a candidate.
const SCANNED_PER_CANDIDATE: u64 = 4;

struct Candidate {
    key: String,
    incarnation: String,
    kind: i32,
    owned: bool,
}

struct Owner {
    incarnation: String,
    kind: i32,
    /// A hypervisor role the caller may read.
    hypervisor: bool,
}

struct End {
    asset: String,
    incarnation: String,
}

struct Edge {
    from: End,
    to: End,
    kind: i32,
}

impl Edge {
    const COLUMNS: &str = "r.asset AS asset, r.incarnation AS incarnation, r.to_asset AS to_asset, r.to_incarnation AS to_incarnation, r.kind AS kind";

    fn read(row: &Properties) -> Result<Self> {
        Ok(Self {
            from: End {
                asset: string(row, "asset")?,
                incarnation: string(row, "incarnation")?,
            },
            to: End {
                asset: string(row, "to_asset")?,
                incarnation: string(row, "to_incarnation")?,
            },
            kind: kind(row)?,
        })
    }

    fn child_and_owner(&self, reverse: bool) -> (&End, &End) {
        if reverse {
            (&self.from, &self.to)
        } else {
            (&self.to, &self.from)
        }
    }
}

impl Tx<'_> {
    /// Keys of the resources selected by `base` (which binds `a`) that no permitted
    /// owner claims. Candidates, relations and owners are read as sets: probing every
    /// candidate separately grows into seconds on a wide estate.
    pub(super) fn unowned(
        &self,
        context: &Context,
        base: &str,
        mut values: HashMap<String, Value>,
        view: api::View,
        child_kinds: &[wire::AssetKind],
    ) -> Result<Vec<Value>> {
        let readable = visible_clause(context, Some("relations"), &mut values);
        let mut candidates = Vec::new();
        // Resources whose owner may be known, by identity.
        let mut placeable = HashMap::new();
        for row in self.raw(
            &format!(
                "{base} RETURN a.asset AS asset, a.incarnation AS incarnation, a.kind AS kind, {readable} AS readable"
            ),
            values,
        )? {
            let asset = string(&row, "asset")?;
            candidates.push(Candidate {
                key: format!("asset/{asset}"),
                incarnation: string(&row, "incarnation")?,
                kind: kind(&row)?,
                owned: false,
            });
            // Unreadable relations must not reveal that an owner exists.
            if row.get("readable") == Some(&Value::Bool(true)) {
                placeable.insert(asset, candidates.len() - 1);
            }
        }
        let scanned = self.scan_relations(placeable.len() as u64 * SCANNED_PER_CANDIDATE)?;
        let mut owners = HashMap::new();
        for reverse in [false, true] {
            let groups = ownership_groups(Some(reverse), &[], child_kinds);
            let undecided = |candidate: &Candidate| {
                !candidate.owned
                    && groups
                        .values()
                        .any(|children| children.contains(&candidate.kind))
            };
            let found;
            let edges = match &scanned {
                Some(edges) => edges,
                None => {
                    let children = placeable
                        .iter()
                        .filter(|(_, index)| undecided(&candidates[**index]))
                        .map(|(asset, _)| text(asset))
                        .collect();
                    found = self.find_relations(children, reverse)?;
                    &found
                }
            };
            let edges: Vec<_> = edges
                .iter()
                .filter_map(|edge| {
                    let (child, owner) = edge.child_and_owner(reverse);
                    let index = *placeable.get(&child.asset)?;
                    let candidate = &candidates[index];
                    (undecided(candidate)
                        && child.incarnation == candidate.incarnation
                        && owner.asset != child.asset
                        && groups.iter().any(|((relation, _, _), children)| {
                            *relation == edge.kind && children.contains(&candidate.kind)
                        }))
                    .then_some((index, owner, edge.kind))
                })
                .collect();
            self.load_owners(
                context,
                edges.iter().map(|(_, owner, _)| owner.asset.as_str()),
                &mut owners,
            )?;
            for (index, end, relation) in edges {
                let candidate = &mut candidates[index];
                let Some(Some(owner)) = owners.get(&end.asset) else {
                    continue;
                };
                candidate.owned |= end.incarnation == owner.incarnation
                    && groups
                        .get(&(relation, reverse, owner.kind))
                        .is_some_and(|children| children.contains(&candidate.kind))
                    && (view != api::View::Virtualization
                        || groups_virtualization(owner, candidate.kind));
            }
        }
        Ok(candidates
            .into_iter()
            .filter(|candidate| !candidate.owned)
            .map(|candidate| text(candidate.key))
            .collect())
    }

    /// Every relation, or none when there are more than `limit`.
    fn scan_relations(&self, limit: u64) -> Result<Option<Vec<Edge>>> {
        let rows = self.raw(
            &format!(
                "MATCH (r:OmRow {{parent:'relations'}}) RETURN {} LIMIT $limit",
                Edge::COLUMNS
            ),
            HashMap::from([("limit".into(), int(limit + 1)?)]),
        )?;
        if rows.len() as u64 > limit {
            return Ok(None);
        }
        rows.iter().map(Edge::read).collect::<Result<_>>().map(Some)
    }

    fn find_relations(&self, children: Vec<Value>, reverse: bool) -> Result<Vec<Edge>> {
        let end = if reverse { "asset" } else { "to_asset" };
        self.raw(
            &format!(
                "UNWIND $children AS child MATCH (r:OmRow {{{end}:child}}) WHERE r.parent='relations' RETURN {}",
                Edge::COLUMNS
            ),
            HashMap::from([("children".into(), Value::Array(children))]),
        )?
        .iter()
        .map(Edge::read)
        .collect()
    }

    /// Adds the named owners; one the caller may not see is kept as absent.
    fn load_owners<'a>(
        &self,
        context: &Context,
        assets: impl Iterator<Item = &'a str>,
        owners: &mut HashMap<String, Option<Owner>>,
    ) -> Result<()> {
        let mut keys = Vec::new();
        for asset in assets {
            if !owners.contains_key(asset) {
                keys.push(text(format!("asset/{asset}")));
                owners.insert(asset.to_owned(), None);
            }
        }
        if keys.is_empty() {
            return Ok(());
        }
        let mut values = HashMap::new();
        let visible = visible_clause_for(context, Some("relations"), &mut values, "p");
        let role_visible =
            visible_clause_for(context, Some("virtualization_role"), &mut values, "p");
        let role = parameter(
            &mut values,
            text(api::VirtualizationRole::Hypervisor.as_str_name()),
        );
        let keys = parameter(&mut values, Value::Array(keys));
        for row in self.raw(
            &format!(
                "UNWIND {keys} AS owner_key MATCH (p:OmRow {{key:owner_key}}) WHERE p.parent='assets' AND p.adoption={} AND {visible} RETURN p.asset AS asset, p.incarnation AS incarnation, p.kind AS kind, ({role_visible} AND p.virtualization_role={role}) AS hypervisor",
                wire::Adoption::Adopted as i32
            ),
            values,
        )? {
            owners.insert(
                string(&row, "asset")?,
                Some(Owner {
                    incarnation: string(&row, "incarnation")?,
                    kind: kind(&row)?,
                    hypervisor: row.get("hypervisor") == Some(&Value::Bool(true)),
                }),
            );
        }
        Ok(())
    }
}

/// Hardware groups this view but cannot hide installations or direct VM placements,
/// and only an installation known to be a hypervisor can group guests.
fn groups_virtualization(owner: &Owner, child: i32) -> bool {
    let guest = child == wire::AssetKind::VirtualMachine as i32;
    let installation = child == wire::AssetKind::SoftwareInstallation as i32;
    if owner.kind == wire::AssetKind::Device as i32 {
        return !guest && !installation;
    }
    !guest || owner.kind != wire::AssetKind::SoftwareInstallation as i32 || owner.hypervisor
}

fn kind(row: &Properties) -> Result<i32> {
    i32::try_from(number(row, "kind")?).map_err(|_| Error::Corrupt)
}
