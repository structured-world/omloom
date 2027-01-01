use super::*;
use crate::{
    Class,
    disk::{Store, open_database, tests::policy},
};
use coordinode_core::schema::definition::{LabelSchema, PropertyDef, PropertyType};
use coordinode_embed::{Intent, LabelDeclaration};
use std::sync::{Arc, Barrier};

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

fn rows(db: &Database, query: &str) -> Result<Vec<Properties>> {
    Ok(db
        .execute_cypher_shared(query, None, None, None, None)?
        .rows)
}

/// Declared types with their revisions, and the number of stored nodes.
type Contents = (Vec<(String, u64)>, Vec<Properties>);

/// Everything an attempt to open could have changed.
fn contents(db: &Database) -> Result<Contents> {
    let mut types: Vec<_> = db
        .label_schemas()?
        .into_iter()
        .map(|schema| (schema.name, schema.schema_revision))
        .collect();
    types.sort();
    Ok((types, rows(db, "MATCH (n) RETURN count(n) AS nodes")?))
}

fn organizations(db: &Database) -> Result<Vec<String>> {
    rows(
        db,
        "MATCH (n:OmOrganization) RETURN n.organization_id AS id",
    )?
    .iter()
    .map(|row| super::super::string(row, "id"))
    .collect()
}

fn publish(db: &Database, schema: LabelSchema) -> TestResult {
    let publication = db.publish_schema(SchemaPackage {
        labels: vec![LabelDeclaration {
            schema,
            intent: Intent::Ensure,
        }],
        ..Default::default()
    })?;
    assert!(
        db.await_schema(&publication, Duration::from_secs(20))?
            .all_ready()
    );
    Ok(())
}

fn write(db: &Database, statement: &str) -> Result<()> {
    db.execute_cypher_shared(statement, None, None, None, None)?;
    Ok(())
}

// Hosts starting on one shared handle at the same moment agree on one
// installation, and none of them reports a failure.
#[test]
fn concurrent_first_starts_converge_on_one_installation() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = Arc::new(open_database(dir.path())?);
    let start = Barrier::new(4);
    let opened = std::thread::scope(|scope| {
        let hosts: Vec<_> = (0..4)
            .map(|_| {
                scope.spawn(|| {
                    start.wait();
                    Store::from_database(db.clone(), policy()).map(|store| store.usage())
                })
            })
            .collect();
        hosts
            .into_iter()
            .map(|host| host.join().expect("host"))
            .collect::<Vec<_>>()
    });
    for usage in opened {
        assert_eq!(usage??.revision, 1);
    }
    assert_eq!(organizations(&db)?.len(), 1);
    assert_eq!(
        rows(&db, "MATCH (n:OmInstallation) RETURN id(n) AS id")?.len(),
        1
    );
    Ok(())
}

// A start interrupted after any of its steps is finished by the next one, and
// until then the database does not count as initialized.
#[test]
fn an_interrupted_start_is_completed() -> TestResult {
    for steps in 0..5 {
        let dir = tempfile::tempdir()?;
        let db = open_database(dir.path())?;
        if steps == 4 {
            // Published, with the types still being proved: the catalogue shows
            // them empty.
            db.publish_schema(package())?;
        } else if steps > 0 {
            declare(&db)?;
        }
        if steps == 2 {
            // Stopped between two indexes.
            write(
                &db,
                &schema::indexes().next().ok_or("an index")?.statement(),
            )?;
        }
        if steps == 3 {
            index(&db)?;
        }
        assert!(!inspect(&db)?, "stopped after step {steps}");
        drop(db);
        let store = Store::open(dir.path(), policy())?;
        assert!(inspect(&store.db)?);
        assert_eq!(organizations(&store.db)?.len(), 1);
        assert_eq!(store.usage()?.revision, 1);
    }
    Ok(())
}

// The inventory starts beside the data of the host that shares its database and
// leaves that data and its type as they were.
#[test]
fn a_shared_database_keeps_the_data_of_its_host() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = Arc::new(open_database(dir.path())?);
    let mut account = LabelSchema::new_node_id("HostAccount");
    account.add_property(PropertyDef::new("name", PropertyType::String).not_null());
    publish(&db, account)?;
    write(&db, "CREATE (:HostAccount {name:'operator'})")?;
    let hosted = || -> Result<_> {
        Ok((
            db.label_schemas()?
                .into_iter()
                .find(|schema| schema.name == "HostAccount")
                .map(|schema| (schema.schema_revision, schema.properties)),
            rows(
                &db,
                "MATCH (n:HostAccount) RETURN id(n) AS id, n.name AS name",
            )?,
        ))
    };
    let before = hosted()?;
    let store = Store::from_database(db.clone(), policy())?;
    assert_eq!(organizations(&db)?.len(), 1);
    assert!(store.assets(None, None, 10)?.assets.is_empty());
    assert_eq!(hosted()?, before);
    Ok(())
}

