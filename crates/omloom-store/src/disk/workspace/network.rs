use super::*;
use ipnet::IpNet;
use std::net::IpAddr;
pub(in crate::disk) mod groups;
mod knowledge;

pub(super) fn identity(target: AssetRef) -> String {
    format!("{}/{}", target.asset, target.incarnation)
}
fn prefix_name_changes(name: String, clear: bool) -> Vec<wire::Field> {
    debug_assert!(!clear || name.is_empty());
    if name.is_empty() && !clear {
        return Vec::new();
    }
    vec![wire::Field {
        name: "name".into(),
        value: Some(if clear {
            field::Value::Clear(wire::NullValue::NullValue as i32)
        } else {
            field::Value::Text(name)
        }),
    }]
}
pub(super) fn address_order(address: IpAddr) -> String {
    match address {
        IpAddr::V4(ip) => format!("4/{:08x}", u32::from(ip)),
        IpAddr::V6(ip) => format!("6/{:032x}", u128::from(ip)),
    }
}
pub(super) fn link_local(address: IpAddr) -> bool {
    match address {
        IpAddr::V6(ip) => (ip.segments()[0] & 0xffc0) == 0xfe80,
        IpAddr::V4(ip) => ip.is_link_local(),
    }
}
/// What the address or block is within its address space; a link-local one is
/// told apart by its link.
fn allocation(
    space: AssetRef,
    network: IpNet,
    kind: wire::AssetKind,
    link: Option<AssetRef>,
) -> Result<String> {
    let address = if kind == wire::AssetKind::IpAddress {
        network.addr().to_string()
    } else {
        network.trunc().to_string()
    };
    let scoped = if link_local(network.addr()) {
        format!("/{}/", identity(link.ok_or(Error::Invalid)?))
    } else {
        "/".into()
    };
    Ok(format!("{}{scoped}{address}", identity(space)))
}
fn same_target(row: &Properties, target: AssetRef) -> bool {
    stored::resource(row).ok() == Some(target)
}
fn next_address(address: IpAddr) -> Result<IpAddr> {
    match address {
        IpAddr::V4(ip) => u32::from(ip).checked_add(1).map(|n| IpAddr::V4(n.into())),
        IpAddr::V6(ip) => u128::from(ip).checked_add(1).map(|n| IpAddr::V6(n.into())),
    }
    .ok_or(Error::Limit)
}
fn first_address(prefix: IpNet) -> Result<IpAddr> {
    match prefix {
        // RFC 3021 section 2: both /31 addresses are usable on a point-to-point link.
        IpNet::V4(n) if n.prefix_len() < 31 => next_address(n.network().into()),
        // RFC 4291 section 2.6.1 reserves the all-zero subnet suffix for Subnet-Router anycast.
        IpNet::V6(n) if n.prefix_len() < 127 => next_address(n.network().into()),
        // RFC 6164 section 6 disables that anycast for /127; /128 selects one exact address.
        _ => Ok(prefix.network()),
    }
}
fn usable(prefix: IpNet, address: IpAddr) -> bool {
    if !prefix.contains(&address) {
        return false;
    }
    !matches!(prefix, IpNet::V4(n) if n.prefix_len() < 31 && address == IpAddr::V4(n.broadcast()))
}
/// The network facts of a stored resource among these columns.
pub(super) fn projection(row: &Properties, columns: &[String]) -> Result<Vec<wire::Field>> {
    let kind = resource::of_row(row)?;
    let mut fields = Vec::new();
    for name in columns.iter().filter(|name| kind.has_fact(name)) {
        let value = match row.get(name) {
            Some(Value::String(s)) => Some(field::Value::Text(s.clone())),
            Some(Value::Int(n)) => Some(field::Value::Integer(*n)),
            None => None,
            _ => return Err(Error::Corrupt),
        };
        if let Some(value) = value {
            fields.push(wire::Field {
                name: name.clone(),
                value: Some(value),
            });
        }
    }
    Ok(fields)
}

