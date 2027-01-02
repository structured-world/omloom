//! Resources that start the hierarchy: those without an owner the caller may see.
use super::{level::*, *};

pub(super) struct Owner {
    kind: i32,
    /// A hypervisor role the caller may read.
    hypervisor: bool,
    /// Claimed one of the candidates.
    parent: bool,
    /// Everything it claims has been dropped from the candidates at hand already.
    pub(super) followed: bool,
}

/// Owners by their asset, absent for one the caller may not see.
pub(super) type KnownOwners = HashMap<String, Option<Owner>>;

impl Owner {
    /// Whether a relation of this kind and direction places a resource in the owner.
    fn claims(
        &self,
        groups: &OwnershipGroups,
        relation: (wire::RelationKind, bool),
        child: i32,
        view: api::View,
    ) -> bool {
        groups
            .get(&(relation.0, relation.1, self.kind))
            .is_some_and(|children| children.contains(&child))
            && (view != api::View::Virtualization || groups_virtualization(self, child))
    }
}

/// Select roots inside a statement that must see no others, such as an existence probe.
/// It probes the owners of every candidate, so a page drops them by portions instead.
pub(super) fn root_filters(
    context: &Context,
    values: &mut HashMap<String, Value>,
    view: api::View,
    child_kinds: &[wire::AssetKind],
) -> Vec<String> {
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
    // Exclude installed devices first: most resources of a wide inventory are those.
    let mut checks = Vec::new();
    for (reverse, left, right) in [(true, "-", "->"), (false, "<-", "-")] {
        let groups = ownership_groups(Some(reverse), &[], child_kinds);
        if groups.is_empty() {
            continue;
        }
        let edges = ownership_edges(&groups, &[]);
        let owner = browse_clause(context, values, Some(reverse), &[], child_kinds);
        checks.push(format!(
            " WITH a WHERE NOT EXISTS {{ MATCH {PROBED}{left}[r:{edges}]{right}(p) WHERE {owner}{grouping} }}"
        ));
    }
    checks
}

