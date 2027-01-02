use super::*;

/// Relations read in one step around the rows of a page, and resources reached in all steps.
pub(super) const MAX_CONTEXT: usize = 2048;

pub(super) fn local_address(address: std::net::IpAddr) -> bool {
    match address {
        std::net::IpAddr::V4(ip) => ip.is_loopback() || ip.is_link_local() || ip.is_unspecified(),
        std::net::IpAddr::V6(ip) => {
            ip.is_loopback()
                || ip.is_unicast_link_local()
                || ip.is_unspecified()
                || ip
                    .to_ipv4_mapped()
                    .is_some_and(|v| v.is_loopback() || v.is_link_local())
        }
    }
}

impl Tx<'_> {
    fn assigned_addresses(
        &self,
        context: &Context,
        interfaces: &BTreeSet<AssetRef>,
        owners: &BTreeMap<AssetRef, BTreeSet<AssetRef>>,
        by_owner: &mut BTreeMap<AssetRef, BTreeSet<String>>,
    ) -> Result<()> {
        let ids: BTreeSet<_> = interfaces
            .iter()
            .filter(|t| {
                context.field(**t, wire::AssetKind::Interface as i32, "network", false)
                    && context.field(**t, wire::AssetKind::Interface as i32, "relations", false)
            })
            .map(|t| t.asset.to_string())
            .collect();
        if ids.is_empty() {
            return Ok(());
        }
        // Use the actual membership rows, with one indexed batch for displayed interfaces.
        let members = self.query(
            "UNWIND $ids AS id MATCH (m:OmAddressParticipant {asset_id:id}) RETURN properties(m) AS p LIMIT 2049",
            params([("ids", Value::Array(ids.iter().map(text).collect()))]),
        )?;
        if members.len() > MAX_CONTEXT {
            return Err(Error::Limit);
        }
        let mut memberships: BTreeMap<AssetRef, BTreeSet<AssetRef>> = BTreeMap::new();
        for member in members {
            let interface = stored::resource(&member)?;
            if interfaces.contains(&interface) {
                let owner = ipam::participant_owner(&member)?;
                memberships.entry(owner).or_default().insert(interface);
            }
        }
        if memberships.is_empty() {
            return Ok(());
        }
        let roots = self.query(
            "UNWIND $keys AS key MATCH (n:OmAsset {asset_id:key}) RETURN properties(n) AS p LIMIT 2049",
            params([(
                "keys",
                Value::Array(memberships.keys().map(|t| text(asset_key(*t))).collect()),
            )]),
        )?;
        let mut addresses = Vec::new();
        let mut groups = Vec::new();
        for root in roots {
            let owner = stored::resource(&root)?;
            let kind = number(&root, "kind")? as i32;
            if number(&root, "adoption")? != wire::Adoption::Adopted as u64
                || !context.field(owner, kind, "network", false)
                || !context.field(owner, kind, "relations", false)
            {
                continue;
            }
            if kind == wire::AssetKind::AddressGroup as i32 {
                groups.push(text(owner.asset.to_string()));
            } else if kind == wire::AssetKind::IpAddress as i32
                && context.field(owner, kind, "cidr", false)
            {
                addresses.push(root);
            }
        }
        if !groups.is_empty() {
            let mut values = HashMap::from([("groups".into(), Value::Array(groups))]);
            let visible = ["cidr", "network", "relations"]
                .map(|field| assets::visible_clause_for(context, Some(field), &mut values, "a"))
                .join(" AND ");
            let shared = self.query(
                &format!("UNWIND $groups AS shared MATCH (a:OmIpAddress {{group_id:shared}}) WHERE a.adoption={} AND {visible} RETURN properties(a) AS p LIMIT 2049", wire::Adoption::Adopted as i32),
                Some(values),
            )?;
            if shared.len() > MAX_CONTEXT {
                return Err(Error::Limit);
            }
            addresses.extend(shared);
        }
        let mut attached = 0;
        for row in addresses {
            let holder = match ipam::group_of(&row)? {
                Some(group) => group,
                None => stored::resource(&row)?,
            };
            let cidr: ipnet::IpNet = string(&row, "cidr")?.parse().map_err(|_| Error::Corrupt)?;
            if local_address(cidr.addr()) {
                continue;
            }
            for interface in memberships.get(&holder).into_iter().flatten() {
                if attached == MAX_CONTEXT {
                    return Err(Error::Limit);
                }
                attached += 1;
                for owner in owners.get(interface).into_iter().flatten() {
                    by_owner
                        .entry(*owner)
                        .or_default()
                        .insert(cidr.addr().to_string());
                }
            }
        }
        Ok(())
    }

    pub(super) fn context_edges(
        &self,
        context: &Context,
        keys: &BTreeSet<String>,
        children: bool,
    ) -> Result<Vec<(Properties, Properties, wire::Relation)>> {
        if keys.is_empty() {
            return Ok(Vec::new());
        }
        if keys.len() > MAX_CONTEXT {
            return Err(Error::Limit);
        }
        let mut rows = Vec::new();
        for reverse in [false, true] {
            let mut values = HashMap::new();
            let owned = assets::ownership_clause(Some(reverse), &[], &[]);
            let mut other: &[wire::RelationKind] = &[];
            let assigned = if children && reverse {
                other = &[wire::RelationKind::AssignedTo];
                format!(
                    "(p.kind={} AND a.kind={} AND type(r)='ASSIGNED_TO')",
                    wire::AssetKind::Interface as i32,
                    wire::AssetKind::IpAddress as i32
                )
            } else {
                "false".into()
            };
            let parent_visible =
                assets::visible_clause_for(context, Some("relations"), &mut values, "p");
            let child_visible =
                assets::visible_clause_for(context, Some("relations"), &mut values, "a");
            let name = if children {
                "true".into()
            } else {
                assets::visible_clause_for(context, Some("name"), &mut values, "p")
            };
            let carrier = if children {
                "true"
            } else {
                "type(r)<>'CARRIES'"
            };
            let relation = if reverse {
                link::facts_between("a", "p")
            } else {
                link::facts_between("p", "a")
            };
            values.insert("keys".into(), Value::Array(keys.iter().map(text).collect()));
            let path = assets::ownership_match(children, reverse, other);
            let (root, other) = if children { ("p", "a") } else { ("a", "p") };
            rows.extend(self.raw(&format!("UNWIND $keys AS key {path} WHERE p.asset_id<>a.asset_id AND p.adoption={} AND a.adoption={} AND {parent_visible} AND {child_visible} AND {name} AND {carrier} AND ({owned} OR {assigned}) RETURN properties({root}) AS a, properties({other}) AS b, {relation} AS r LIMIT 2049",wire::Adoption::Adopted as i32,wire::Adoption::Adopted as i32),values)?);
            if rows.len() > MAX_CONTEXT {
                return Err(Error::Limit);
            }
        }
        let mut result = Vec::new();
        for mut row in rows {
            let (Some(Value::Map(a)), Some(Value::Map(b)), Some(Value::Map(r))) =
                (row.remove("a"), row.remove("b"), row.remove("r"))
            else {
                return Err(Error::Corrupt);
            };
            let relation = Link::read(&r)?.wire();
            let (parent, child) = if children { (&a, &b) } else { (&b, &a) };
            let parent_ref = stored::resource(parent)?;
            let parent_kind = wire::AssetKind::try_from(number(parent, "kind")? as i32)
                .map_err(|_| Error::Corrupt)?;
            let child_kind = wire::AssetKind::try_from(number(child, "kind")? as i32)
                .map_err(|_| Error::Corrupt)?;
            let from = parse_target(relation.from.as_ref())?;
            let to = parse_target(relation.to.as_ref())?;
            let owned =
                working::refines(parent_ref, parent_kind, child_kind, relation.kind, from, to);
            let assigned = children
                && parent_kind == wire::AssetKind::Interface
                && child_kind == wire::AssetKind::IpAddress
                && relation.kind == wire::RelationKind::AssignedTo as i32
                && to == parent_ref;
            if owned || assigned {
                result.push((a, b, relation));
            }
        }
        Ok(result)
    }

    pub(super) fn item_contexts(
        &self,
        context: &Context,
        rows: &[Properties],
        query: &api::Query,
    ) -> Result<Vec<api::ItemContext>> {
        let stops: BTreeSet<_> = query
            .roots
            .iter()
            .chain(query.focus.iter())
            .map(|r| parse_target(Some(r)))
            .collect::<Result<_>>()?;
        let mut reached = rows
            .iter()
            .map(stored::resource)
            .collect::<Result<BTreeSet<_>>>()?;
        let mut shown = BTreeMap::new();
        let mut parents: BTreeMap<AssetRef, BTreeSet<AssetRef>> = BTreeMap::new();
        let mut frontier: BTreeSet<_> = reached.iter().map(|t| asset_key(*t)).collect();
        // Six owners up to a host, then the places around it.
        for _ in 0..12 {
            let mut next = BTreeSet::new();
            for (child, parent, _) in self.context_edges(context, &frontier, false)? {
                let c = stored::resource(&child)?;
                let p = stored::resource(&parent)?;
                let ck = number(&child, "kind")? as i32;
                let pk = number(&parent, "kind")? as i32;
                if stops.contains(&c)
                    || !context.field(c, ck, "relations", false)
                    || !context.field(p, pk, "name", false)
                    || !context.field(p, pk, "relations", false)
                    || number(&parent, "adoption")? != wire::Adoption::Adopted as u64
                {
                    continue;
                }
                parents.entry(c).or_default().insert(p);
                if let std::collections::btree_map::Entry::Vacant(entry) = shown.entry(p) {
                    entry.insert(related(p, &parent)?);
                }
                if reached.insert(p) && !stops.contains(&p) {
                    next.insert(asset_key(p));
                }
            }
            if reached.len() > MAX_CONTEXT {
                return Err(Error::Limit);
            }
            frontier = next;
            if frontier.is_empty() {
                break;
            }
        }
        // Address hints belong only to displayed services/interfaces, never their ancestors.
        let roots: Vec<_> = rows.iter().filter(|r|matches!(number(r,"kind").ok(),Some(n) if [wire::AssetKind::Service as u64,wire::AssetKind::Interface as u64].contains(&n))).map(stored::resource).collect::<Result<_>>()?;
        let mut owners: BTreeMap<AssetRef, BTreeSet<AssetRef>> =
            roots.iter().map(|r| (*r, BTreeSet::from([*r]))).collect();
        let mut frontier: BTreeSet<_> = roots.iter().map(|r| asset_key(*r)).collect();
        let mut address_nodes = BTreeMap::new();
        let mut interfaces: BTreeSet<_> = rows
            .iter()
            .filter(|r| number(r, "kind").ok() == Some(wire::AssetKind::Interface as u64))
            .map(stored::resource)
            .collect::<Result<_>>()?;
        for _ in 0..3 {
            let mut next = BTreeSet::new();
            for (parent, child, _) in self.context_edges(context, &frontier, true)? {
                let p = stored::resource(&parent)?;
                let c = stored::resource(&child)?;
                let pk = number(&parent, "kind")? as i32;
                let ck = number(&child, "kind")? as i32;
                if !context.field(p, pk, "relations", false)
                    || !context.field(c, ck, "relations", false)
                    || number(&child, "adoption")? != wire::Adoption::Adopted as u64
                {
                    continue;
                }
                if ![
                    wire::AssetKind::SoftwareInstallation as i32,
                    wire::AssetKind::Interface as i32,
                    wire::AssetKind::AddressReference as i32,
                    wire::AssetKind::IpAddress as i32,
                ]
                .contains(&ck)
                {
                    continue;
                }
                let inherited: Vec<_> = owners.get(&p).into_iter().flatten().copied().collect();
                let entry = owners.entry(c).or_default();
                entry.extend(inherited);
                if ck == wire::AssetKind::Interface as i32 {
                    interfaces.insert(c);
                }
                if ck == wire::AssetKind::AddressReference as i32
                    || ck == wire::AssetKind::IpAddress as i32
                {
                    address_nodes.insert(c, child);
                } else {
                    next.insert(asset_key(c));
                }
            }
            if owners.len() > MAX_CONTEXT {
                return Err(Error::Limit);
            }
            frontier = next;
            if frontier.is_empty() {
                break;
            }
        }
        let mut by_owner: BTreeMap<AssetRef, BTreeSet<String>> = BTreeMap::new();
        self.assigned_addresses(context, &interfaces, &owners, &mut by_owner)?;
        for (a, row) in address_nodes {
            if !resource::of_row(&row)?.holds_facts(&row) {
                continue;
            }
            let k = number(&row, "kind")? as i32;
            let field = if k == wire::AssetKind::AddressReference as i32 {
                "address"
            } else {
                "cidr"
            };
            if !context.field(a, k, field, false) {
                continue;
            }
            // A contact destination is not a local interface address; its fact remains in inventory.
            if k == wire::AssetKind::AddressReference as i32
                && (!context.field(a, k, "meaning", false)
                    || row.get("meaning").and_then(Value::as_str)
                        == Some(api::AddressMeaning::Destination.as_str_name()))
            {
                continue;
            }
            let literal = string(&row, field)?;
            let ip = literal
                .split('/')
                .next()
                .ok_or(Error::Corrupt)?
                .parse()
                .map_err(|_| Error::Corrupt)?;
            if local_address(ip) {
                continue;
            }
            for owner in owners.get(&a).into_iter().flatten() {
                by_owner.entry(*owner).or_default().insert(ip.to_string());
            }
        }
        if !interfaces.is_empty() {
            let keys = interfaces
                .iter()
                .map(|interface| text(interface.asset.to_string()))
                .collect();
            let rows = self.query("UNWIND $keys AS key MATCH (n:OmInterfaceAddress {asset_id:key}) RETURN properties(n) AS p LIMIT 2049",params([("keys",Value::Array(keys))]))?;
            if rows.len() > MAX_CONTEXT {
                return Err(Error::Limit);
            }
            for row in rows {
                let interface = &stored::resource(&row)?;
                if !interfaces.contains(interface)
                    || !context.field(
                        *interface,
                        wire::AssetKind::Interface as i32,
                        "current_addresses",
                        false,
                    )
                {
                    continue;
                }
                let address = api::CurrentAddress::decode(binary(&row, "payload")?)
                    .map_err(|_| Error::Corrupt)?;
                if address.state == api::AddressState::Deprecated as i32 {
                    continue;
                }
                for owner in owners.get(interface).into_iter().flatten() {
                    by_owner
                        .entry(*owner)
                        .or_default()
                        .insert(address.address.clone());
                }
            }
        }
        let services = rows
            .iter()
            .filter(|r| number(r, "kind").ok() == Some(wire::AssetKind::Service as u64))
            .map(|r| r.get("asset_id").cloned().ok_or(Error::Corrupt))
            .collect::<Result<Vec<_>>>()?;
        let mut endpoints: BTreeMap<AssetRef, Vec<api::SocketBind>> = BTreeMap::new();
        if !services.is_empty() {
            let sockets=self.query("UNWIND $services AS service MATCH (n:OmNetworkSocket {service_id:service}) RETURN properties(n) AS p LIMIT 2049",params([("services",Value::Array(services))]))?;
            if sockets.len() > MAX_CONTEXT {
                return Err(Error::Limit);
            }
            for row in sockets {
                let socket = api::SocketBind::decode(binary(&row, "payload")?)
                    .map_err(|_| Error::Corrupt)?;
                let service = parse_target(socket.service.as_ref())?;
                let installation = stored::resource(&row)?;
                if !network_facts::socket_visible(&socket)
                    || !context.field(
                        service,
                        wire::AssetKind::Service as i32,
                        "network_evidence",
                        false,
                    )
                    || !context.field(service, wire::AssetKind::Service as i32, "relations", false)
                    || !context.field(
                        installation,
                        wire::AssetKind::SoftwareInstallation as i32,
                        "network_evidence",
                        false,
                    )
                    || !parents
                        .get(&service)
                        .is_some_and(|p| p.contains(&installation))
                {
                    continue;
                }
                if let Ok(ip) = socket
                    .bind
                    .split('%')
                    .next()
                    .ok_or(Error::Corrupt)?
                    .parse::<std::net::IpAddr>()
                    && !projection::local_address(ip)
                    && socket.address_state != api::AddressState::Deprecated as i32
                {
                    by_owner.entry(service).or_default().insert(ip.to_string());
                }
                let current = endpoints.entry(service).or_default();
                if !current.contains(&socket) {
                    current.push(socket);
                }
            }
        }
        self.add_address_spaces(context, rows, &stops, &mut shown, &mut parents)?;
        self.describe_equal_owners(context, &mut shown, &parents)?;
        let mut occupants = self.position_occupants(context, rows)?;
        let owner = |resource: &AssetRef| shown.get(resource).ok_or(Error::Corrupt);
        rows.iter()
            .map(|row| {
                let t = stored::resource(row)?;
                let mut chain = Vec::new();
                let mut alternatives = Vec::new();
                let mut cursor = t;
                let mut seen = BTreeSet::from([t]);
                let mut host_place = Vec::new();
                while let Some(possible) = parents.get(&cursor) {
                    if possible.len() != 1 {
                        for p in possible {
                            alternatives.push(owner(p)?.clone());
                        }
                        break;
                    }
                    let p = possible.first().ok_or(Error::Corrupt)?;
                    if !seen.insert(*p) || chain.len() >= 6 {
                        break;
                    }
                    let holder = owner(p)?;
                    chain.push(holder.clone());
                    if is_host(holder.kind) {
                        let mut within = *p;
                        while let Some(place) = parents
                            .get(&within)
                            .filter(|places| places.len() == 1)
                            .and_then(BTreeSet::first)
                            .filter(|place| seen.insert(**place))
                        {
                            host_place.push(owner(place)?.clone());
                            within = *place;
                        }
                        host_place.reverse();
                        break;
                    }
                    cursor = *p;
                }
                chain.reverse();
                Ok(api::ItemContext {
                    target: Some(target_wire(t)),
                    owners: chain,
                    alternative_owners: alternatives,
                    addresses: by_owner.get(&t).into_iter().flatten().cloned().collect(),
                    endpoints: endpoints.remove(&t).unwrap_or_default(),
                    responsibility: None,
                    prefix_cidr: None,
                    record_segment: number(row, "kind")? == wire::AssetKind::VirtualMachine as u64
                        && context.can_edit_relations(t, wire::AssetKind::VirtualMachine as i32),
                    occupants: occupants.remove(&t).unwrap_or_default(),
                    childless: false,
                    outside_scope: false,
                    host_place,
                })
            })
            .collect()
    }

    /// Where the requested roots and focus are, read together level by level.
    pub(super) fn requested_paths(
        &self,
        context: &Context,
        query: &api::Query,
        budget: usize,
    ) -> Result<(Vec<api::ResourcePath>, Option<api::ResourcePath>)> {
        /// More nested places than any real site has; deeper ones start in the middle.
        const MAX_DEPTH: usize = 16;
        let roots = query
            .roots
            .iter()
            .map(|root| parse_target(Some(root)))
            .collect::<Result<Vec<_>>>()?;
        let focus = query
            .focus
            .as_ref()
            .map(|focus| parse_target(Some(focus)))
            .transpose()?;
        let mut frontier: BTreeSet<_> = roots.iter().chain(&focus).map(|t| asset_key(*t)).collect();
        if frontier.is_empty() {
            return Ok(Default::default());
        }
        let rows = self.query(
            "UNWIND $keys AS key MATCH (n:OmAsset {asset_id:key}) RETURN properties(n) AS p",
            params([("keys", Value::Array(frontier.iter().map(text).collect()))]),
        )?;
        let mut nodes = BTreeMap::new();
        for row in &rows {
            let resource = stored::resource(row)?;
            let mut shown = related(resource, row)?;
            if !context.field(resource, shown.kind, "name", false) {
                shown.name.clear();
            }
            nodes.insert(resource, shown);
        }
        let mut parents: BTreeMap<AssetRef, BTreeSet<AssetRef>> = BTreeMap::new();
        for _ in 1..MAX_DEPTH {
            let mut next = BTreeSet::new();
            let mut edges = Vec::new();
            for (child, parent, _) in self.context_edges(context, &frontier, false)? {
                let (child, owner) = (stored::resource(&child)?, stored::resource(&parent)?);
                parents.entry(child).or_default().insert(owner);
                edges.push((child, owner, parent));
            }
            // No path goes on from a place with several owners. Each path then adds at most
            // one place per level, so the request itself bounds what is collected.
            for (child, owner, parent) in edges {
                if parents[&child].len() == 1
                    && let std::collections::btree_map::Entry::Vacant(entry) = nodes.entry(owner)
                {
                    entry.insert(related(owner, &parent)?);
                    next.insert(asset_key(owner));
                }
            }
            frontier = next;
            if frontier.is_empty() {
                break;
            }
        }
        // Keep references nearest first. A shared location costs wire space once
        // per occurrence, but its label need only be copied if it fits.
        let mut paths = Vec::with_capacity(roots.len() + usize::from(focus.is_some()));
        let mut wanted = BTreeMap::new();
        for (index, &resource) in roots.iter().chain(&focus).enumerate() {
            let is_focus = index == roots.len();
            let mut places = Vec::new();
            let mut host = None;
            let mut current = Some(resource);
            while let Some(place) = current {
                if places.len() == MAX_DEPTH || places.contains(&place) {
                    break;
                }
                let node = nodes.get(&place).ok_or(Error::Denied)?;
                if host.is_none() && is_host(node.kind) {
                    host = Some(place);
                }
                places.push(place);
                if is_focus && roots.contains(&place) {
                    break;
                }
                // Several owners share this place, so no single one of them contains it.
                current = parents
                    .get(&place)
                    .filter(|owners| owners.len() == 1)
                    .and_then(|owners| owners.first().copied());
            }
            let described = host.unwrap_or(resource);
            wanted.insert(described, nodes[&described].kind);
            paths.push((places, described));
        }
        let descriptions = self.descriptions(context, &wanted)?;
        // Charge the exact increment of each depth across all paths. Preserve
        // every target before including any parent, regardless of request order.
        let mut costs = [0; MAX_DEPTH];
        for (places, described) in &paths {
            let mut body = 0;
            let mut previous = 0;
            for (depth, place) in places.iter().enumerate() {
                let mut len = nodes[place].encoded_len();
                if place == described
                    && let Some(value) = descriptions.get(place)
                    && !value.is_empty()
                {
                    len += delimited_bytes(value.len());
                }
                body += delimited_bytes(len);
                let size = delimited_bytes(body);
                costs[depth] += size - previous;
                previous = size;
            }
        }
        let mut remaining = budget;
        let mut depth = 0;
        for cost in costs {
            if cost == 0 || cost > remaining {
                break;
            }
            remaining -= cost;
            depth += 1;
        }
        if depth == 0 {
            return Err(Error::Limit);
        }
        let mut root_paths = Vec::with_capacity(paths.len());
        for (places, described) in paths {
            let mut resources = Vec::with_capacity(depth.min(places.len()));
            for place in places.iter().take(depth).rev() {
                let mut node = nodes[place].clone();
                if *place == described
                    && let Some(value) = descriptions.get(place)
                {
                    node.description.clone_from(value);
                }
                resources.push(node);
            }
            root_paths.push(api::ResourcePath { resources });
        }
        let focus_path = if focus.is_some() {
            root_paths.pop()
        } else {
            None
        };
        Ok((root_paths, focus_path))
    }

    /// Owners that share both their name and their holder with another one get what else a
    /// person can tell them by. Nothing is read when no name repeats.
    fn describe_equal_owners(
        &self,
        context: &Context,
        shown: &mut BTreeMap<AssetRef, api::OwnerContext>,
        parents: &BTreeMap<AssetRef, BTreeSet<AssetRef>>,
    ) -> Result<()> {
        let mut alike: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for (target, owner) in &*shown {
            alike
                .entry((owner.name.as_str(), parents.get(target)))
                .or_default()
                .push((*target, owner.kind));
        }
        let repeated = alike
            .into_values()
            .filter(|owners| owners.len() > 1)
            .flatten()
            .collect();
        for (target, description) in self.descriptions(context, &repeated)? {
            if let Some(owner) = shown.get_mut(&target) {
                owner.description = description;
            }
        }
        Ok(())
    }

    /// Permitted descriptions of resources given with their kinds.
    fn descriptions(
        &self,
        context: &Context,
        resources: &BTreeMap<AssetRef, i32>,
    ) -> Result<BTreeMap<AssetRef, String>> {
        let keys: Vec<_> = resources
            .iter()
            .filter(|(target, kind)| context.field(**target, **kind, "description", false))
            .map(|(target, _)| text(asset_key(*target)))
            .collect();
        if keys.is_empty() {
            return Ok(BTreeMap::new());
        }
        self.query(
            "UNWIND $keys AS key MATCH (n:OmAsset {asset_id:key}) WHERE n.description IS NOT NULL RETURN {asset_id:n.asset_id,incarnation:n.incarnation,description:n.description} AS p",
            params([("keys", Value::Array(keys))]),
        )?
        .iter()
        .map(|row| Ok((stored::resource(row)?, string(row, "description")?)))
        .collect()
    }

    /// Makes the permitted address space of each listed address and prefix its owner. They
    /// name it in a field of their own, not in a relation that the walk above follows.
    fn add_address_spaces(
        &self,
        context: &Context,
        rows: &[Properties],
        stops: &BTreeSet<AssetRef>,
        shown: &mut BTreeMap<AssetRef, api::OwnerContext>,
        parents: &mut BTreeMap<AssetRef, BTreeSet<AssetRef>>,
    ) -> Result<()> {
        let space_kind = wire::AssetKind::AddressSpace as i32;
        let mut members: BTreeMap<AssetRef, Vec<AssetRef>> = BTreeMap::new();
        for row in rows {
            let kind = number(row, "kind")? as i32;
            if ![
                wire::AssetKind::IpAddress as i32,
                wire::AssetKind::Prefix as i32,
            ]
            .contains(&kind)
                || !resource::of_row(row)?.holds_facts(row)
            {
                continue;
            }
            // The space of a recorded prefix or address can still be unknown.
            let Some(space) = row.get("address_space") else {
                continue;
            };
            let space = network::groups::reference(space.as_str().ok_or(Error::Corrupt)?)?;
            let member = stored::resource(row)?;
            if !stops.contains(&member)
                && context.field(member, kind, "address_space", false)
                && context.field(space, space_kind, "name", false)
            {
                members.entry(space).or_default().push(member);
            }
        }
        if members.is_empty() {
            return Ok(());
        }
        for row in self.resources_by_id(members.keys().copied())?.values() {
            let space = stored::resource(row)?;
            if number(row, "adoption")? != wire::Adoption::Adopted as u64 {
                continue;
            }
            // A space that took the place of the named one has another identity and no members.
            let Some(members) = members.get(&space) else {
                continue;
            };
            shown.insert(space, related(space, row)?);
            for member in members {
                parents.entry(*member).or_default().insert(space);
            }
        }
        Ok(())
    }

    /// What the listed physical positions currently hold, read for the whole page at once.
    fn position_occupants(
        &self,
        context: &Context,
        rows: &[Properties],
    ) -> Result<BTreeMap<AssetRef, Vec<api::OwnerContext>>> {
        let mut positions = BTreeSet::new();
        for row in rows {
            if number(row, "kind")? == wire::AssetKind::PhysicalPosition as u64 {
                positions.insert(string(row, "asset_id")?);
            }
        }
        let mut occupants: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for (position, occupant, _) in self.context_edges(context, &positions, true)? {
            let position = stored::resource(&position)?;
            let resource = stored::resource(&occupant)?;
            if context.field(resource, number(&occupant, "kind")? as i32, "name", false) {
                occupants
                    .entry(position)
                    .or_default()
                    .push(related(resource, &occupant)?);
            }
        }
        Ok(occupants)
    }
}

/// Callers have already established that the name may be shown.
fn related(resource: AssetRef, row: &Properties) -> Result<api::OwnerContext> {
    Ok(api::OwnerContext {
        target: Some(target_wire(resource)),
        kind: number(row, "kind")? as i32,
        name: row
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        description: String::new(),
    })
}

/// A machine that holds parts and software of its own.
fn is_host(kind: i32) -> bool {
    [
        wire::AssetKind::Device as i32,
        wire::AssetKind::VirtualMachine as i32,
    ]
    .contains(&kind)
}
