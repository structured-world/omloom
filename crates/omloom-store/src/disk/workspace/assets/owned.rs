//! Resources one level below the chosen owners.
use super::{level::*, *};

/// Entries that bind the children of the owners to `a`, one for each kind of their
/// relations: a statement that has to tell the kinds apart reads every relation as well as
/// the child. The caller has already checked that the owners may be seen. A child of two
/// owners can come from several. Each entry ends in a condition that may be continued.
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
    let mut keys = owners
        .iter()
        .map(|(target, _)| text(target.asset.to_string()));
    // Every child carries an unwound key along, which a single owner does not need.
    let owner = if owners.len() == 1 {
        let key = parameter(values, keys.next().expect("one owner"));
        format!("MATCH (p:OmAsset {{asset_id:{key}}})")
    } else {
        let keys = parameter(values, Value::Array(keys.collect()));
        format!("UNWIND {keys} AS owner_key MATCH (p:OmAsset {{asset_id:owner_key}})")
    };
    let mut sources = Vec::new();
    for (reverse, left, right) in [(true, "<-", "-"), (false, "-", "->")] {
        let groups = ownership_groups(Some(reverse), &kinds, child_kinds);
        for relation in placing_relations(&groups) {
            let rules: Vec<_> = groups
                .iter()
                .filter(|((placing, _, _), _)| *placing == relation)
                .map(|((_, _, parent), children)| {
                    format!("(p.kind={parent} AND a.kind IN {children:?})")
                })
                .collect();
            sources.push(format!(
                "{owner}{left}[:{}]{right}(a:OmAsset) WHERE a.asset_id<>p.asset_id AND ({})",
                link::edges(&[relation]),
                rules.join(" OR ")
            ));
        }
    }
    sources
}

/// The chosen owners whose relations the caller may read, with the rules that place
/// resources in them.
pub(super) struct Owners {
    by_asset: HashMap<String, wire::AssetKind>,
    groups: OwnershipGroups,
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
}
