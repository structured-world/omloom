use super::*;
use wire::RelationKind as R;

const MAX_EDGES: usize = 128;
const RELATIONS: &[R] = &[
    R::MemberOf,
    R::On,
    R::AssignedTo,
    R::Contains,
    R::Carries,
    R::ConnectedTo,
    R::Uses,
];
const NEIGHBOR_RELATIONS: &[R] = &[
    R::MemberOf,
    R::On,
    R::AssignedTo,
    R::Contains,
    R::HasPort,
    R::Carries,
    R::ConnectedTo,
    R::Uses,
];
const NEIGHBOR_PAGE: usize = 25;

struct NeighborRecord {
    position: String,
    item: api::Item,
    link: api::NetworkLink,
}

fn assignment_link(from: AssetRef, to: AssetRef) -> api::NetworkLink {
    api::NetworkLink {
        relation_id: format!(
            "assignment/{}/{}",
            network::identity(from),
            network::identity(to)
        ),
        from: Some(target_wire(from)),
        to: Some(target_wire(to)),
        kind: R::AssignedTo as i32,
    }
}

fn network_link(link: &Link) -> api::NetworkLink {
    api::NetworkLink {
        relation_id: link.id.to_string(),
        from: Some(target_wire(link.from)),
        to: Some(target_wire(link.to)),
        kind: link.kind as i32,
    }
}

fn neighborhood_item(context: &Context, row: &Properties) -> Result<api::Item> {
    let subject = stored::resource(row)?;
    let kind = number(row, "kind")? as i32;
    let fields = if context.field(subject, kind, "name", false) {
        row.get("name")
            .and_then(Value::as_str)
            .map(|name| wire::Field {
                name: "name".into(),
                value: Some(field::Value::Text(name.into())),
            })
            .into_iter()
            .collect()
    } else {
        Vec::new()
    };
    Ok(api::Item {
        target: Some(target_wire(subject)),
        kind,
        revision: number(row, "revision")?,
        fields,
    })
}

