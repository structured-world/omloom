//! Every type this store declares in the database it was given.
use super::{
    audit, operations, scans,
    table::{Index, Table},
    workspace,
};
use coordinode_embed::{LabelDeclaration, PackageConstraint};

static TABLES: [&Table; 8] = [
    &audit::AUDIT,
    &operations::OPERATION,
    &operations::WORK,
    &operations::LEASE,
    &operations::RETRY,
    &scans::SCAN,
    &scans::CANDIDATE,
    &scans::CANDIDATE_VALUE,
];

fn tables() -> impl Iterator<Item = &'static Table> {
    TABLES.into_iter().chain(workspace::TABLES)
}

/// The type a retained inverse names.
pub(super) fn table(label: &str) -> Option<&'static Table> {
    tables().find(|table| table.label == label)
}

pub(super) fn labels() -> impl Iterator<Item = LabelDeclaration> {
    tables().map(Table::declaration)
}

pub(super) fn constraints() -> impl Iterator<Item = PackageConstraint> {
    tables().map(Table::unique)
}

pub(super) fn indexes() -> impl Iterator<Item = Index> {
    tables().flat_map(Table::indexes)
}
