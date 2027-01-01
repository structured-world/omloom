//! What makes a database an initialized one: the types, their indexes and, last,
//! the installation together with the organization its inventory belongs to.
use super::{
    Error, Properties, Result, int, link, params, props, schema,
    table::{Column, Table, Type, table},
    text,
};
use crate::CLASSES;
use coordinode_core::{graph::types::Value, txn::read_concern::ReadConcern};
use coordinode_embed::{CatalogObject, Database, DatabaseError, SchemaPackage};
use omloom_contracts::ids::AuthorityId;
use std::time::Duration;
#[cfg(test)]
mod tests;

/// The one record every change goes through: its revision orders them and its
/// counters admit them.
pub(super) static INSTALLATION: Table = table!(
    "OmInstallation",
    "singleton",
    // It holds the counters themselves and is admitted to none of them.
    |_| Err(Error::Corrupt),
    &[
        Column::new("revision", Type::Int).required(),
        Column::new("policy", Type::Text).required(),
        // The organization this installation decides for, named as the authority
        // of every accepted fact.
        Column::new("organization_id", Type::Text).required(),
        // Set by a restore until its outcomes are reconciled.
        Column::new("restored", Type::Flag).required(),
        Column::new("counts", Type::Ints).required(),
        Column::new("sizes", Type::Ints).required(),
    ],
);

/// The first node of the inventory hierarchy. It is no resource: nothing places,
/// counts or removes it, and belonging to it gives no rights.
pub(super) static ORGANIZATION: Table = table!(
    "OmOrganization",
    "organization_id",
    |_| Err(Error::Corrupt),
    &[],
);

/// The value of the unique key that only one installation can have.
pub(super) const SINGLETON: &str = "installation";

/// The type that held every record in the earlier layout.
const EARLIER_LAYOUT: &str = "OmRow";

/// What to do with a database that holds no installation.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Absent {
    Initialize,
    /// The caller was promised an existing one.
    Refuse,
}

/// Whether this database is initialized, established without writing to it. Only
/// one without any record of ours may be initialized: a record without an
/// installation is what damage leaves, never an interrupted start, because the
/// installation is created before anything else can be.
pub(super) fn inspect(db: &Database) -> Result<bool> {
    let mut current = db.label_schemas()?;
    // A published type stays empty until the engine has proved it against the stored
    // nodes, in a start beside this one or after an interrupted one. What it is
    // declared as is the candidate being proved.
    for schema in &mut current {
        if let Some(candidate) = schema.candidate_schema() {
            *schema = candidate;
        }
    }
    if current.iter().any(|schema| schema.name == EARLIER_LAYOUT) {
        return Err(Error::SchemaVersion);
    }
    let (mut declared, mut complete) = (Vec::new(), true);
    for declaration in schema::labels() {
        match current
            .iter()
            .find(|schema| schema.name == declaration.schema.name)
        {
            Some(schema) if schema.properties == declaration.schema.properties => {
                declared.push(schema.name.as_str());
            }
            Some(_) => return Err(Error::SchemaVersion),
            None => complete = false,
        }
    }
    if declared.contains(&INSTALLATION.label) && holds(db, INSTALLATION.label)? {
        // Initialized by a build with other types.
        if !complete {
            return Err(Error::SchemaVersion);
        }
        let organization = db.execute_cypher_shared(
            "MATCH (i:OmInstallation) MATCH (o:OmOrganization {organization_id:i.organization_id}) RETURN id(o) AS id LIMIT 1",
            None,
            None,
            None,
            None,
        )?;
        return if organization.rows.is_empty() {
            Err(Error::Corrupt)
        } else {
            Ok(true)
        };
    }
    for label in &declared {
        if holds(db, label)? {
            // Another host may have initialized the database since the first look.
            return if declared.contains(&INSTALLATION.label) && holds(db, INSTALLATION.label)? {
                Ok(true)
            } else {
                Err(Error::Corrupt)
            };
        }
    }
    Ok(false)
}

/// Runs a step that hosts starting together may take at the same time. The engine
/// refuses all but one and applies nothing of the others; repeated, the step finds
/// its work done.
fn converge<T>(
    mut step: impl FnMut() -> core::result::Result<T, DatabaseError>,
) -> core::result::Result<T, DatabaseError> {
    loop {
        match step() {
            Err(DatabaseError::TransactionConflict { .. }) => {}
            outcome => return outcome,
        }
    }
}

