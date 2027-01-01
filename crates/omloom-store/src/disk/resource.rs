//! The node type of each resource kind, the accepted values it can hold and the
//! only way a resource is written.
//!
//! An accepted value is two properties: the value itself and `<field>_authority`.
//! No authority means nothing was accepted; an authority without a value is an
//! explicit clear. A qualified equipment reference replaces the plain value and
//! stays whole in `<field>_claim`, because its basis qualifies every part of it.
use super::{
    Error, Properties, Result, Tx, ipam, number, params,
    stored::{self, ASSET_ID, INCARNATION},
    table::{ASSET, Column, Index, Table, Type},
    text,
};
use crate::Class;
use coordinode_core::{
    graph::types::Value,
    schema::definition::{LabelSchema, SchemaMode},
};
use coordinode_embed::{Intent, LabelDeclaration};
use omloom_contracts::{
    ids::{AssetId, AssetRef},
    wire::{self, AssetKind as K, field},
};
use prost::Message;
use std::collections::{BTreeMap, BTreeSet};

/// One value an engineer or a source can have accepted for a resource.
#[derive(Debug)]
pub(in crate::disk) struct Accepted {
    pub(in crate::disk) name: &'static str,
    pub(in crate::disk) authority: &'static str,
    kind: Type,
    /// Where a qualified equipment reference stands in place of the value.
    claim: Option<&'static str>,
}

/// Declares a group of accepted values together with the columns that hold them.
macro_rules! accepted {
    ($values:ident, $columns:ident: $($name:literal $kind:ident $($claim:ident)?),+ $(,)?) => {
        const $values: &[Accepted] = &[$(Accepted {
            name: $name,
            authority: concat!($name, "_authority"),
            kind: Type::$kind,
            claim: accepted!(@claim $name $($claim)?),
        }),+];
        const $columns: &[Column] = &[$(
            Column::new($name, Type::$kind),
            Column::new(concat!($name, "_authority"), Type::Text),
            $(accepted!(@column $name $claim),)?
        )+];
    };
    (@claim $name:literal) => { None };
    (@claim $name:literal qualified) => { Some(concat!($name, "_claim")) };
    (@column $name:literal qualified) => {
        Column::new(concat!($name, "_claim"), Type::Bytes)
    };
}

/// Facts every resource has beside its identity, whatever its kind.
const COMMON: &[Column] = &[
    INCARNATION,
    Column::new("kind", Type::Int).required(),
    Column::new("adoption", Type::Int).required(),
    Column::new("revision", Type::Int).required(),
    // Case-folded name the lists order by; absent while the resource is unnamed.
    Column::new("name_sort", Type::Text),
];
accepted!(NAMED, NAMED_COLUMNS: "name" Text, "description" Text);
accepted!(EQUIPMENT, EQUIPMENT_COLUMNS:
    "manufacturer" Text qualified,
    "family" Text qualified,
    "generation" Text qualified,
    "model" Text qualified,
    "variant" Text qualified,
    "drive_bays" Int qualified,
    "drive_bus" Text qualified,
    "height" Text qualified,
    "width" Text qualified,
    "depth" Text qualified,
    "weight" Text qualified,
    "power_rating" Text qualified,
);
accepted!(SERIAL, SERIAL_COLUMNS: "serial" Text);
accepted!(CUSTODY, CUSTODY_COLUMNS:
    "lifecycle" Text,
    "warranty_until" Text,
    "support_until" Text,
    "contract_reference" Text,
    "purpose" Text,
    "supplier" Text,
    "purchase_reference" Text,
    "lifecycle_date" Text,
    "disposal_reference" Text,
);
accepted!(MODEL, MODEL_COLUMNS: "model" Text);
accepted!(INSTALLATION, INSTALLATION_COLUMNS:
    "installation_kind" Text,
    "installation_scope" Text,
    "virtualization_role" Text,
    "cpu_model" Text,
    "logical_cpus" Int,
    "visible_memory_bytes" Int,
);
accepted!(PRODUCT, PRODUCT_COLUMNS:
    "publisher" Text,
    "raw_name" Text,
    "normalization_basis" Text,
);
accepted!(RELEASE, RELEASE_COLUMNS:
    "version" Text,
    "raw_version" Text,
    "edition" Text,
    "architecture" Text,
    "artifact_digest" Text,
    "normalization_basis" Text,
);
accepted!(WORKLOAD, WORKLOAD_COLUMNS:
    "workload_kind" Text,
    "compose_project" Text,
    "compose_service" Text,
    "compose_files" Text,
    "working_directory" Text,
    "repository_reference" Text,
    "source_revision" Text,
    "dockerfile_path" Text,
    "invocation_reference" Text,
    "image_digest" Text,
    "lifecycle" Text,
    "contract_reference" Text,
);
accepted!(CONTAINER, CONTAINER_COLUMNS:
    "runtime_object_id" Text,
    "runtime_lifetime" Text,
    "image_digest" Text,
    "lifecycle" Text,
);
accepted!(DOMAIN, DOMAIN_COLUMNS: "dns_name" Text);
accepted!(ADDRESS_REFERENCE, ADDRESS_REFERENCE_COLUMNS: "vlan_tag" Int);