/// IEEE 802.1Q-2022 table 9-2 reserves VLAN identifiers 0 and 4095.
pub(super) const VLAN_RANGE: FieldReason = FieldReason::OutOfRange {
    least: 1,
    most: 4094,
};
/// RFC 9568 section 5.2.3: a virtual router identifier is 1 to 255.
const VRID_RANGE: FieldReason = FieldReason::OutOfRange {
    least: 1,
    most: 255,
};

fn parse_cidr(value: &str) -> Result<IpNet> {
    let refused = || Error::field("cidr", FieldReason::InvalidCidr);
    if value.len() > 64 {
        return Err(refused());
    }
    value.parse().map_err(|_| refused())
}

impl Store {
    fn workspace_vlan(
        &self,
        context: &Context,
        mut request: api::Network,
        working: &api::WorkingContext,
        now: u64,
    ) -> Result<api::Reply> {
        if request.clear_name
            || request.address_space.is_some()
            || request.routing.is_some()
            || !request.cidr.is_empty()
            || request.vrid.is_some()
            || request.next_available
            || request.group.is_some()
            || !request.group_name.is_empty()
            || request.expected_group.is_some()
            || request.previous_group_revision.is_some()
            || request.sharing != api::SharedUse::Exclusive as i32
        {
            return Err(Error::Invalid);
        }
        let Some(vid @ 1..=4094) = request.vlan_id else {
            return Err(Error::field("vlan_id", VLAN_RANGE));
        };
        let mut tx = self.begin()?;
        tx.resolve_allocation_parent(context, working, &mut request)?;
        tx.check_network_context(context, working, &request)?;
        let link = parse_target(request.link.as_ref())?;
        if number(&tx.visible_asset(context, link)?, "kind")? != wire::AssetKind::L2Domain as u64 {
            return Err(Error::Invalid);
        }
        let target = tx.workspace_network_write(
            context,
            api::Write {
                target: request.target,
                expected: request.expected,
                kind: request.kind,
                changes: vec![wire::Field {
                    name: "name".into(),
                    value: Some(field::Value::Text(request.name)),
                }],
                parent: None,
            },
            now,
        )?;
        if !context.field(target, request.kind, "network", true) {
            return Err(Error::Denied);
        }
        let allocation = format!("{}/{vid}", identity(link));
        if tx
            .allocated(wire::AssetKind::Vlan, &allocation)?
            .is_some_and(|owner| owner != target)
        {
            return Err(Error::Conflict);
        }
        let facts = props([
            ("link_scope", text(identity(link))),
            ("vlan_id", int(u64::from(vid))?),
            ("allocation", text(allocation)),
        ]);
        tx.save_network_facts(target, facts, &context.actor, "vlan.accepted", now)?;
        Ok(mutation(tx.commit()?, vec![target_wire(target)]))
    }
    pub(super) fn workspace_network(
        &self,
        context: &Context,
        request: api::Network,
        working: &api::WorkingContext,
        now: u64,
    ) -> Result<api::Reply> {
        use wire::AssetKind as K;
        let kind = K::try_from(request.kind).map_err(|_| Error::Invalid)?;
        if kind == K::AddressGroup {
            return self.workspace_group_settings(context, request, working, now);
        }
        if kind == K::Vlan {
            return self.workspace_vlan(context, request, working, now);
        }
        let mut tx = self.begin()?;
        let input = if kind == K::Prefix && request.target.is_none() {
            Some(request.encode_to_vec())
        } else {
            None
        };
        if let Some(input) = &input
            && let Some(saved) = tx.creation_outcome(
                context,
                working,
                input,
                addresses::knowledge::Outcome::Revision("prefix"),
            )?
        {
            return Ok(reply(api::reply::Result::Mutation(saved)));
        }
        let targets =
            self.workspace_network_in(&mut tx, context, request, working, now, Vec::new())?;
        if let Some(input) = input {
            tx.save_creation_outcome(
                context,
                working,
                &input,
                &targets,
                now,
                addresses::knowledge::Outcome::Revision("prefix"),
            )?;
        }
        Ok(mutation(tx.commit()?, targets))
    }