impl Store {
    pub(super) fn workspace_network_neighborhood(
        &self,
        context: &Context,
        mut query: api::NetworkNeighborhoodQuery,
        working: &api::WorkingContext,
    ) -> Result<api::NetworkNeighborhood> {
        if query.kinds.len() > NEIGHBOR_RELATIONS.len()
            || (query.unplaced && !query.sites.is_empty())
        {
            return Err(Error::Invalid);
        }
        let direction =
            api::NetworkDirection::try_from(query.direction).map_err(|_| Error::Invalid)?;
        let kinds = if query.kinds.is_empty() {
            NEIGHBOR_RELATIONS
                .iter()
                .map(|kind| *kind as i32)
                .collect::<Vec<_>>()
        } else {
            for kind in &query.kinds {
                if !NEIGHBOR_RELATIONS
                    .iter()
                    .any(|allowed| *allowed as i32 == *kind)
                {
                    return Err(Error::Invalid);
                }
            }
            query.kinds.clone()
        };
        let root = parse_target(query.root.as_ref())?;
        let cursor = query.cursor.take();
        let mut hash = Sha256::new();
        hash_part(&mut hash, &query.encode_to_vec());
        let mut scope = working.clone();
        scope.expected = None;
        hash_part(&mut hash, &scope.encode_to_vec());
        hash_part(&mut hash, context.actor.as_bytes());
        hash_part(&mut hash, format!("{:?}", context.grants).as_bytes());
        let fingerprint = base16ct::lower::encode_string(&hash.finalize());
        let tx = self.begin()?;
        let revision = number(&tx.root, "revision")?;
        if working
            .expected
            .is_some_and(|expected| expected != revision)
        {
            return Err(Error::Expired);
        }
        let after = cursor
            .as_deref()
            .map(|cursor| {
                assets::page_position(cursor, revision, &fingerprint, context.authority_revision)
            })
            .transpose()?
            .unwrap_or("");
        let row = tx.visible_asset(context, root)?;
        let mut root_item = neighborhood_item(context, &row)?;
        if !context.field(root, root_item.kind, "relations", false) {
            return Err(Error::Denied);
        }
        let project = api::WorkingContext {
            roots: working.roots.clone(),
            ..Default::default()
        };
        let selection = tx.selection(context, &project, false)?;
        let branch = working
            .focus
            .as_ref()
            .map(|focus| {
                let target = parse_target(Some(focus))?;
                selection.contains(target, &tx)?;
                tx.selection(
                    context,
                    &api::WorkingContext {
                        roots: vec![focus.clone()],
                        ..Default::default()
                    },
                    false,
                )
            })
            .transpose()?;
        tx.validate_sites(context, &query.sites)?;
        let rows =
            tx.neighborhood_records(context, root, root_item.kind, &kinds, direction, after)?;
        let mut peers = BTreeMap::new();
        let mut edges = Vec::new();
        let mut last = String::new();
        let more = rows.len() > NEIGHBOR_PAGE;
        for row in rows.into_iter().take(NEIGHBOR_PAGE) {
            let subject = parse_target(row.item.target.as_ref())?;
            last = row.position;
            peers.insert(subject, row.item);
            edges.push(row.link);
        }
        let subjects = std::iter::once(root)
            .chain(peers.keys().copied())
            .collect::<Vec<_>>();
        let mut admitted =
            tx.neighborhood_selection(context, &selection, &project.roots, &subjects)?;
        if let Some(branch) = &branch {
            let roots = working.focus.iter().cloned().collect::<Vec<_>>();
            let members = tx.neighborhood_selection(context, branch, &roots, &subjects)?;
            admitted.retain(|subject| members.contains(subject));
        }
        tx.retain_located(
            context,
            &query.sites,
            query.unplaced,
            &subjects,
            &mut admitted,
        )?;
        if !admitted.contains(&root) {
            return Err(Error::Denied);
        }
        // Off-page items have no inventory title context. Fetch only readable
        // fallback labels for the exact incarnations on this bounded page.
        let keys = std::iter::once((&root, &root_item))
            .chain(peers.iter())
            .filter(|(subject, item)| {
                (item.kind == wire::AssetKind::Prefix as i32
                    || item.kind == wire::AssetKind::IpAddress as i32)
                    && !item.fields.iter().any(
                        |f| matches!(&f.value, Some(field::Value::Text(name)) if !name.is_empty()),
                    )
                    && context.field(**subject, item.kind, "cidr", false)
            })
            .map(|(subject, _)| text(asset_key(*subject)))
            .collect::<Vec<_>>();
        if !keys.is_empty() {
            let labels = tx.query(
                "UNWIND $keys AS key MATCH (n:OmAsset {asset_id:key}) WHERE n.cidr IS NOT NULL RETURN {asset_id:n.asset_id,incarnation:n.incarnation,cidr:n.cidr} AS p",
                params([("keys", Value::Array(keys))]),
            )?;
            for label in labels {
                let subject = stored::resource(&label)?;
                let item = if subject == root {
                    &mut root_item
                } else {
                    peers.get_mut(&subject).ok_or(Error::Corrupt)?
                };
                item.fields.push(wire::Field {
                    name: "cidr".into(),
                    value: Some(field::Value::Text(string(&label, "cidr")?)),
                });
            }
        }
        let cable_ends = if root_item.kind == wire::AssetKind::Cable as i32 {
            match tx.cable_ends(
                context,
                api::PhysicalCableEnds {
                    cable: Some(target_wire(root)),
                    after: None,
                },
                &project,
            ) {
                Ok((ends, next)) => Some(api::NetworkCableEnds {
                    ends,
                    more: next.is_some(),
                }),
                Err(Error::Denied) => None,
                Err(error) => return Err(error),
            }
        } else {
            None
        };
        let result = api::NetworkNeighborhood {
            root: Some(root_item),
            neighbors: peers
                .into_iter()
                .map(|(subject, item)| api::NetworkNeighbor {
                    item: Some(item),
                    outside_scope: !admitted.contains(&subject),
                })
                .collect(),
            edges,
            next: more.then(|| {
                format!(
                    "{revision}:{fingerprint}:{}:{last}",
                    context.authority_revision
                )
            }),
            revision,
            cable_ends,
        };
        if result.encoded_len() + 8 > MAX_REPLY_BYTES {
            return Err(Error::Limit);
        }
        tx.commit()?;
        Ok(result)
    }
}