impl Tx<'_> {
    /// The resources `entry` binds to `a` that no permitted owner claims.
    pub(super) fn unowned(
        &self,
        read: &LevelRead<'_>,
        entry: &str,
        view: api::View,
        child_kinds: &[wire::AssetKind],
    ) -> Result<Vec<Candidate>> {
        let mut candidates = self.candidates(read, entry, read.values.clone(), |_| true)?;
        let scanned = candidates.iter().filter(|c| c.readable).count() as u64;
        let relations = self.scan_relations(
            scanned * SCANNED_PER_CANDIDATE,
            &placing_relations(&ownership_groups(None, &[], child_kinds)),
        )?;
        self.drop_owned(
            read.context,
            &mut candidates,
            relations.as_deref(),
            &mut KnownOwners::new(),
            view,
            child_kinds,
        )?;
        Ok(candidates)
    }

    /// Drops the candidates claimed by owners that already claimed others. An owner of many
    /// resources is followed once instead of being found again from each of them.
    pub(super) fn drop_claimed(
        &self,
        candidates: &mut Vec<Candidate>,
        owners: &mut KnownOwners,
        view: api::View,
        child_kinds: &[wire::AssetKind],
    ) -> Result<()> {
        let unfollowed = |owner: &Owner| owner.parent && !owner.followed;
        if !owners.values().flatten().any(unfollowed) {
            return Ok(());
        }
        let mut claimed = vec![false; candidates.len()];
        let placeable: HashMap<_, _> = candidates
            .iter()
            .enumerate()
            .filter(|(_, candidate)| candidate.readable)
            .map(|(index, candidate)| (candidate.asset.as_str(), index))
            .collect();
        for reverse in [false, true] {
            let groups = ownership_groups(Some(reverse), &[], child_kinds);
            for relation in placing_relations(&groups) {
                let ends: Vec<_> = owners
                    .iter()
                    .filter_map(|(asset, owner)| Some((asset, owner.as_ref()?)))
                    .filter(|(_, owner)| {
                        unfollowed(owner) && groups.contains_key(&(relation, reverse, owner.kind))
                    })
                    .map(|(asset, _)| text(asset))
                    .collect();
                if ends.is_empty() {
                    continue;
                }
                for edge in self.follow_relations(ends, !reverse, relation)? {
                    let (child, end) = edge.child_and_owner(reverse);
                    if child != end
                        && let Some(&index) = placeable.get(child)
                        && let Some(Some(owner)) = owners.get(end)
                        && owner.claims(&groups, (relation, reverse), candidates[index].kind, view)
                    {
                        claimed[index] = true;
                    }
                }
            }
        }
        for owner in owners.values_mut().flatten() {
            owner.followed |= owner.parent;
        }
        let mut claimed = claimed.into_iter();
        candidates.retain(|_| !claimed.next().expect("one mark a candidate"));
        Ok(())
    }

    /// Drops the candidates that a permitted owner claims and marks the remaining ones that
    /// claimed any resource so far. Without `scanned`, which holds every relation that can
    /// place a resource, only the relations of the candidates are read.
    pub(super) fn drop_owned(
        &self,
        context: &Context,
        candidates: &mut Vec<Candidate>,
        scanned: Option<&[Edge]>,
        owners: &mut KnownOwners,
        view: api::View,
        child_kinds: &[wire::AssetKind],
    ) -> Result<()> {
        let mut owned = vec![false; candidates.len()];
        // Resources whose owner may be known, by identity.
        let placeable: HashMap<_, _> = candidates
            .iter()
            .enumerate()
            .filter(|(_, candidate)| candidate.readable)
            .map(|(index, candidate)| (candidate.asset.as_str(), index))
            .collect();
        for reverse in [false, true] {
            let groups = ownership_groups(Some(reverse), &[], child_kinds);
            let undecided = |index: usize, owned: &[bool]| {
                !owned[index]
                    && groups
                        .values()
                        .any(|children| children.contains(&candidates[index].kind))
            };
            let found;
            let edges = match scanned {
                Some(edges) => edges,
                None => {
                    let children = placeable
                        .iter()
                        .filter(|(_, index)| undecided(**index, &owned))
                        .map(|(asset, _)| text(*asset))
                        .collect();
                    found = self.find_relations(children, reverse, &placing_relations(&groups))?;
                    found.as_slice()
                }
            };
            let edges: Vec<_> = edges
                .iter()
                .filter_map(|edge| {
                    let (child, owner) = edge.child_and_owner(reverse);
                    let index = *placeable.get(child)?;
                    let candidate = &candidates[index];
                    (undecided(index, &owned)
                        && owner != child
                        && groups.iter().any(|((relation, _, _), children)| {
                            *relation == edge.kind && children.contains(&candidate.kind)
                        }))
                    .then_some((index, owner, edge.kind))
                })
                .collect();
            self.load_owners(context, edges.iter().map(|(_, owner, _)| *owner), owners)?;
            for (index, end, relation) in edges {
                let candidate = &candidates[index];
                let Some(Some(owner)) = owners.get_mut(end) else {
                    continue;
                };
                if owner.claims(&groups, (relation, reverse), candidate.kind, view) {
                    owned[index] = true;
                    owner.parent = true;
                }
            }
        }
        let mut owned = owned.into_iter();
        candidates.retain_mut(|candidate| {
            candidate.parent =
                matches!(owners.get(&candidate.asset), Some(Some(owner)) if owner.parent);
            !owned.next().expect("one mark a candidate")
        });
        Ok(())
    }

    /// Adds the named owners; one the caller may not see is kept as absent.
    fn load_owners<'a>(
        &self,
        context: &Context,
        assets: impl Iterator<Item = &'a str>,
        owners: &mut KnownOwners,
    ) -> Result<()> {
        let mut keys = Vec::new();
        for asset in assets {
            if !owners.contains_key(asset) {
                keys.push(text(asset));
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
                "UNWIND {keys} AS owner_key MATCH (p:OmAsset {{asset_id:owner_key}}) WHERE p.adoption={} AND {visible} RETURN p.asset_id AS asset, p.kind AS kind, ({role_visible} AND p.virtualization_role={role}) AS hypervisor",
                wire::Adoption::Adopted as i32
            ),
            values,
        )? {
            owners.insert(
                string(&row, "asset")?,
                Some(Owner {
                    kind: kind(&row)?,
                    hypervisor: row.get("hypervisor") == Some(&Value::Bool(true)),
                    parent: false,
                    followed: false,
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