/// One resource kind: its node type and the accepted values that type can hold.
#[derive(Debug)]
pub(in crate::disk) struct Resource {
    kind: K,
    pub(in crate::disk) table: Table,
    values: &'static [&'static [Accepted]],
    /// What the address plan records on this kind; the first one is there whenever
    /// any is.
    facts: &'static [Column],
}

macro_rules! resource {
    ($kind:ident, $label:literal $(, $values:ident $columns:ident)*) => {
        resource!($kind, $label $(, $values $columns)*; &[])
    };
    ($kind:ident, $label:literal $(, $values:ident $columns:ident)*; $facts:expr) => {
        Resource {
            kind: K::$kind,
            table: Table {
                label: $label,
                key: "asset_id",
                class: |_| Ok(Class::Inventory),
                columns: &[COMMON, NAMED_COLUMNS $(, $columns)*, $facts],
                // The identity is unique across every kind, so the common type
                // carries the index these statements are answered from.
                statements: crate::disk::table::Statements {
                    find: "MATCH (n:OmAsset {asset_id:$key}) RETURN properties(n) AS p",
                    replace: "MATCH (n:OmAsset {asset_id:$key}) SET n = $p",
                    remove: "MATCH (n:OmAsset {asset_id:$key}) DELETE n",
                },
            },
            values: &[NAMED $(, $values)*],
            facts: $facts,
        }
    };
}

/// Every delivered kind in the order of its number, which starts at one.
pub(in crate::disk) static RESOURCES: [Resource; 30] = [
    resource!(Site, "OmSite"),
    resource!(Rack, "OmRack", SERIAL SERIAL_COLUMNS),
    resource!(
        Device, "OmDevice",
        EQUIPMENT EQUIPMENT_COLUMNS, SERIAL SERIAL_COLUMNS, CUSTODY CUSTODY_COLUMNS
    ),
    resource!(Port, "OmPort", SERIAL SERIAL_COLUMNS),
    resource!(Interface, "OmInterface"),
    resource!(
        VirtualMachine, "OmVirtualMachine",
        CUSTODY CUSTODY_COLUMNS, MODEL MODEL_COLUMNS
    ),
    resource!(IpAddress, "OmIpAddress"; ipam::IP_ADDRESS),
    resource!(Vrf, "OmVrf"),
    resource!(Vlan, "OmVlan"; ipam::VLAN),
    resource!(Prefix, "OmPrefix"; ipam::PREFIX),
    resource!(Cable, "OmCable", SERIAL SERIAL_COLUMNS),
    resource!(PowerFeed, "OmPowerFeed"),
    resource!(Service, "OmService"),
    resource!(Storage, "OmStorage"),
    resource!(Cluster, "OmCluster"),
    resource!(Lag, "OmLag"),
    resource!(Location, "OmLocation"),
    resource!(AddressSpace, "OmAddressSpace"),
    resource!(L2Domain, "OmL2Domain"),
    resource!(AddressGroup, "OmAddressGroup"; ipam::ADDRESS_GROUP),
    resource!(
        AddressReference, "OmAddressReference",
        ADDRESS_REFERENCE ADDRESS_REFERENCE_COLUMNS; ipam::ADDRESS_REFERENCE
    ),
    resource!(
        SoftwareInstallation, "OmSoftwareInstallation",
        INSTALLATION INSTALLATION_COLUMNS, CUSTODY CUSTODY_COLUMNS, MODEL MODEL_COLUMNS
    ),
    resource!(Domain, "OmDomain", DOMAIN DOMAIN_COLUMNS),
    resource!(ProviderAccount, "OmProviderAccount"),
    resource!(SoftwareProduct, "OmSoftwareProduct", PRODUCT PRODUCT_COLUMNS),
    resource!(SoftwareRelease, "OmSoftwareRelease", RELEASE RELEASE_COLUMNS),
    resource!(Workload, "OmWorkload", WORKLOAD WORKLOAD_COLUMNS),
    resource!(Container, "OmContainer", CONTAINER CONTAINER_COLUMNS),
    resource!(
        PhysicalComponent, "OmPhysicalComponent",
        EQUIPMENT EQUIPMENT_COLUMNS, SERIAL SERIAL_COLUMNS
    ),
    resource!(PhysicalPosition, "OmPhysicalPosition"),
];