impl Tx<'_> {
    fn neighborhood_records(
        &self,
        context: &Context,
        root: AssetRef,
        kind: i32,
        kinds: &[i32],
        direction: api::NetworkDirection,
        after: &str,
    ) -> Result<Vec<NeighborRecord>> {
        let stages = ["relation/", "assignment-owner/", "assignment-alias/"];
        let start = if after.is_empty() {
            0
        } else {
            stages
                .iter()
                .position(|prefix| after.starts_with(prefix))
                .ok_or(Error::Invalid)?
        };
        let mut rows = Vec::new();
        if start == 0 {
            let mut values = HashMap::new();
            let permitted =
                assets::visible_clause_for(context, Some("relations"), &mut values, "a");
            let permitted = format!(
                "a.adoption={} AND {permitted}",
                wire::Adoption::Adopted as i32
            );
            let conditions = [
                (direction != api::NetworkDirection::Incoming).then(|| permitted.clone()),
                (direction != api::NetworkDirection::Outgoing).then_some(permitted),
            ];
            let kinds = kinds
                .iter()
                .map(|kind| R::try_from(*kind).map_err(|_| Error::Invalid))
                .collect::<Result<Vec<_>>>()?;
            let after = after.strip_prefix(stages[0]).unwrap_or_default();
            for (link, peer) in self.adjacent(
                root,
                &kinds,
                conditions,
                "{asset_id:a.asset_id,incarnation:a.incarnation,kind:a.kind,revision:a.revision,name:a.name}",
                &values,
                (after, NEIGHBOR_PAGE + 1),
            )? {
                rows.push(NeighborRecord {
                    position: format!("relation/{}", link.id),
                    item: neighborhood_item(context, &peer)?,
                    link: network_link(&link),
                });
            }
        }
        if kinds.contains(&(R::AssignedTo as i32)) {
            for (index, prefix) in stages.iter().enumerate().skip(start.max(1)) {
                let remaining = NEIGHBOR_PAGE + 1 - rows.len();
                if remaining == 0 {
                    break;
                }
                let after = if index == start {
                    after.strip_prefix(prefix).ok_or(Error::Invalid)?
                } else {
                    ""
                };
                rows.extend(self.neighborhood_assignment_records(
                    context,
                    (root, kind),
                    direction,
                    index == 2,
                    after,
                    remaining,
                )?);
            }
        }
        Ok(rows)
    }

    // Configured membership is owned by network allocation, and uses the same
    // stable assignment identity as the ordinary page projection.
    fn neighborhood_assignment_records(
        &self,
        context: &Context,
        subject: (AssetRef, i32),
        direction: api::NetworkDirection,
        aliases: bool,
        after: &str,
        limit: usize,
    ) -> Result<Vec<NeighborRecord>> {
        use api::NetworkDirection as D;
        use wire::AssetKind as K;
        let (root, kind) = subject;
        let mut values = HashMap::new();
        let permitted = assets::visible_clause_for(context, Some("relations"), &mut values, "a");
        let network = assets::visible_clause_for(context, Some("network"), &mut values, "a");
        let mut filters = format!(
            "a.asset_id>$after AND a.adoption={} AND {permitted}",
            wire::Adoption::Adopted as i32
        );
        let entry = match K::try_from(kind).map_err(|_| Error::Corrupt)? {
            K::IpAddress | K::AddressGroup
                if !aliases
                    && direction != D::Incoming
                    && context.field(root, kind, "network", false) =>
            {
                let owner = if kind == K::IpAddress as i32 {
                    let Some(allocation) = self.network_facts(root)? else {
                        return Ok(Vec::new());
                    };
                    ipam::group_of(&allocation)?.unwrap_or(root)
                } else {
                    root
                };
                if owner != root {
                    if !context.field(owner, K::AddressGroup as i32, "network", false) {
                        return Ok(Vec::new());
                    }
                    match self.visible_asset(context, owner) {
                        Ok(row) if number(&row, "kind")? == K::AddressGroup as u64 => (),
                        Ok(_) | Err(Error::Denied | Error::Missing | Error::Conflict) => {
                            return Ok(Vec::new());
                        }
                        Err(error) => return Err(error),
                    }
                }
                values.insert("owner".into(), text(owner.asset.to_string()));
                filters.push_str(&format!(" AND a.kind={}", K::Interface as i32));
                "MATCH (m:OmAddressParticipant {owner_id:$owner}) MATCH (a:OmAsset {asset_id:m.asset_id}) WHERE a.incarnation=m.incarnation".to_owned()
            }
            K::Interface if direction != D::Outgoing => {
                values.insert("asset".into(), text(root.asset.to_string()));
                values.insert("incarnation".into(), text(root.incarnation.to_string()));
                filters.push_str(&format!(
                    " AND {network} AND a.kind IN [{},{}]",
                    K::IpAddress as i32,
                    K::AddressGroup as i32
                ));
                let members = "MATCH (m:OmAddressParticipant {asset_id:$asset}) WHERE m.incarnation=$incarnation";
                if aliases {
                    let group_visible =
                        assets::visible_clause_for(context, Some("network"), &mut values, "gasset");
                    format!(
                        "{members} MATCH (gasset:OmAsset {{asset_id:m.owner_id}}) WHERE gasset.incarnation=m.owner_incarnation AND gasset.kind={} AND gasset.adoption={} AND {group_visible} MATCH (a:OmIpAddress {{group_id:m.owner_id}})",
                        K::AddressGroup as i32,
                        wire::Adoption::Adopted as i32
                    )
                } else {
                    format!(
                        "{members} MATCH (a:OmAsset {{asset_id:m.owner_id}}) WHERE a.incarnation=m.owner_incarnation"
                    )
                }
            }
            _ => return Ok(Vec::new()),
        };
        values.insert("after".into(), text(after));
        let rows = self.raw(&format!("{entry} WITH a WHERE {filters} RETURN DISTINCT a.asset_id AS key, {{asset_id:a.asset_id,incarnation:a.incarnation,kind:a.kind,revision:a.revision,name:a.name}} AS p ORDER BY key LIMIT {limit}"), values)?;
        let stage = if aliases {
            "assignment-alias/"
        } else {
            "assignment-owner/"
        };
        let mut result = Vec::with_capacity(rows.len());
        for mut row in rows {
            let position = format!("{stage}{}", string(&row, "key")?);
            let Some(Value::Map(peer)) = row.remove("p") else {
                return Err(Error::Corrupt);
            };
            let item = neighborhood_item(context, &peer)?;
            let other = parse_target(item.target.as_ref())?;
            let link = if kind == K::Interface as i32 {
                assignment_link(other, root)
            } else {
                assignment_link(root, other)
            };
            result.push(NeighborRecord {
                position,
                item,
                link,
            });
        }
        Ok(result)
    }
    fn neighborhood_selection(
        &self,
        context: &Context,
        selection: &working::Selection<'_>,
        roots: &[wire::AssetRef],
        subjects: &[AssetRef],
    ) -> Result<BTreeSet<AssetRef>> {
        if roots.is_empty() {
            return Ok(subjects.iter().copied().collect());
        }
        let mut members = self.owned_focuses(context, roots, subjects)?;
        if !selection.networks.is_empty() {
            // Namespace and prefix containment have their own typed selection rules.
            let others = subjects.iter().filter(|subject| !members.contains(subject));
            let rows = self.resources_by_id(others.copied())?;
            members.extend(selection.held_by_networks(rows.values(), self)?);
        }
        Ok(members)
    }

    /// Keeps the admitted subjects that are at the selected sites, or at no known site.
    fn retain_located(
        &self,
        context: &Context,
        sites: &[wire::AssetRef],
        unplaced: bool,
        subjects: &[AssetRef],
        admitted: &mut BTreeSet<AssetRef>,
    ) -> Result<()> {
        if !sites.is_empty() {
            let members = self.owned_focuses(context, sites, subjects)?;
            admitted.retain(|subject| members.contains(subject));
        } else if unplaced {
            let keys = subjects
                .iter()
                .map(|subject| text(asset_key(*subject)))
                .collect();
            let values = HashMap::from([("keys".into(), Value::Array(keys))]);
            let unplaced = self.unplaced_candidates(
                context,
                &["UNWIND $keys AS key MATCH (a:OmAsset {asset_id:key})".into()],
                &values,
            )?;
            admitted.retain(|subject| unplaced.contains(&asset_key(*subject)));
        }
        Ok(())
    }

    /// Which of these visible resources the scope holds. The way leads up from the resources,
    /// so that the width of the scope costs nothing and sets no limit.
    pub(super) fn held_by_scope(
        &self,
        context: &Context,
        scope: &api::WorkingScope,
        rows: &[Properties],
    ) -> Result<BTreeSet<AssetRef>> {
        let working = api::WorkingContext {
            roots: scope.roots.clone(),
            ..Default::default()
        };
        let selection = self.selection(context, &working, false)?;
        if let Some(network) = &scope.network {
            self.validate_sites(context, &network.sites)?;
        }
        let mut held = BTreeSet::new();
        let mut batches = vec![rows];
        while let Some(batch) = batches.pop() {
            match self.held_together(context, &selection, scope, batch) {
                // The ways up from many resources can exceed the budget of one reading
                // without any single resource exceeding it.
                Err(Error::Limit) if batch.len() > 1 => {
                    let (first, second) = batch.split_at(batch.len() / 2);
                    batches.extend([first, second]);
                }
                result => held.extend(result?),
            }
        }
        Ok(held)
    }
    fn held_together(
        &self,
        context: &Context,
        selection: &working::Selection<'_>,
        scope: &api::WorkingScope,
        rows: &[Properties],
    ) -> Result<BTreeSet<AssetRef>> {
        let subjects = rows
            .iter()
            .map(stored::resource)
            .collect::<Result<Vec<_>>>()?;
        let mut held = if scope.roots.is_empty() {
            subjects.iter().copied().collect()
        } else {
            self.owned_focuses(context, &scope.roots, &subjects)?
        };
        if !selection.networks.is_empty() {
            let others = subjects.iter().zip(rows);
            let others = others.filter(|(subject, _)| !held.contains(subject));
            let networked = selection.held_by_networks(others.map(|(_, row)| row), self)?;
            held.extend(networked);
        }
        if let Some(network) = &scope.network {
            self.retain_located(
                context,
                &network.sites,
                network.unplaced,
                &subjects,
                &mut held,
            )?;
        }
        Ok(held)
    }
    /// Project configured participants by exact membership keys, without expanding other interfaces.
    fn topology_assignments(
        &self,
        context: &Context,
        items: &[api::Item],
    ) -> Result<Vec<api::NetworkLink>> {
        use wire::AssetKind as K;
        let mut owners = Vec::new();
        let mut interfaces = Vec::new();
        let mut addresses = Vec::new();
        for item in items {
            let target = parse_target(item.target.as_ref())?;
            if !context.field(target, item.kind, "relations", false) {
                continue;
            }
            match K::try_from(item.kind) {
                Ok(K::Interface) => interfaces.push(target),
                Ok(K::IpAddress | K::AddressGroup)
                    if context.field(target, item.kind, "network", false) =>
                {
                    if item.kind == K::IpAddress as i32 {
                        addresses.push(target);
                    } else {
                        owners.push((target, target));
                    }
                }
                _ => {}
            }
        }
        if interfaces.is_empty() || (owners.is_empty() && addresses.is_empty()) {
            return Ok(Vec::new());
        }
        if !addresses.is_empty() {
            let rows = self.resources_by_id(addresses)?;
            let mut groups = BTreeSet::new();
            let mut assignments = Vec::with_capacity(rows.len());
            for row in rows.values() {
                let address = stored::resource(row)?;
                let owner = ipam::group_of(row)?.unwrap_or(address);
                if owner != address {
                    if !context.field(owner, K::AddressGroup as i32, "network", false) {
                        continue;
                    }
                    groups.insert(owner);
                }
                assignments.push((address, owner));
            }
            if !groups.is_empty() {
                // Many addresses can share an owner. Read only the state needed for validation.
                let rows = self.raw(
                    "UNWIND $keys AS key MATCH (n:OmAsset {asset_id:key})
                     RETURN n.asset_id AS asset_id, n.incarnation AS incarnation, n.adoption AS adoption",
                    [(
                        "keys".into(),
                        Value::Array(groups.iter().map(|&group| text(asset_key(group))).collect()),
                    )]
                    .into(),
                )?;
                if rows.len() != groups.len() {
                    return Err(Error::Missing);
                }
                for row in rows {
                    let group = stored::resource(&row)?;
                    if !groups.contains(&group) {
                        return Err(Error::Conflict);
                    }
                    if number(&row, "adoption")? != wire::Adoption::Adopted as u64 {
                        groups.remove(&group);
                    }
                }
            }
            owners.extend(
                assignments
                    .into_iter()
                    .filter(|&(address, owner)| address == owner || groups.contains(&owner)),
            );
        }
        let pairs: Vec<_> = owners
            .iter()
            .flat_map(|&(address, owner)| {
                interfaces.iter().map(move |&interface| {
                    (address, interface, ipam::participant_id(owner, interface))
                })
            })
            .collect();
        let keys: BTreeSet<_> = pairs.iter().map(|(_, _, key)| key.as_str()).collect();
        if keys.is_empty() {
            return Ok(Vec::new());
        }
        let rows = self.raw(
            "UNWIND $keys AS key MATCH (n:OmAddressParticipant {participant_id:key}) RETURN n.participant_id AS key",
            [(
                "keys".into(),
                Value::Array(keys.into_iter().map(text).collect()),
            )]
            .into(),
        )?;
        let existing = rows
            .iter()
            .map(|row| row.get("key").and_then(Value::as_str).ok_or(Error::Corrupt))
            .collect::<Result<BTreeSet<_>>>()?;
        Ok(pairs
            .into_iter()
            .filter(|(_, _, key)| existing.contains(key.as_str()))
            .take(MAX_EDGES + 1)
            .map(|(from, to, _)| assignment_link(from, to))
            .collect())
    }

    pub(super) fn validate_sites(&self, context: &Context, sites: &[wire::AssetRef]) -> Result<()> {
        if sites.len() > 16 {
            return Err(Error::Limit);
        }
        for site in sites {
            let target = parse_target(Some(site))?;
            let row = self.visible_asset(context, target)?;
            if number(&row, "kind")? != wire::AssetKind::Site as u64 {
                return Err(Error::Invalid);
            }
        }
        Ok(())
    }

    /// Search upward only from candidates admitted by the other view filters.
    pub(super) fn unplaced_candidates(
        &self,
        context: &Context,
        bases: &[String],
        values: &HashMap<String, Value>,
    ) -> Result<BTreeSet<String>> {
        const CANDIDATES: usize = 4096;
        const ANCESTORS: usize = 8192;
        const BATCH: usize = 128;
        const BATCH_EDGES: usize = 2048;
        let site = wire::AssetKind::Site as i32;
        let mut candidates = BTreeSet::new();
        let mut located = BTreeSet::new();
        for base in bases {
            let rows = self.raw(
                &format!("{base} RETURN DISTINCT a.asset_id AS asset_id, a.incarnation AS incarnation, a.kind AS kind LIMIT {}", CANDIDATES + 1),
                values.clone(),
            )?;
            for row in rows {
                let subject = stored::resource(&row)?;
                let key = asset_key(subject);
                if number(&row, "kind")? == site as u64
                    && context.field(subject, site, "relations", false)
                {
                    located.insert(key.clone());
                }
                candidates.insert(key);
                if candidates.len() > CANDIDATES {
                    return Err(Error::Limit);
                }
            }
        }
        let mut visited = candidates.clone();
        let mut queue: Vec<_> = candidates.difference(&located).cloned().collect();
        let mut children = BTreeMap::<String, BTreeSet<String>>::new();
        let mut work = 0;
        while !queue.is_empty() {
            let start = queue.len() - queue.len().min(BATCH);
            let keys = queue.split_off(start);
            for reverse in [false, true] {
                let mut values = HashMap::new();
                let owned = assets::browse_clause(context, &mut values, Some(reverse), &[], &[]);
                let path = assets::ownership_match(false, reverse, &[]);
                values.insert("keys".into(), Value::Array(keys.iter().map(text).collect()));
                let rows = self.raw(&format!(
                    "UNWIND $keys AS key {path} WHERE {owned} RETURN DISTINCT key AS child,p.asset_id AS parent,p.kind AS kind LIMIT {}", BATCH_EDGES + 1
                ), values)?;
                if rows.len() > BATCH_EDGES {
                    return Err(Error::Limit);
                }
                work += rows.len();
                if work > ANCESTORS {
                    return Err(Error::Limit);
                }
                for row in rows {
                    let parent = string(&row, "parent")?;
                    children
                        .entry(parent.clone())
                        .or_default()
                        .insert(string(&row, "child")?);
                    if number(&row, "kind")? == site as u64 {
                        located.insert(parent);
                    } else if visited.insert(parent.clone()) {
                        queue.push(parent);
                    }
                }
            }
        }
        let mut queue: Vec<_> = located.iter().cloned().collect();
        while let Some(parent) = queue.pop() {
            if let Some(descendants) = children.remove(&parent) {
                for child in descendants {
                    if located.insert(child.clone()) {
                        queue.push(child);
                    }
                }
            }
        }
        candidates.retain(|key| !located.contains(key));
        Ok(candidates)
    }

    pub(super) fn network_topology(
        &self,
        context: &Context,
        items: &[api::Item],
        available_bytes: usize,
    ) -> Result<api::NetworkTopology> {
        let mut authorized = Vec::with_capacity(items.len());
        for item in items {
            let target = parse_target(item.target.as_ref())?;
            if context.field(target, item.kind, "relations", false) {
                authorized.push(text(asset_key(target)));
            }
        }
        let mut topology = api::NetworkTopology::default();
        // Entering from the end that has few relations keeps the adjacency of a hub
        // outside the page out of the read.
        let (by_object, by_subject): (Vec<_>, Vec<_>) = RELATIONS
            .iter()
            .copied()
            .partition(|kind| link::object_is_leaf(*kind));
        let mut links = Vec::new();
        if !authorized.is_empty() {
            for pattern in [
                format!(
                    "(o:OmAsset {{asset_id:item}})<-[r:{}]-(s:OmAsset) WHERE s.asset_id IN $items",
                    link::edges(&by_object)
                ),
                format!(
                    "(s:OmAsset {{asset_id:item}})-[r:{}]->(o:OmAsset) WHERE o.asset_id IN $items",
                    link::edges(&by_subject)
                ),
            ] {
                links.extend(self.query(
                    &format!(
                        "UNWIND $items AS item MATCH {pattern} RETURN {FACTS} AS p, r.relation_id AS ordering ORDER BY ordering LIMIT $limit"
                    ),
                    params([
                        ("items", Value::Array(authorized.clone())),
                        ("limit", Value::Int((MAX_EDGES + 1) as i64)),
                    ]),
                )?);
            }
        }
        let mut links = links.iter().map(Link::read).collect::<Result<Vec<_>>>()?;
        links.sort_unstable_by_key(|link| link.id);
        links.truncate(MAX_EDGES + 1);
        let mut edges: Vec<_> = links.iter().map(network_link).collect();
        if edges.len() <= MAX_EDGES {
            edges.extend(self.topology_assignments(context, items)?);
        }
        let mut remaining = available_bytes;
        for edge in edges {
            let size = edge.encoded_len();
            let bytes = 1 + prost::length_delimiter_len(size) + size;
            if topology.edges.len() == MAX_EDGES || bytes > remaining {
                topology.more_edges = true;
                break;
            }
            remaining -= bytes;
            topology.edges.push(edge);
        }
        Ok(topology)
    }
}
