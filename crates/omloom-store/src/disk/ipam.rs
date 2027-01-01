//! Facts of the address plan. They are properties of the prefix, address, VLAN,
//! address group or address reference they describe; only the interfaces taking
//! part in an address are records of their own.
use super::{
    Error, Properties, Result, Tx, int, number, params, resource,
    stored::{self, ASSET_ID, INCARNATION},
    string,
    table::{Column, Table, Type, table},
    text,
};
use crate::Class;
use coordinode_core::{
    graph::types::Value,
    schema::definition::{LabelSchema, SchemaMode},
};
use coordinode_embed::{Intent, LabelDeclaration};
use omloom_contracts::{ids::AssetRef, wire::AssetKind as K};

/// What a resource holds alone in its numbering domain: an address or a block of
/// one address space, a VLAN number or a virtual router of one link.
const ALLOCATION: Column = Column::new("allocation", Type::Text);
/// Names another resource together with the life it was accepted for.
const ADDRESS_SPACE: Column = Column::new("address_space", Type::Text);
const LINK_SCOPE: Column = Column::new("link_scope", Type::Text);
const ROUTING_CONTEXT: Column = Column::new("routing_context", Type::Text);
const BINDING: Column = Column::new("binding", Type::Text);
const GROUP_ID: Column = Column::new("group_id", Type::Text);

const CIDR: Column = Column::new("cidr", Type::Text);
/// The address in a form that sorts in numeric order within its family.
const IP_ORDER: Column = Column::new("ip_order", Type::Text);
const PREFIX_LEN: Column = Column::new("prefix_len", Type::Int);
const SHARING: Column = Column::new("sharing", Type::Text);

// The first column of each kind is present whenever its network facts are.

/// A block without an address space is known but not allocated from one.
pub(in crate::disk) const PREFIX: &[Column] = &[
    CIDR,
    IP_ORDER,
    PREFIX_LEN,
    SHARING,
    ADDRESS_SPACE,
    LINK_SCOPE,
    ROUTING_CONTEXT,
    ALLOCATION,
];
pub(in crate::disk) const IP_ADDRESS: &[Column] = &[
    CIDR,
    IP_ORDER,
    PREFIX_LEN,
    SHARING,
    ADDRESS_SPACE,
    LINK_SCOPE,
    ROUTING_CONTEXT,
    ALLOCATION,
    GROUP_ID,
    Column::new("group_incarnation", Type::Text),
];
pub(in crate::disk) const VLAN: &[Column] =
    &[Column::new("vlan_id", Type::Int), LINK_SCOPE, ALLOCATION];
pub(in crate::disk) const ADDRESS_GROUP: &[Column] = &[
    SHARING,
    Column::new("family", Type::Int),
    LINK_SCOPE,
    Column::new("vrid", Type::Int),
    ALLOCATION,
];
pub(in crate::disk) const ADDRESS_REFERENCE: &[Column] = &[
    Column::new("address", Type::Text),
    Column::new("prefix_length", Type::Int),
    Column::new("broadcast", Type::Text),
    Column::new("meaning", Type::Text),
    Column::new("zone", Type::Text),
    BINDING,
];

/// The type prefixes and addresses share: a block of addresses, one address being
/// the smallest. Blocks are looked up by it without naming their kinds.
pub(in crate::disk) const BLOCK: &str = "OmAddressBlock";
pub(in crate::disk) const BLOCK_KINDS: [K; 2] = [K::Prefix, K::IpAddress];

pub(in crate::disk) fn block_declaration() -> LabelDeclaration {
    let mut schema = LabelSchema::new_node_id(BLOCK);
    schema.set_mode(SchemaMode::Strict);
    for column in PREFIX {
        schema.add_property(column.definition());
    }
    LabelDeclaration {
        schema,
        intent: Intent::Ensure,
    }
}

/// The facts resources are found by.
pub(in crate::disk) static LOOKUPS: [(&str, &str); 12] = [
    (BLOCK, IP_ORDER.name),
    (BLOCK, ADDRESS_SPACE.name),
    (BLOCK, LINK_SCOPE.name),
    (BLOCK, ROUTING_CONTEXT.name),
    (BLOCK, ALLOCATION.name),
    ("OmIpAddress", GROUP_ID.name),
    ("OmVlan", LINK_SCOPE.name),
    ("OmVlan", ALLOCATION.name),
    ("OmAddressGroup", LINK_SCOPE.name),
    ("OmAddressGroup", ALLOCATION.name),
    ("OmAddressReference", "address"),
    ("OmAddressReference", BINDING.name),
];

const OWNER_ID: Column = Column::new("owner_id", Type::Text).required().indexed();

/// An interface that takes part in an address, or in the group its address is
/// shared through.
pub(in crate::disk) static PARTICIPANT: Table = table!(
    "OmAddressParticipant",
    "participant_id",
    |_| Ok(Class::Inventory),
    &[
        OWNER_ID,
        Column::new("owner_incarnation", Type::Text).required(),
        ASSET_ID.indexed(),
        INCARNATION,
        Column::new("priority", Type::Int),
    ],
);

pub(in crate::disk) fn participant_id(owner: AssetRef, interface: AssetRef) -> String {
    format!("{}/{}", owner.asset, interface.asset)
}

/// The record of `interface` taking part in `owner`.
pub(in crate::disk) fn participant(owner: AssetRef, interface: AssetRef) -> Properties {
    let mut row = stored::resource_props(interface);
    row.insert(OWNER_ID.name.into(), text(owner.asset.to_string()));
    row.insert(
        "owner_incarnation".into(),
        text(owner.incarnation.to_string()),
    );
    row
}