/// The type of a kind; the unspecified kind has none.
pub(in crate::disk) fn of(kind: i32) -> Option<&'static Resource> {
    let resource = RESOURCES.get(usize::try_from(kind).ok()?.checked_sub(1)?)?;
    debug_assert_eq!(resource.kind as i32, kind);
    Some(resource)
}

/// Whether the records of this table are resources.
pub(in crate::disk) fn is_kind(table: &Table) -> bool {
    RESOURCES
        .iter()
        .any(|resource| resource.table.label == table.label)
}

/// The type of a resource already stored.
pub(in crate::disk) fn of_row(row: &Properties) -> Result<&'static Resource> {
    i32::try_from(number(row, "kind")?)
        .ok()
        .and_then(of)
        .ok_or(Error::Corrupt)
}

impl Resource {
    pub(in crate::disk) fn values(&self) -> impl Iterator<Item = &'static Accepted> + use<> {
        self.values.iter().copied().flatten()
    }

    /// The named built-in value, unless this kind has no such value.
    pub(in crate::disk) fn value(&self, name: &str) -> Option<&'static Accepted> {
        self.values().find(|value| value.name == name)
    }

    /// Whether the address plan records this on the kind.
    pub(in crate::disk) fn has_fact(&self, name: &str) -> bool {
        self.facts.iter().any(|fact| fact.name == name)
    }

    /// Whether the address plan has recorded anything on this stored resource.
    pub(in crate::disk) fn holds_facts(&self, row: &Properties) -> bool {
        self.facts
            .first()
            .is_some_and(|fact| row.contains_key(fact.name))
    }

    /// Puts other network facts in place of all the recorded ones.
    pub(in crate::disk) fn replace_facts(&self, row: &mut Properties, facts: Properties) {
        for fact in self.facts {
            row.remove(fact.name);
        }
        row.extend(facts);
    }
}

/// The built-in value known under this name, for a condition on resources of any kind.
/// Where only some kinds can qualify it, this is the form that can be qualified.
pub(in crate::disk) fn built_in(name: &str) -> Option<&'static Accepted> {
    RESOURCES
        .iter()
        .flat_map(Resource::values)
        .filter(|value| value.name == name)
        .max_by_key(|value| value.claim.is_some())
}

/// The accepted built-in values of a stored resource the caller asks for. Any other is
/// left undecoded, so its contents cannot show through an error.
pub(in crate::disk) fn accepted_values(
    row: &Properties,
    include: impl Fn(&str) -> bool,
) -> Result<Vec<wire::IntendedField>> {
    of_row(row)?
        .values()
        .filter(|value| include(value.name))
        .filter_map(|value| value.read(row).transpose())
        .collect()
}

/// One accepted built-in value of a stored resource.
pub(in crate::disk) fn accepted_value(
    row: &Properties,
    name: &str,
) -> Result<Option<wire::IntendedField>> {
    of_row(row)?
        .value(name)
        .map_or(Ok(None), |value| value.read(row))
}