// Data of the earlier layout is refused without a write, from its database and
// from a backup of it: the build that wrote it can still open both.
#[test]
fn the_earlier_layout_is_refused_untouched() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = Arc::new(open_database(dir.path())?);
    let mut earlier = LabelSchema::new_node_id(EARLIER_LAYOUT);
    earlier.add_property(PropertyDef::new("key", PropertyType::String).not_null());
    publish(&db, earlier)?;
    write(&db, "CREATE (:OmRow {key:'installation'})")?;
    let before = contents(&db)?;
    assert!(matches!(
        Store::from_database(db.clone(), policy()),
        Err(Error::SchemaVersion)
    ));
    assert_eq!(contents(&db)?, before);

    let mut image = Vec::new();
    coordinode_embed::backup::export::export_binary(
        db.engine(),
        &db.interner()?,
        1,
        &db.engine().snapshot(),
        &mut image,
    )?;
    let copy = tempfile::tempdir()?;
    assert!(matches!(
        Store::restore(copy.path(), &image, policy(), image.len() as u64),
        Err(Error::SchemaVersion)
    ));
    assert!(organizations(&open_database(copy.path())?)?.is_empty());
    Ok(())
}

// A type of ours that means something else, or is missing beside an installation,
// belongs to another build. Nothing is declared over it.
#[test]
fn another_builds_types_are_refused_untouched() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = Arc::new(open_database(dir.path())?);
    let mut other = LabelSchema::new_node_id(INSTALLATION.label);
    other.add_property(PropertyDef::new(INSTALLATION.key, PropertyType::String).not_null());
    publish(&db, other)?;
    let before = contents(&db)?;
    assert!(matches!(
        Store::from_database(db.clone(), policy()),
        Err(Error::SchemaVersion)
    ));
    assert_eq!(contents(&db)?, before);

    let dir = tempfile::tempdir()?;
    let db = Arc::new(open_database(dir.path())?);
    let declaration = INSTALLATION.declaration();
    let organization = ORGANIZATION.declaration();
    publish(&db, declaration.schema)?;
    publish(&db, organization.schema)?;
    found(&db, "another build".into())?;
    let before = contents(&db)?;
    assert!(matches!(
        Store::from_database(db.clone(), policy()),
        Err(Error::SchemaVersion)
    ));
    assert_eq!(contents(&db)?, before);
    Ok(())
}

// Losing the installation or its organization is damage. Taking such a database for
// an empty one would orphan its records under a new identity.
#[test]
fn damage_is_never_taken_for_a_first_start() -> TestResult {
    for lost in [INSTALLATION.label, ORGANIZATION.label] {
        let dir = tempfile::tempdir()?;
        let store = Store::open(dir.path(), policy())?;
        write(&store.db, &format!("MATCH (n:{lost}) DELETE n"))?;
        let before = contents(&store.db)?;
        drop(store);
        assert!(
            matches!(Store::open(dir.path(), policy()), Err(Error::Corrupt)),
            "without {lost}"
        );
        assert_eq!(contents(&open_database(dir.path())?)?, before);
    }
    Ok(())
}

// A restore announced but never finished, a backup without an inventory and a raised
// quota all promise an existing installation: none of them may start an empty one.
#[test]
fn a_promised_installation_is_never_replaced_by_an_empty_one() -> TestResult {
    // A restore opens the new database first and announces itself before its data.
    let interrupted = tempfile::tempdir()?;
    drop(open_database(interrupted.path())?);
    std::fs::write(interrupted.path().join("RESTORE_REQUIRED"), b"")?;
    let refused = Store::open(interrupted.path(), policy()).err();
    assert!(matches!(refused, Some(Error::Missing)), "{refused:?}");

    let host = tempfile::tempdir()?;
    let db = open_database(host.path())?;
    write(&db, "CREATE (:HostData {name:'operator'})")?;
    let mut image = Vec::new();
    coordinode_embed::backup::export::export_binary(
        db.engine(),
        &db.interner()?,
        1,
        &db.engine().snapshot(),
        &mut image,
    )?;
    let copy = tempfile::tempdir()?;
    assert!(matches!(
        Store::restore(copy.path(), &image, policy(), image.len() as u64),
        Err(Error::Missing)
    ));

    let empty = tempfile::tempdir()?;
    let mut raised = policy();
    raised.classes[Class::Inventory as usize].rows += 1;
    assert!(matches!(
        Store::open_with_capacity_increase(empty.path(), &policy(), raised),
        Err(Error::Missing)
    ));
    for path in [interrupted.path(), copy.path(), empty.path()] {
        assert!(organizations(&open_database(path)?)?.is_empty());
    }
    Ok(())
}