    pub(super) fn workspace_network_in(
        &self,
        tx: &mut Tx<'_>,
        context: &Context,
        mut request: api::Network,
        working: &api::WorkingContext,
        now: u64,
        mut changes: Vec<wire::Field>,
    ) -> Result<Vec<wire::AssetRef>> {
        use wire::AssetKind as K;
        let kind = K::try_from(request.kind).map_err(|_| Error::Invalid)?;
        if !matches!(kind, K::IpAddress | K::Prefix) {
            return Err(Error::Invalid);
        }
        if request.clear_name && (kind != K::Prefix || !request.name.trim().is_empty()) {
            return Err(Error::Invalid);
        }
        if request.vlan_id.is_some() {
            return Err(Error::Invalid);
        }
        tx.resolve_allocation_parent(context, working, &mut request)?;
        if kind == K::Prefix && request.address_space.is_none() {
            return tx.workspace_unresolved_prefix(context, request, working, now, changes);
        }
        let space = parse_target(request.address_space.as_ref())?;
        let routing = request
            .routing
            .as_ref()
            .map(|r| parse_target(Some(r)))
            .transpose()?;
        let mut network = parse_cidr(&request.cidr)?;
        let family = if network.addr().is_ipv4() { 4u64 } else { 6 };
        if kind == K::Prefix
            && (request.group.is_some()
                || !request.group_name.is_empty()
                || request.sharing != api::SharedUse::Exclusive as i32)
        {
            return Err(Error::Invalid);
        }
        tx.check_network_context(context, working, &request)?;
        let group = tx.workspace_shared_group(context, &mut request, family, now)?;
        let link = request
            .link
            .as_ref()
            .map(|r| parse_target(Some(r)))
            .transpose()?;
        let sharing = api::SharedUse::try_from(request.sharing).map_err(|_| Error::Invalid)?;
        for (target, expected_kind) in [
            (Some(space), K::AddressSpace),
            (link, K::L2Domain),
            (routing, K::Vrf),
        ] {
            if let Some(target) = target {
                let row = tx.visible_asset(context, target)?;
                if number(&row, "kind")? != expected_kind as u64 {
                    return Err(Error::Invalid);
                }
            }
        }
        if request.next_available {
            if request.target.is_some() || kind != K::IpAddress {
                return Err(Error::Invalid);
            }
            let prefix = network.trunc();
            let mut address = first_address(prefix)?;
            // Probe only the occupied consecutive run. No IPv6 host enumeration.
            let mut probes = 0;
            while usable(prefix, address) {
                network = IpNet::new(address, prefix.prefix_len()).map_err(|_| Error::Invalid)?;
                if tx
                    .allocated(kind, &allocation(space, network, kind, link)?)?
                    .is_none()
                {
                    break;
                }
                probes += 1;
                if probes > 10_000 {
                    return Err(Error::Limit);
                }
                address = next_address(address)?;
            }
            if !usable(prefix, address) {
                return Err(Error::Limit);
            }
        }
        if kind == K::Prefix {
            network = network.trunc();
        }
        if link_local(network.addr()) && link.is_none() {
            return Err(Error::field("link", FieldReason::Required));
        }
        if sharing == api::SharedUse::Vrrp {
            if kind != K::IpAddress {
                return Err(Error::Invalid);
            }
            if link.is_none() {
                return Err(Error::field("link", FieldReason::Required));
            }
            if request.group.is_none() && !matches!(request.vrid, Some(1..=255)) {
                return Err(Error::field("vrid", VRID_RANGE));
            }
        } else if request.vrid.is_some()
            || (kind == K::Prefix && sharing != api::SharedUse::Exclusive)
        {
            return Err(Error::Invalid);
        }
        let old_target = request
            .target
            .as_ref()
            .map(|t| parse_target(Some(t)))
            .transpose()?;
        request.name = request.name.trim().to_owned();
        if kind == K::Prefix {
            changes.extend(prefix_name_changes(request.name, request.clear_name));
        } else {
            debug_assert!(changes.is_empty());
            changes.push(wire::Field {
                name: "name".into(),
                value: Some(field::Value::Text(request.name)),
            });
        }
        let target = tx.workspace_network_write(
            context,
            api::Write {
                target: old_target.map(target_wire),
                expected: request.expected,
                kind: request.kind,
                changes,
                parent: None,
            },
            now,
        )?;
        if !context.field(target, request.kind, "network", true) {
            return Err(Error::Denied);
        }
        let old = tx.network_facts(target)?;
        if old_target.is_some() != old.is_some() {
            return Err(Error::Missing);
        }
        let allocation = allocation(space, network, kind, link)?;
        if tx
            .allocated(kind, &allocation)?
            .is_some_and(|owner| owner != target)
        {
            return Err(Error::Conflict);
        }
        let members = tx.participants(target)?;
        if sharing == api::SharedUse::Exclusive && members.len() > 1 {
            return Err(Error::Conflict);
        }
        if old
            .as_ref()
            .is_some_and(|p| p.get("allocation") != Some(&text(&allocation)))
        {
            if !members.is_empty() {
                return Err(Error::Conflict);
            }
            // Reconciled references depend on identity even without assigned interfaces.
            tx.require_no_ipam_references(request.kind, target)?;
        }
        let previous_group = old.as_ref().map(ipam::group_of).transpose()?.flatten();
        let mut changed_groups = BTreeSet::new();
        if let Some(previous) = previous_group
            && Some(previous) != group
        {
            tx.workspace_group_member_owner(context, previous, request.previous_group_revision)?;
            changed_groups.insert(previous);
        } else if request.previous_group_revision.is_some()
            || (previous_group.is_none()
                && request.group.is_none()
                && request.expected_group.is_some())
        {
            return Err(Error::Invalid);
        }
        if let Some(group) = group {
            let current = tx.participants(group)?;
            for member in &members {
                let interface = stored::resource(member)?;
                tx.visible_asset(context, interface)?;
                if !context.field(
                    interface,
                    wire::AssetKind::Interface as i32,
                    "network",
                    true,
                ) {
                    return Err(Error::Denied);
                }
                if current.len() >= 128 && !current.iter().any(|p| same_target(p, interface)) {
                    return Err(Error::Limit);
                }
                // RFC 9568 section 6.1: a converted address owner retains 255.
                if sharing == api::SharedUse::Vrrp
                    && current.iter().any(|p| {
                        p.get("priority") == Some(&Value::Int(255)) && !same_target(p, interface)
                    })
                {
                    return Err(Error::Conflict);
                }
                let mut data = ipam::participant(group, interface);
                if sharing == api::SharedUse::Vrrp {
                    data.insert("priority".into(), Value::Int(255));
                }
                tx.save(
                    &ipam::PARTICIPANT,
                    &ipam::participant_id(group, interface),
                    data,
                )?;
                tx.remove_against(
                    &ipam::PARTICIPANT,
                    &ipam::participant_id(target, interface),
                    member,
                )?;
            }
            if request.group.is_some() && (previous_group != Some(group) || !members.is_empty()) {
                changed_groups.insert(group);
            }
        }
        let mut data = props([
            ("address_space", text(identity(space))),
            ("cidr", text(network.to_string())),
            ("ip_order", text(address_order(network.addr()))),
            ("prefix_len", int(u64::from(network.prefix_len()))?),
            ("allocation", text(allocation)),
            ("sharing", text(sharing.as_str_name())),
        ]);
        if let Some(link) = link {
            data.insert("link_scope".into(), text(identity(link)));
        }
        if let Some(routing) = routing {
            data.insert("routing_context".into(), text(identity(routing)));
        }
        if let Some(group) = group {
            ipam::set_group(&mut data, group);
        }
        if kind == K::Prefix
            && old.as_ref().is_some_and(|row| {
                row.get("address_space") != data.get("address_space")
                    || row.get("cidr") != data.get("cidr")
                    || row.get("link_scope") != data.get("link_scope")
            })
        {
            tx.check_prefix_members(context, target, &data)?;
        }
        tx.save_network_facts(target, data, &context.actor, "network.accepted", now)?;
        let mut targets = vec![target_wire(target)];
        for changed in changed_groups {
            tx.workspace_advance(changed, &context.actor, "group.addresses", now)?;
        }
        if let Some(group) = group {
            targets.push(target_wire(group));
        }
        Ok(targets)
    }

