//! Resources one level below the chosen owners.
use super::{level::*, *};

/// Entries that bind the children of the owners to `a`, one for each direction of their
/// relations. The caller has already checked that the owners may be seen. A child of two
/// owners can come from both.
pub(super) fn child_sources(
    context: &Context,
    values: &mut HashMap<String, Value>,
    owners: &[(AssetRef, wire::AssetKind)],
    child_kinds: &[wire::AssetKind],
) -> Vec<String> {
    // Unreadable relations must not reveal what the owner holds.
    let owners: Vec<_> = owners
        .iter()
        .filter(|(target, kind)| context.field(*target, *kind as i32, "relations", false))
        .collect();
    if owners.is_empty() {
        return Vec::new();
    }
    let kinds: Vec<_> = owners.iter().map(|(_, kind)| *kind).collect();
    let rows = owners.iter().map(|(target, kind)| {
        Value::Map(props([
            ("asset", text(target.asset.to_string())),
            ("kind", Value::Int((*kind as i32).into())),
        ]))
    });
    let rows = parameter(values, Value::Array(rows.collect()));
    let mut sources = Vec::new();
    for (reverse, left, right) in [(true, "<-", "-"), (false, "-", "->")] {
        let groups = ownership_groups(Some(reverse), &kinds, child_kinds);
        if groups.is_empty() {
            continue;
        }
        let rules: Vec<_> = groups
            .iter()
            .map(|((relation, _, parent), children)| {
                format!(
                    "(owner.kind={parent} AND type(r)='{}' AND a.kind IN {children:?})",
                    link::edge(*relation).expect("ownership uses declared kinds")
                )
            })
            .collect();
        sources.push(format!(
            "UNWIND {rows} AS owner MATCH (p:OmAsset {{asset_id:owner.asset}}){left}[r:{}]{right}(a:OmAsset) WHERE a.asset_id<>owner.asset AND ({})",
            ownership_edges(&groups, &[]),
            rules.join(" OR ")
        ));
    }
    sources
}

/// The chosen owners whose relations the caller may read, with the rules that place
/// resources in them.
pub(super) struct Owners {
    by_asset: HashMap<String, wire::AssetKind>,
    pub(super) groups: OwnershipGroups,
}

/// Each child with the kinds its relation to an owner allows it to have.
type Children<'a> = HashMap<String, Vec<&'a [i32]>>;

impl Owners {
    pub(super) fn new(
        context: &Context,
        owners: &[(AssetRef, wire::AssetKind)],
        child_kinds: &[wire::AssetKind],
    ) -> Self {
        let by_asset: HashMap<_, _> = owners
            .iter()
            .filter(|(target, kind)| context.field(*target, *kind as i32, "relations", false))
            .map(|(target, kind)| (target.asset.to_string(), *kind))
            .collect();
        let kinds: Vec<_> = by_asset.values().copied().collect();
        let groups = if kinds.is_empty() {
            OwnershipGroups::new()
        } else {
            ownership_groups(None, &kinds, child_kinds)
        };
        Self { by_asset, groups }
    }

    fn relations(&self, reverse: bool) -> BTreeSet<wire::RelationKind> {
        self.groups
            .keys()
            .filter(|(_, direction, _)| *direction == reverse)
            .map(|(relation, _, _)| *relation)
            .collect()
    }

    fn ends(&self) -> Vec<Value> {
        self.by_asset.keys().map(text).collect()
    }

    /// Adds the children that `edges` of one direction place in these owners.
    fn place<'a>(&'a self, edges: &[Edge], reverse: bool, children: &mut Children<'a>) {
        for edge in edges {
            let (child, end) = edge.child_and_owner(reverse);
            let Some(kind) = self.by_asset.get(end) else {
                continue;
            };
            if child == end {
                continue;
            }
            if let Some(kinds) = self.groups.get(&(edge.kind, reverse, *kind as i32)) {
                children.entry(child.to_owned()).or_default().push(kinds);
            }
        }
    }
}

fn keep_children(children: &Children<'_>, candidates: &mut Vec<Candidate>) {
    candidates.retain(|candidate| {
        candidate.readable
            && children.get(&candidate.asset).is_some_and(|relations| {
                relations
                    .iter()
                    .any(|kinds| kinds.contains(&candidate.kind))
            })
    });
}

impl Tx<'_> {
    /// The permitted direct children of the owners.
    pub(super) fn owned(
        &self,
        read: &LevelRead<'_>,
        owners: &[(AssetRef, wire::AssetKind)],
        child_kinds: &[wire::AssetKind],
    ) -> Result<Vec<Candidate>> {
        let owners = Owners::new(read.context, owners, child_kinds);
        let mut children = Children::new();
        for reverse in [false, true] {
            let relations = owners.relations(reverse);
            if !relations.is_empty() {
                let edges = self.find_relations(owners.ends(), !reverse, &relations)?;
                owners.place(&edges, reverse, &mut children);
            }
        }
        let mut candidates = self.candidates_among(read, &children)?;
        keep_children(&children, &mut candidates);
        Ok(candidates)
    }

    /// Whether the owners hold so much of the inventory that its resources are better read
    /// in order and checked for these owners than found one by one from their relations.
    pub(super) fn hold_most(&self, owners: &Owners) -> Result<bool> {
        let enough =
            (usage(&self.root)?.rows[Class::Inventory as usize] / SCANNED_ROWS_PER_RESOURCE).max(1);
        let mut held = 0;
        for reverse in [false, true] {
            let relations = owners.relations(reverse);
            if !relations.is_empty() {
                held += self.count_relations(owners.ends(), !reverse, &relations, enough)?;
            }
        }
        Ok(held >= enough)
    }

    /// Drops the candidates that are not permitted direct children of the owners.
    pub(super) fn keep_owned(
        &self,
        owners: &Owners,
        candidates: &mut Vec<Candidate>,
        scanned: Option<&[Edge]>,
    ) -> Result<()> {
        let mut children = Children::new();
        for reverse in [false, true] {
            let relations = owners.relations(reverse);
            if relations.is_empty() {
                continue;
            }
            if let Some(edges) = scanned {
                owners.place(edges, reverse, &mut children);
            } else {
                let ends = candidates.iter().map(|row| text(&row.asset)).collect();
                let edges = self.find_relations(ends, reverse, &relations)?;
                owners.place(&edges, reverse, &mut children);
            }
        }
        keep_children(&children, candidates);
        Ok(())
    }
}
