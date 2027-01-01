//! Every type this store declares in the database it was given.
use super::{
    audit, operations, scans,
    table::{Index, Table},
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

pub(super) fn labels() -> impl Iterator<Item = LabelDeclaration> {
    TABLES.into_iter().map(Table::declaration)
}

pub(super) fn constraints() -> impl Iterator<Item = PackageConstraint> {
    TABLES.into_iter().map(Table::unique)
}

pub(super) fn indexes() -> impl Iterator<Item = Index> {
    TABLES.into_iter().flat_map(Table::indexes)
}