fn holds(db: &Database, label: &str) -> Result<bool> {
    let found = db.execute_cypher_shared(
        &format!("MATCH (n:{label}) RETURN id(n) AS id LIMIT 1"),
        None,
        None,
        None,
        None,
    )?;
    Ok(!found.rows.is_empty())
}

/// Declares every type. Repeated over the same types it changes nothing, so an
/// interrupted initialization goes on from here.
pub(super) fn declare(db: &Database) -> Result<()> {
    let publication = converge(|| db.publish_schema(package()))?;
    if db
        .await_schema(&publication, Duration::from_secs(20))?
        .all_ready()
    {
        Ok(())
    } else {
        Err(Error::SchemaVersion)
    }
}

fn package() -> SchemaPackage {
    SchemaPackage {
        labels: schema::labels().collect(),
        edge_types: link::declarations(),
        constraints: schema::constraints().collect(),
    }
}

/// Creates the indexes that are still missing.
pub(super) fn index(db: &Database) -> Result<()> {
    for index in schema::indexes() {
        let statement = index.statement();
        match converge(|| db.execute_cypher_shared(&statement, None, None, None, None)) {
            Ok(_) => {}
            Err(DatabaseError::CatalogObjectExists {
                object: CatalogObject::Index,
                name,
            }) if name == index.name => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

/// Creates the installation and its organization, both or neither. Of several
/// concurrent ones a single one succeeds and the others find what it created.
/// Returns the time of its own commit for [`read`].
pub(super) fn found(db: &Database, policy: String) -> Result<Option<u64>> {
    let organization = AuthorityId::generate().to_string();
    let installation = props([
        (INSTALLATION.key, text(SINGLETON)),
        ("revision", int(1)?),
        ("policy", text(policy)),
        ("organization_id", text(&organization)),
        ("restored", Value::Bool(false)),
        ("counts", Value::Array(vec![Value::Int(0); CLASSES])),
        ("sizes", Value::Array(vec![Value::Int(0); CLASSES])),
    ]);
    let records = [
        (
            &ORGANIZATION,
            props([(ORGANIZATION.key, text(organization))]),
        ),
        (&INSTALLATION, installation),
    ];
    loop {
        match create(db, &records).map_err(Error::from) {
            // The engine refuses already while the other one is still writing, and
            // that one may yet fail: only its stored installation ends the attempt.
            Err(Error::Conflict) if !holds(db, INSTALLATION.label)? => std::thread::yield_now(),
            Err(Error::Conflict) => return Ok(None),
            outcome => return outcome.map(Some),
        }
    }
}

fn create(
    db: &Database,
    records: &[(&Table, Properties)],
) -> core::result::Result<u64, DatabaseError> {
    let transaction = db.begin_transaction()?;
    for (table, row) in records {
        let values = row.clone().into_iter().collect();
        if let Err(error) =
            db.execute_in_transaction(transaction, &table.creation(row), Some(values))
        {
            // A refused statement has usually ended the transaction already.
            return match db.rollback_transaction(transaction) {
                Ok(_) | Err(DatabaseError::TransactionAborted { .. }) => Err(error),
                Err(cleanup) => Err(cleanup),
            };
        }
    }
    db.commit_transaction(transaction)
        .map(|receipt| receipt.commit_ts.as_raw())
}

/// The engine stores a member-local recovery guard before the first use of an
/// index. Using each once here keeps that write out of the first read.
pub(super) fn arm_indexes(db: &Database) -> Result<()> {
    for index in schema::readable() {
        let probe = index.probe();
        converge(|| {
            db.execute_cypher_shared(&probe, params([("value", text(""))]), None, None, None)
        })?;
    }
    Ok(())
}

/// Reads the installation as it stands `after` a commit. Without naming one, a read
/// stops below every commit still in flight and can miss a finished later one.
pub(super) fn read(db: &Database, after: Option<u64>) -> Result<Properties> {
    let concern = ReadConcern {
        after_ts: after,
        ..ReadConcern::local()
    };
    let rows = db
        .execute_cypher_shared(
            INSTALLATION.statements.find,
            params([("key", text(SINGLETON))]),
            None,
            Some(&concern),
            None,
        )?
        .rows;
    super::unpack(rows)?.pop().ok_or(Error::Corrupt)
}
