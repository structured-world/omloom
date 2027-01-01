use super::*;
mod equipment;

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

const ROWS: u64 = 256;

fn policy() -> Policy {
    Policy {
        classes: [crate::Budget {
            rows: ROWS,
            bytes: 1_048_576,
        }; CLASSES],
        total_bytes: 8_388_608,
        detail_age_ms: 1000,
        physical_reservation_max_ms: 1000,
        review_age_ms: 500,
        review_per_source: crate::Budget {
            rows: 128,
            bytes: 1_048_576,
        },
        batch_rows: 128,
    }
}

fn fill(store: &Store, rows: std::ops::Range<u64>) -> Result<()> {
    let mut tx = store.begin()?;
    for index in rows {
        tx.put(
            &format!("filler/{index}"),
            "fillers",
            Class::Inventory,
            Properties::new(),
        )?;
    }
    tx.commit()?;
    Ok(())
}

// A full installation is unblocked only by an explicit increase against the
// policy it was opened with; nothing else about it may change on the way.
#[test]
fn capacity_increase_admits_more_and_keeps_policy_and_restore_fence() -> TestResult {
    let dir = tempfile::tempdir()?;
    let initial = policy();
    let store = Store::open(dir.path(), initial.clone())?;
    fill(&store, 0..ROWS)?;
    assert!(matches!(fill(&store, ROWS..ROWS + 1), Err(Error::Limit)));
    let full = store.usage()?;
    drop(store);

    let mut raised = initial.clone();
    raised.classes[Class::Inventory as usize].rows += 1;
    assert!(
        matches!(
            Store::open(dir.path(), raised.clone()),
            Err(Error::PolicyChanged)
        ),
        "a larger budget is never adopted silently"
    );
    let store = Store::open_with_capacity_increase(dir.path(), &initial, raised.clone())?;
    assert_eq!(store.usage()?.rows, full.rows);
    assert_eq!(store.usage()?.bytes, full.bytes);
    fill(&store, ROWS..ROWS + 1)?;
    assert!(matches!(
        fill(&store, ROWS + 1..ROWS + 2),
        Err(Error::Limit)
    ));
    let mut tx = store.begin()?;
    tx.root.insert("restored".into(), Value::Bool(true));
    tx.changed = true;
    tx.commit()?;
    drop(store);

    let mut wider = raised.clone();
    wider.classes[Class::Inventory as usize].rows += 1;
    wider.total_bytes += 4096;
    let store = Store::open_with_capacity_increase(dir.path(), &raised, wider.clone())?;
    assert!(
        matches!(
            fill(&store, ROWS + 1..ROWS + 2),
            Err(Error::RecoveryRequired)
        ),
        "more room must not release a restored installation"
    );
    let before = store.usage()?;
    drop(store);

    let mut other = wider.clone();
    other.detail_age_ms += 1;
    for (previous, next) in [(&wider, other), (&wider, raised.clone())] {
        assert!(
            matches!(
                Store::open_with_capacity_increase(dir.path(), previous, next),
                Err(Error::Invalid)
            ),
            "only ceilings may change, and only upwards"
        );
    }
    let mut beyond = wider.clone();
    beyond.total_bytes += 4096;
    assert!(matches!(
        Store::open_with_capacity_increase(dir.path(), &raised, beyond),
        Err(Error::PolicyChanged)
    ));
    assert_eq!(Store::open(dir.path(), wider)?.usage()?, before);
    Ok(())
}

// A database declared by another build is refused before anything is written to
// it: that build can still open what it left.
#[test]
fn a_database_with_another_schema_is_refused_untouched() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    fill(&store, 0..1)?;
    let current = store
        .db
        .label_schemas()?
        .into_iter()
        .find(|schema| schema.name == "OmRow")
        .ok_or("schema")?;
    let mut declaration = LabelSchema::new_node_id("OmRow");
    declaration.properties = current.properties;
    declaration.properties.remove("broadcast");
    let publication = store.db.publish_schema(SchemaPackage {
        labels: vec![LabelDeclaration {
            schema: declaration,
            intent: Intent::Change {
                expected_revision: current.schema_revision,
            },
        }],
        ..Default::default()
    })?;
    assert!(
        store
            .db
            .await_schema(&publication, Duration::from_secs(20))?
            .all_ready()
    );
    drop(store);
    let catalogue = || -> std::result::Result<_, Box<dyn std::error::Error>> {
        let db = Database::open(dir.path())?;
        let mut labels: Vec<_> = db
            .label_schemas()?
            .into_iter()
            .map(|schema| (schema.name, schema.schema_revision))
            .collect();
        labels.sort();
        let rows = db
            .execute_cypher_shared(
                "MATCH (n:OmRow {key:'filler/0'}) RETURN n.revision AS revision",
                None,
                None,
                None,
                None,
            )?
            .rows
            .len();
        Ok((labels, rows))
    };
    let before = catalogue()?;
    assert_eq!(before.1, 1);
    assert!(matches!(
        Store::open(dir.path(), policy()),
        Err(Error::SchemaVersion)
    ));
    assert_eq!(catalogue()?, before);
    Ok(())
}

// Exhausting a supported statement memory ceiling is admission failure, not corruption.
#[test]
fn statement_memory_exhaustion_is_a_resource_limit() {
    let error = Error::from(DatabaseError::Budget(
        coordinode_core::budget::BudgetStop::Memory {
            requested: 4096,
            used: 8192,
            limit: 8192,
        },
    ));
    assert!(matches!(error, Error::Limit));
}