impl Accepted {
    /// Puts one accepted value into the resource, replacing whatever stood there.
    /// `false` means the same value stood there under the same authority.
    pub(in crate::disk) fn store(
        &self,
        row: &mut Properties,
        value: &field::Value,
        authority: &str,
    ) -> Result<bool> {
        let (plain, claim) = match (self.kind, value) {
            (Type::Text, field::Value::Text(value)) => (Some(text(value)), None),
            (Type::Int, field::Value::Integer(value)) => (Some(Value::Int(*value)), None),
            (_, field::Value::Equipment(value)) if self.claim.is_some() => {
                let bytes =
                    omloom_contracts::equipment::encode(value).map_err(|_| Error::Invalid)?;
                (None, Some(Value::Binary(bytes)))
            }
            (_, field::Value::Clear(0)) => (None, None),
            _ => return Err(Error::Invalid),
        };
        if row.get(self.authority).and_then(Value::as_str) == Some(authority)
            && row.get(self.name) == plain.as_ref()
            && self.claim.and_then(|name| row.get(name)) == claim.as_ref()
        {
            return Ok(false);
        }
        self.withdraw(row);
        if let Some(plain) = plain {
            if self.name == "name"
                && let Some(name) = plain.as_str()
            {
                row.insert("name_sort".into(), text(name.to_lowercase()));
            }
            row.insert(self.name.into(), plain);
        }
        if let (Some(name), Some(claim)) = (self.claim, claim) {
            row.insert(name.into(), claim);
        }
        row.insert(self.authority.into(), text(authority));
        Ok(true)
    }

    /// Holds for the resources bound to `alias` that accepted exactly this plain value or
    /// this explicit clear.
    pub(in crate::disk) fn condition(
        &self,
        alias: &str,
        value: &wire::Field,
        parameter: impl FnOnce(Value) -> String,
    ) -> Result<String> {
        let (name, authority) = (self.name, self.authority);
        let accepted = format!("{alias}.{authority} IS NOT NULL");
        Ok(match value.value.as_ref().ok_or(Error::Invalid)? {
            field::Value::Text(value) if self.kind == Type::Text => {
                format!("{accepted} AND {alias}.{name}={}", parameter(text(value)))
            }
            field::Value::Integer(value) if self.kind == Type::Int => {
                format!(
                    "{accepted} AND {alias}.{name}={}",
                    parameter(Value::Int(*value))
                )
            }
            field::Value::Clear(0) => {
                let unqualified = self
                    .claim
                    .map(|claim| format!(" AND {alias}.{claim} IS NULL"))
                    .unwrap_or_default();
                format!("{accepted} AND {alias}.{name} IS NULL{unqualified}")
            }
            _ => return Err(Error::Invalid),
        })
    }

    /// Withdraws the accepted value together with its authority.
    pub(in crate::disk) fn withdraw(&self, row: &mut Properties) {
        row.remove(self.name);
        row.remove(self.authority);
        if let Some(claim) = self.claim {
            row.remove(claim);
        }
        if self.name == "name" {
            row.remove("name_sort");
        }
    }

    /// The accepted value and the authority that accepted it.
    pub(in crate::disk) fn read(&self, row: &Properties) -> Result<Option<wire::IntendedField>> {
        let authority = match row.get(self.authority) {
            None | Some(Value::Null) => return Ok(None),
            Some(Value::String(authority)) => authority.clone(),
            Some(_) => return Err(Error::Corrupt),
        };
        let claim = self.claim.and_then(|claim| row.get(claim));
        let value = match (claim, row.get(self.name)) {
            (Some(Value::Binary(bytes)), None | Some(Value::Null)) => {
                omloom_contracts::equipment::check_encoded(bytes).map_err(|_| Error::Corrupt)?;
                let value =
                    wire::EquipmentClaim::decode(bytes.as_slice()).map_err(|_| Error::Corrupt)?;
                omloom_contracts::equipment::validate_field(self.name, &value)
                    .map_err(|_| Error::Corrupt)?;
                field::Value::Equipment(value)
            }
            (None | Some(Value::Null), None | Some(Value::Null)) => field::Value::Clear(0),
            (None | Some(Value::Null), Some(Value::String(value))) if self.kind == Type::Text => {
                field::Value::Text(value.clone())
            }
            (None | Some(Value::Null), Some(Value::Int(value))) if self.kind == Type::Int => {
                field::Value::Integer(*value)
            }
            _ => return Err(Error::Corrupt),
        };
        Ok(Some(wire::IntendedField {
            field: Some(wire::Field {
                name: self.name.into(),
                value: Some(value),
            }),
            authority_id: authority,
        }))
    }
}

/// The type every resource kind implies. It declares what all of them share and
/// holds their one identity constraint.
pub(in crate::disk) fn common_declaration() -> LabelDeclaration {
    let mut schema = LabelSchema::new_node_id(ASSET);
    schema.set_mode(SchemaMode::Strict);
    for column in [ASSET_ID].iter().chain(COMMON).chain(NAMED_COLUMNS) {
        schema.add_property(column.definition());
    }
    LabelDeclaration {
        schema,
        intent: Intent::Ensure,
    }
}