pub(in crate::disk) fn participant_owner(row: &Properties) -> Result<AssetRef> {
    named(row, OWNER_ID.name, "owner_incarnation")
}

/// The group an address is shared through.
pub(in crate::disk) fn group_of(row: &Properties) -> Result<Option<AssetRef>> {
    row.contains_key(GROUP_ID.name)
        .then(|| named(row, GROUP_ID.name, "group_incarnation"))
        .transpose()
}

pub(in crate::disk) fn set_group(row: &mut Properties, group: AssetRef) {
    row.insert(GROUP_ID.name.into(), text(group.asset.to_string()));
    row.insert(
        "group_incarnation".into(),
        text(group.incarnation.to_string()),
    );
}

fn named(row: &Properties, asset: &str, incarnation: &str) -> Result<AssetRef> {
    Ok(AssetRef {
        asset: string(row, asset)?.parse().map_err(|_| Error::Corrupt)?,
        incarnation: string(row, incarnation)?
            .parse()
            .map_err(|_| Error::Corrupt)?,
    })
}

impl Tx<'_> {
    /// The resource with its network facts, unless none were recorded for it.
    pub(in crate::disk) fn network_facts(&self, target: AssetRef) -> Result<Option<Properties>> {
        let Some(row) = self.resource(target.asset)? else {
            return Ok(None);
        };
        let known = stored::resource(&row)? == target && resource::of_row(&row)?.holds_facts(&row);
        Ok(known.then_some(row))
    }

    /// Adds network facts to a resource whose revision the caller has advanced, or
    /// will, for the change these facts are part of.
    pub(in crate::disk) fn add_network_facts(
        &mut self,
        target: AssetRef,
        facts: Properties,
    ) -> Result<()> {
        let old = self.asset(target)?;
        let mut row = old.clone();
        row.extend(facts);
        self.save_resource(target, row, Some(&old))?;
        Ok(())
    }

    /// Replaces the network facts of a resource and advances its revision. `false`
    /// means they already were the same and nothing was written.
    pub(in crate::disk) fn save_network_facts(
        &mut self,
        target: AssetRef,
        facts: Properties,
        actor: &str,
        action: &str,
        now: u64,
    ) -> Result<bool> {
        let old = self.asset(target)?;
        let mut row = old.clone();
        resource::of_row(&old)?.replace_facts(&mut row, facts);
        if row == old {
            return Ok(false);
        }
        let revision = number(&old, "revision")?
            .checked_add(1)
            .ok_or(Error::Limit)?;
        row.insert("revision".into(), int(revision)?);
        self.save_resource(target, row, Some(&old))?;
        self.audit(&target.asset.to_string(), actor, action, revision, now)?;
        Ok(true)
    }

    /// The resource of this kind that holds the allocation. Only one may: every
    /// writer asks first, and an installation admits one change at a time.
    pub(in crate::disk) fn allocated(&self, kind: K, allocation: &str) -> Result<Option<AssetRef>> {
        // A block is written with its length and an address without one, so the type
        // they share tells them apart as well.
        let label = if BLOCK_KINDS.contains(&kind) {
            BLOCK
        } else {
            resource::of(kind as i32).ok_or(Error::Invalid)?.table.label
        };
        self.query(
            &format!(
                "MATCH (n:{label} {{{}:$allocation}}) RETURN {{asset_id:n.asset_id, incarnation:n.incarnation}} AS p LIMIT 1",
                ALLOCATION.name
            ),
            params([("allocation", text(allocation))]),
        )?
        .first()
        .map(stored::resource)
        .transpose()
    }

    /// Whether any network fact names this resource, which has to be released first.
    pub(in crate::disk) fn is_in_address_plan(&self, kind: i32, target: AssetRef) -> Result<bool> {
        let scope = || format!("{}/{}", target.asset, target.incarnation);
        let asset = || target.asset.to_string();
        let (named_by, value): (&[(&str, Column)], String) =
            match K::try_from(kind).map_err(|_| Error::Corrupt)? {
                K::AddressSpace => (&[(BLOCK, ADDRESS_SPACE)], scope()),
                K::L2Domain => (
                    &[
                        (BLOCK, LINK_SCOPE),
                        ("OmVlan", LINK_SCOPE),
                        ("OmAddressGroup", LINK_SCOPE),
                    ],
                    scope(),
                ),
                K::Vrf => (&[(BLOCK, ROUTING_CONTEXT)], scope()),
                K::IpAddress => (&[("OmAddressReference", BINDING)], scope()),
                K::AddressGroup => (&[("OmIpAddress", GROUP_ID)], asset()),
                K::Interface => (&[("OmAddressParticipant", ASSET_ID)], asset()),
                _ => return Ok(false),
            };
        for (label, column) in named_by {
            let found = self.query(
                &format!(
                    "MATCH (n:{label} {{{}:$value}}) RETURN {{}} AS p LIMIT 1",
                    column.name
                ),
                params([("value", text(&value))]),
            )?;
            if !found.is_empty() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The interfaces taking part in an address or an address group.
    pub(in crate::disk) fn participants(&self, owner: AssetRef) -> Result<Vec<Properties>> {
        let mut rows = self.find_by(&PARTICIPANT, &OWNER_ID, owner.asset.to_string())?;
        let incarnation: Value = text(owner.incarnation.to_string());
        rows.retain(|row| row.get("owner_incarnation") == Some(&incarnation));
        Ok(rows)
    }
}

#[cfg(test)]
mod tests;
