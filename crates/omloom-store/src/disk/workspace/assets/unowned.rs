//! Resources that start the hierarchy: those without an owner the caller may see.
use super::{level::*, *};

/// Reading a relation in sequence costs several times less than finding one by its
/// endpoint, so a scan pays off while it stays within this many relations a candidate.
const SCANNED_PER_CANDIDATE: u64 = 4;

pub(super) struct Unowned {
    pub(super) resources: Vec<Candidate>,
    /// Keys of the owners that permitted resources were found to have.
    pub(super) parents: BTreeSet<String>,
}

struct Owner {
    incarnation: String,
    kind: i32,
    /// A hypervisor role the caller may read.
    hypervisor: bool,
    parent: bool,
}

/// The existence probe asks only about the candidate, without listing its parents.
pub(super) fn root_condition(
    context: &Context,
    values: &mut HashMap<String, Value>,
    view: api::View,
    child_kinds: &[wire::AssetKind],
) -> String {
    let mut grouping = String::new();
    if view == api::View::Virtualization {
        let visible = visible_clause_for(context, Some("virtualization_role"), values, "p");
        let role = parameter(
            values,
            text(api::VirtualizationRole::Hypervisor.as_str_name()),
        );
        let device = wire::AssetKind::Device as i32;
        let guest = wire::AssetKind::VirtualMachine as i32;
        let installation = wire::AssetKind::SoftwareInstallation as i32;
        grouping.push_str(&format!(
            " AND NOT (a.kind IN [{installation},{guest}] AND p.kind={device}) AND (a.kind<>{guest} OR p.kind<>{installation} OR ({visible} AND p.virtualization_role={role}))"
        ));
    }
    let mut checks = vec!["a.parent='assets'".to_owned()];
    for (reverse, endpoint, parent) in [(false, "to_asset", "asset"), (true, "asset", "to_asset")] {
        let groups = ownership_groups(Some(reverse), &[], child_kinds);
        if groups.is_empty() {
            continue;
        }
        let kinds = Vec::from_iter(
            groups
                .keys()
                .map(|(kind, _, _)| *kind)
                .collect::<BTreeSet<_>>(),
        );
        let owner = browse_clause(context, values, Some(reverse), &[], child_kinds);
        checks.push(format!(
            "NOT EXISTS {{ MATCH (r:OmRow {{{endpoint}:a.asset}}), (p:OmRow {{key:CASE WHEN r.parent='relations' AND r.kind IN {kinds:?} THEN 'asset/'+r.{parent} ELSE null END}}) WHERE {owner}{grouping} }}"
        ));
    }
    checks.join(" AND ")
}

impl Tx<'_> {
    /// The resources `entry` binds to `a` that no permitted owner claims.
    pub(super) fn unowned(
        &self,
        read: &LevelRead<'_>,
        entry: &str,
        view: api::View,
        child_kinds: &[wire::AssetKind],
    ) -> Result<Unowned> {
        let mut candidates = self.candidates(read, entry, read.values.clone(), |_| true)?;
        let mut owned = vec![false; candidates.len()];
        // Resources whose owner may be known, by identity.
        let placeable: HashMap<_, _> = candidates
            .iter()
            .enumerate()
            .filter(|(_, candidate)| candidate.readable)
            .map(|(index, candidate)| (candidate.asset.as_str(), index))
            .collect();
        let scanned = self.scan_relations(placeable.len() as u64 * SCANNED_PER_CANDIDATE)?;
        let mut owners = HashMap::new();
        for reverse in [false, true] {
            let groups = ownership_groups(Some(reverse), &[], child_kinds);
            let undecided = |index: usize, owned: &[bool]| {
                !owned[index]
                    && groups
                        .values()
                        .any(|children| children.contains(&candidates[index].kind))
            };
            let found;
            let edges = match &scanned {
                Some(edges) => edges,
                None => {
                    let children = placeable
                        .iter()
                        .filter(|(_, index)| undecided(**index, &owned))
                        .map(|(asset, _)| text(*asset))
                        .collect();
                    let relations = groups.keys().map(|(relation, _, _)| *relation).collect();
                    found = self.find_relations(children, reverse, &relations)?;
                    &found
                }
            };
            let edges: Vec<_> = edges
                .iter()
                .filter_map(|edge| {
                    let (child, owner) = edge.child_and_owner(reverse);
                    let index = *placeable.get(child.asset.as_str())?;
                    let candidate = &candidates[index];
                    (undecided(index, &owned)
                        && child.incarnation == candidate.incarnation
                        && owner.asset != child.asset
                        && groups.iter().any(|((relation, _, _), children)| {
                            *relation == edge.kind && children.contains(&candidate.kind)
                        }))
                    .then_some((index, owner, edge.kind))
                })
                .collect();
            self.load_owners(
                read.context,
                edges.iter().map(|(_, owner, _)| owner.asset.as_str()),
                &mut owners,
            )?;
            for (index, end, relation) in edges {
                let candidate = &candidates[index];
                let Some(Some(owner)) = owners.get_mut(&end.asset) else {
                    continue;
                };
                if end.incarnation == owner.incarnation
                    && groups
                        .get(&(relation, reverse, owner.kind))
                        .is_some_and(|children| children.contains(&candidate.kind))
                    && (view != api::View::Virtualization
                        || groups_virtualization(owner, candidate.kind))
                {
                    owned[index] = true;
                    owner.parent = true;
                }
            }
        }
        let mut owned = owned.into_iter();
        candidates.retain(|_| !owned.next().expect("one mark a candidate"));
        Ok(Unowned {
            resources: candidates,
            parents: owners
                .into_iter()
                .filter(|(_, owner)| owner.as_ref().is_some_and(|owner| owner.parent))
                .map(|(asset, _)| format!("asset/{asset}"))
                .collect(),
        })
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
                    parent: false,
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
