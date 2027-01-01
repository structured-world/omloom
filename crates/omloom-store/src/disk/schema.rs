//! Every type this store declares in the database it was given.
use super::{
    audit, custom, evidence, installation, ipam, link, operations, removed, resource, scans,
    table::{ASSET, Index, Table, unique},
    workspace,
};
use coordinode_embed::{LabelDeclaration, PackageConstraint};

static TABLES: [&Table; 17] = [
    &installation::INSTALLATION,
    &installation::ORGANIZATION,
    &audit::AUDIT,
    &removed::REMOVED,
    &link::ADDRESS,
    &ipam::PARTICIPANT,
    &custom::CUSTOM_VALUE,
    &evidence::SOURCE_CLAIM,
    &evidence::CLAIM_FRESHNESS,
    &evidence::SOURCE_MAPPING,
    &operations::OPERATION,
    &operations::WORK,
    &operations::LEASE,
    &operations::RETRY,
    &scans::SCAN,
    &scans::CANDIDATE,
    &scans::CANDIDATE_VALUE,
];

fn tables() -> impl Iterator<Item = &'static Table> {
    TABLES
        .into_iter()
        .chain(workspace::TABLES)
        .chain(workspace::PHYSICAL)
}

/// The type a retained inverse names.
pub(super) fn table(label: &str) -> Option<&'static Table> {
    tables()
        .chain(resource::RESOURCES.iter().map(|resource| &resource.table))
        .find(|table| table.label == label)
}

pub(super) fn labels() -> impl Iterator<Item = LabelDeclaration> {
    tables()
        .map(Table::declaration)
        .chain(resource::declarations())
}

/// A resource is unique across every kind, so its identity is constrained once,
/// on the type all kinds imply.
pub(super) fn constraints() -> impl Iterator<Item = PackageConstraint> {
    tables()
        .map(Table::unique)
        .chain([unique(ASSET, "asset_id")])
}

pub(super) fn indexes() -> impl Iterator<Item = Index> {
    tables().flat_map(Table::indexes).chain(resource::indexes())
}

/// Every index a reader can meet, those behind the unique keys included.
pub(super) fn readable() -> impl Iterator<Item = Index> {
    tables()
        .map(|table| Index::new(table.label, table.key))
        .chain([Index::new(ASSET, "asset_id")])
        .chain(indexes())
}