pub(in crate::disk) fn declarations() -> impl Iterator<Item = LabelDeclaration> {
    [common_declaration(), ipam::block_declaration()]
        .into_iter()
        .chain(RESOURCES.iter().map(|resource| {
            let mut declaration = resource.table.declaration();
            let mut implied = vec![ASSET.into()];
            if ipam::BLOCK_KINDS.contains(&resource.kind) {
                implied.push(ipam::BLOCK.into());
            }
            declaration.schema.set_implies(implied);
            declaration
        }))
}

/// Accepted values an identity candidate is looked up by, each on the kinds that
/// can be such a candidate. The name is shared, so one index serves every kind.
static CANDIDATE_VALUES: [(&str, &str); 10] = [
    (ASSET, "name"),
    ("OmDevice", "manufacturer"),
    ("OmDevice", "model"),
    ("OmDevice", "serial"),
    ("OmVirtualMachine", "model"),
    ("OmSoftwareInstallation", "model"),
    ("OmSoftwareInstallation", "installation_kind"),
    ("OmSoftwareInstallation", "cpu_model"),
    ("OmSoftwareInstallation", "logical_cpus"),
    ("OmSoftwareInstallation", "visible_memory_bytes"),
];

/// Node types to look an accepted value up in when candidates are of these kinds.
pub(in crate::disk) fn candidate_labels(
    kinds: &[i32],
    name: &str,
) -> impl Iterator<Item = &'static str> {
    CANDIDATE_VALUES
        .iter()
        .filter(move |(label, property)| {
            *property == name
                && (*label == ASSET
                    || kinds
                        .iter()
                        .any(|kind| of(*kind).is_some_and(|kind| kind.table.label == *label)))
        })
        .map(|(label, _)| *label)
}

pub(in crate::disk) fn indexes() -> impl Iterator<Item = Index> {
    CANDIDATE_VALUES
        .iter()
        .chain(&ipam::LOOKUPS)
        .map(|(label, property)| Index::new(label, property))
}

impl Tx<'_> {
    /// The stored resource under this identity, whatever life it is in.
    pub(in crate::disk) fn resource(&self, asset: AssetId) -> Result<Option<Properties>> {
        Ok(self
            .query(
                "MATCH (n:OmAsset {asset_id:$asset}) RETURN properties(n) AS p",
                params([("asset", text(asset.to_string()))]),
            )?
            .pop())
    }

    /// Stored resources of these identities, whatever life each is in.
    pub(in crate::disk) fn resources_by_id(
        &self,
        targets: impl IntoIterator<Item = AssetRef>,
    ) -> Result<BTreeMap<AssetId, Properties>> {
        let ids: BTreeSet<_> = targets.into_iter().map(|target| target.asset).collect();
        if ids.is_empty() {
            return Ok(BTreeMap::new());
        }
        let ids = ids.into_iter().map(|id| text(id.to_string())).collect();
        self.query(
            "UNWIND $assets AS asset MATCH (n:OmAsset {asset_id:asset}) RETURN properties(n) AS p",
            params([("assets", Value::Array(ids))]),
        )?
        .into_iter()
        .map(|row| Ok((stored::resource(&row)?.asset, row)))
        .collect()
    }

    /// Stores a resource. A resource that changes kind leaves its old type: the
    /// two types declare different values, and nothing of it is carried over that
    /// the caller did not put into `row`.
    pub(in crate::disk) fn save_resource(
        &mut self,
        target: AssetRef,
        row: Properties,
        old: Option<&Properties>,
    ) -> Result<bool> {
        let key = target.asset.to_string();
        let next = of_row(&row)?;
        let Some(before) = old else {
            return self.save_against(&next.table, &key, row, None);
        };
        let prior = of_row(before)?;
        if prior.kind == next.kind {
            return self.save_against(&next.table, &key, row, old);
        }
        self.remove_against(&prior.table, &key, before)?;
        self.save_against(&next.table, &key, row, None)
    }

    pub(in crate::disk) fn remove_resource(
        &mut self,
        target: AssetRef,
        old: &Properties,
    ) -> Result<()> {
        self.remove_against(&of_row(old)?.table, &target.asset.to_string(), old)
    }
}

#[cfg(test)]
mod tests;