    pub(super) fn workspace_member(
        &self,
        context: &Context,
        member: api::Member,
        working: &api::WorkingContext,
        now: u64,
    ) -> Result<api::Reply> {
        let mut tx = self.begin()?;
        let owner = self.workspace_member_in(&mut tx, context, member, working, now)?;
        Ok(mutation(tx.commit()?, vec![target_wire(owner)]))
    }

    pub(super) fn workspace_member_in(
        &self,
        tx: &mut Tx<'_>,
        context: &Context,
        member: api::Member,
        working: &api::WorkingContext,
        now: u64,
    ) -> Result<AssetRef> {
        let address = parse_target(member.address.as_ref())?;
        let interface = parse_target(member.interface.as_ref())?;
        let selection = tx.selection(context, working, true)?;
        if selection.focus.is_some() {
            return Err(Error::Denied);
        }
        selection.contains(address, tx)?;
        selection.contains(interface, tx)?;
        let row = tx.visible_asset(context, address)?;
        if number(&row, "revision")? != member.expected {
            return Err(Error::Conflict);
        }
        let direct_group = number(&row, "kind")? == wire::AssetKind::AddressGroup as u64;
        if (!direct_group && number(&row, "kind")? != wire::AssetKind::IpAddress as u64)
            || number(&tx.visible_asset(context, interface)?, "kind")?
                != wire::AssetKind::Interface as u64
        {
            return Err(Error::Invalid);
        }
        for target in [address, interface] {
            let kind = number(&tx.asset(target)?, "kind")? as i32;
            if !context.field(target, kind, "network", true) {
                return Err(Error::Denied);
            }
        }
        let (network, owner) = if direct_group {
            if member.expected_group.is_some() {
                return Err(Error::Invalid);
            }
            (row, address)
        } else if !resource::of_row(&row)?.holds_facts(&row) {
            return Err(Error::Missing);
        } else if let Some(group) = ipam::group_of(&row)? {
            (
                tx.workspace_group_member_owner(context, group, member.expected_group)?,
                group,
            )
        } else {
            if member.expected_group.is_some() {
                return Err(Error::Invalid);
            }
            (row, address)
        };
        selection.contains(owner, tx)?;
        let members = tx.participants(owner)?;
        let old = members.iter().find(|member| same_target(member, interface));
        if members.len() >= 128 && old.is_none() {
            return Err(Error::Limit);
        }
        let sharing = string(&network, "sharing")?;
        if sharing == api::SharedUse::Exclusive.as_str_name()
            && !members.is_empty()
            && old.is_none()
        {
            return Err(Error::Conflict);
        }
        if sharing == api::SharedUse::Exclusive.as_str_name() && !member.remove {
            // Check the inverse write order too, including uncommitted atomic reconciliation.
            let references = tx.query(
                "MATCH (n:OmAddressReference {binding:$binding}) WHERE n.meaning=$meaning RETURN {asset_id:n.asset_id, incarnation:n.incarnation} AS p LIMIT 129",
                params([
                    ("binding", text(identity(address))),
                    ("meaning", text(api::AddressMeaning::Configured.as_str_name())),
                ]),
            )?;
            if references.len() > 128 {
                return Err(Error::Limit);
            }
            for reference in references {
                let fact = stored::resource(&reference)?;
                for relation in tx.working_relations(fact)? {
                    if relation.kind != wire::RelationKind::Contains as i32
                        || parse_target(relation.to.as_ref())? != fact
                    {
                        continue;
                    }
                    let owner = parse_target(relation.from.as_ref())?;
                    if owner != interface
                        && number(&tx.asset(owner)?, "kind")? == wire::AssetKind::Interface as u64
                    {
                        return Err(Error::Conflict);
                    }
                }
            }
        }
        if member.priority.is_some()
            && (sharing != api::SharedUse::Vrrp.as_str_name()
                || !matches!(member.priority, Some(1..=255)))
        {
            return Err(Error::Invalid);
        }
        if sharing == api::SharedUse::Vrrp.as_str_name()
            && member.priority.is_none()
            && !member.remove
        {
            return Err(Error::Invalid);
        }
        if !member.remove
            && member.priority == Some(255)
            && members
                .iter()
                .any(|p| p.get("priority") == Some(&Value::Int(255)) && !same_target(p, interface))
        {
            return Err(Error::Conflict);
        }
        let key = ipam::participant_id(owner, interface);
        let changed = if member.remove {
            if let Some(old) = old {
                tx.remove_against(&ipam::PARTICIPANT, &key, old)?;
            }
            old.is_some()
        } else {
            let mut data = ipam::participant(owner, interface);
            if let Some(priority) = member.priority {
                data.insert("priority".into(), int(u64::from(priority))?);
            }
            tx.save_against(&ipam::PARTICIPANT, &key, data, old)?
        };
        if changed {
            tx.workspace_advance(owner, &context.actor, "network.participant", now)?;
        }
        Ok(owner)
    }
}

impl Tx<'_> {
    pub(super) fn workspace_network_fields(
        &self,
        context: &Context,
        row: &Properties,
        fields: &mut Vec<wire::Field>,
    ) -> Result<(Vec<api::Participant>, bool, Option<api::Item>)> {
        let target = stored::resource(row)?;
        let kind = number(row, "kind")? as i32;
        let mut summary = None;
        let mut participants = Vec::new();
        let mut complete = context.field(target, kind, "network", false);
        if !resource::of_row(row)?.holds_facts(row) {
            return Ok((participants, complete, summary));
        }
        let columns: Vec<_> = [
            "cidr",
            "address_space",
            "link_scope",
            "routing_context",
            "sharing",
            "vrid",
            "vlan_id",
            "address",
            "prefix_length",
            "broadcast",
            "meaning",
            "zone",
            "binding",
            "name",
        ]
        .into_iter()
        .filter(|field| context.field(target, kind, field, false))
        .map(str::to_owned)
        .collect();
        fields.extend(addresses::visible_projection(context, row, &columns)?);
        let group = ipam::group_of(row)?;
        if let Some(group) = group {
            let root = self.asset(group)?;
            let group_kind = wire::AssetKind::AddressGroup as i32;
            if !context.readable(group, group_kind)
                || number(&root, "adoption")? != wire::Adoption::Adopted as u64
            {
                return Ok((participants, false, None));
            }
            if context.field(target, kind, "vrid", false)
                && context.field(group, group_kind, "vrid", false)
            {
                fields.extend(projection(&root, &["vrid".into()])?);
            }
            let mut group_fields = projection(
                &root,
                &[
                    "sharing".into(),
                    "link_scope".into(),
                    "vrid".into(),
                    "family".into(),
                ],
            )?;
            if context.field(group, group_kind, "name", false) {
                group_fields.push(wire::Field {
                    name: "name".into(),
                    value: Some(field::Value::Text(string(&root, "name")?)),
                });
            }
            group_fields.retain(|field| context.field(group, group_kind, &field.name, false));
            if complete {
                summary = Some(api::Item {
                    target: Some(target_wire(group)),
                    kind: group_kind,
                    revision: number(&root, "revision")?,
                    fields: group_fields,
                });
            }
            complete &= context.field(group, group_kind, "network", false);
        }
        let owner = group.unwrap_or(target);
        let members = self.participants(owner)?;
        let membership_visible = complete;
        for row in members {
            let interface = stored::resource(&row)?;
            if !context.readable(interface, wire::AssetKind::Interface as i32)
                || !membership_visible
            {
                complete = false;
                continue;
            }
            self.asset(interface)?;
            let priority = row
                .get("priority")
                .map(|_| {
                    number(&row, "priority")
                        .and_then(|n| u32::try_from(n).map_err(|_| Error::Corrupt))
                })
                .transpose()?;
            participants.push(api::Participant {
                interface: Some(target_wire(interface)),
                priority,
            });
        }
        Ok((participants, complete, summary))
    }

    /// A stored resource that is to leave its kind or its life takes no part in the
    /// address plan, neither by facts of its own nor by those of others.
    pub(in super::super) fn require_no_ipam_state(&self, row: &Properties) -> Result<()> {
        if resource::of_row(row)?.holds_facts(row) {
            return Err(Error::Conflict);
        }
        self.require_no_ipam_references(number(row, "kind")? as i32, stored::resource(row)?)
    }

    pub(super) fn require_no_ipam_references(&self, kind: i32, target: AssetRef) -> Result<()> {
        if self.is_in_address_plan(kind, target)? {
            return Err(Error::Conflict);
        }
        Ok(())
    }

    fn resolve_allocation_parent(
        &self,
        context: &Context,
        working: &api::WorkingContext,
        request: &mut api::Network,
    ) -> Result<()> {
        let selection = self.selection(context, working, true)?;
        if request.target.is_some() {
            if request.parent.is_some() {
                return Err(Error::Invalid);
            }
            return Ok(());
        }
        let parent = request
            .parent
            .as_deref()
            .map(|p| parse_target(Some(p)))
            .transpose()?;
        if selection.focus.is_some() && parent != selection.focus {
            return Err(Error::Invalid);
        }
        if !working.roots.is_empty() && parent.is_none() {
            return Err(Error::Invalid);
        }
        let Some(parent) = parent else {
            return Ok(());
        };
        selection.contains(parent, self)?;
        let row = self.visible_asset(context, parent)?;
        let kind = number(&row, "kind")? as i32;
        if !context.field(parent, kind, "relations", true) {
            return Err(Error::Denied);
        }
        let (space, link) = match wire::AssetKind::try_from(kind).map_err(|_| Error::Corrupt)? {
            wire::AssetKind::AddressSpace
                if request.kind == wire::AssetKind::IpAddress as i32
                    || request.kind == wire::AssetKind::Prefix as i32 =>
            {
                (Some(parent), None)
            }
            wire::AssetKind::Prefix
                if request.kind == wire::AssetKind::IpAddress as i32
                    || request.kind == wire::AssetKind::Prefix as i32 =>
            {
                if !context.field(parent, kind, "cidr", false)
                    || !context.field(parent, kind, "address_space", false)
                {
                    return Err(Error::Denied);
                }
                if !resource::of_row(&row)?.holds_facts(&row) {
                    return Err(Error::Missing);
                }
                let block: IpNet = string(&row, "cidr")?.parse().map_err(|_| Error::Corrupt)?;
                let proposed = parse_cidr(&request.cidr)?;
                if !block.contains(&proposed.addr())
                    || ((request.kind == wire::AssetKind::Prefix as i32 || request.next_available)
                        && proposed.prefix_len() < block.prefix_len())
                {
                    return Err(Error::field("cidr", FieldReason::OutsideParent));
                }
                (
                    row.get("address_space")
                        .map(|v| groups::reference(v.as_str().ok_or(Error::Corrupt)?))
                        .transpose()?,
                    if link_local(block.addr()) {
                        Some(groups::reference(&string(&row, "link_scope")?)?)
                    } else {
                        None
                    },
                )
            }
            wire::AssetKind::L2Domain if request.kind == wire::AssetKind::Vlan as i32 => {
                (None, Some(parent))
            }
            _ => return Err(Error::Invalid),
        };
        for (provided, derived) in [
            (&mut request.address_space, space),
            (&mut request.link, link),
        ] {
            if let Some(derived) = derived {
                if provided
                    .as_ref()
                    .is_some_and(|p| parse_target(Some(p)).ok() != Some(derived))
                {
                    return Err(Error::Conflict);
                }
                *provided = Some(target_wire(derived));
            }
        }
        Ok(())
    }
    pub(super) fn check_network_context(
        &self,
        context: &Context,
        working: &api::WorkingContext,
        request: &api::Network,
    ) -> Result<()> {
        let mut existing = None;
        if let Some(target) = request.target.as_ref() {
            let target = parse_target(Some(target))?;
            existing = self.network_facts(target)?;
            let settings: &[&str] = match wire::AssetKind::try_from(request.kind) {
                Ok(wire::AssetKind::Vlan) => &["link_scope", "vlan_id"],
                Ok(wire::AssetKind::AddressGroup) => &["sharing", "link_scope", "vrid"],
                _ => &[
                    "cidr",
                    "address_space",
                    "link_scope",
                    "routing_context",
                    "sharing",
                ],
            };
            // A replacement needs every stored setting to be readable; absent optional
            // settings cannot be lost. A prefix keeps a name the request leaves out.
            let renamed =
                request.kind != wire::AssetKind::Prefix as i32 || !request.name.is_empty();
            let replaced = existing.iter().flat_map(|row| {
                settings
                    .iter()
                    .copied()
                    .filter(|setting| row.contains_key(*setting))
            });
            if renamed
                .then_some("name")
                .into_iter()
                .chain(replaced)
                .any(|field| !context.field(target, request.kind, field, false))
            {
                return Err(Error::Denied);
            }
        }
        let selection = self.selection(context, working, true)?;
        for reference in [
            request.target.as_ref(),
            request.address_space.as_ref(),
            request.link.as_ref(),
            request.routing.as_ref(),
            request.group.as_ref(),
        ]
        .into_iter()
        .flatten()
        {
            if request.target.is_none()
                && request.parent.is_some()
                && request.address_space.as_ref() == Some(reference)
            {
                continue;
            }
            if request.target.is_none()
                && request.link.as_ref() == Some(reference)
                && let Some(parent) = request.parent.as_deref()
                && let Some(row) = self.network_facts(parse_target(Some(parent))?)?
                && row.get("link_scope") == Some(&text(identity(parse_target(Some(reference))?)))
                && link_local(
                    string(&row, "cidr")?
                        .parse::<IpNet>()
                        .map_err(|_| Error::Corrupt)?
                        .addr(),
                )
            {
                continue;
            }
            selection.contains(parse_target(Some(reference))?, self)?;
        }
        if let Some(old) = existing {
            if let Some(group) = ipam::group_of(&old)? {
                selection.contains(group, self)?;
            }
            for field in ["address_space", "link_scope", "routing_context"] {
                if let Some(value) = old.get(field) {
                    selection.contains(
                        groups::reference(value.as_str().ok_or(Error::Corrupt)?)?,
                        self,
                    )?;
                }
            }
        }
        Ok(())
    }
    pub(super) fn workspace_advance(
        &mut self,
        target: AssetRef,
        actor: &str,
        action: &str,
        now: u64,
    ) -> Result<()> {
        let key = asset_key(target);
        let old = self.asset(target)?;
        let mut row = old.clone();
        let revision = number(&old, "revision")?
            .checked_add(1)
            .ok_or(Error::Limit)?;
        row.insert("revision".into(), int(revision)?);
        self.save_resource(target, row, Some(&old))?;
        self.audit(&key, actor, action, revision, now)
    }
}
