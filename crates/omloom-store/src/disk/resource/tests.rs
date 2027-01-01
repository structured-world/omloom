use super::*;
use crate::disk::{props, stored::resource_props};
use crate::{Budget, CLASSES, Policy, disk::Store};
use omloom_contracts::ids::IncarnationId;

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

const AUTHORITY: &str = "authority";

fn store(path: &std::path::Path) -> Result<Store> {
    Store::open(
        path,
        Policy {
            classes: [Budget {
                rows: 256,
                bytes: 1_048_576,
            }; CLASSES],
            total_bytes: 8_388_608,
            detail_age_ms: 1000,
            physical_reservation_max_ms: 1000,
            review_age_ms: 500,
            review_per_source: Budget {
                rows: 128,
                bytes: 1_048_576,
            },
            batch_rows: 128,
        },
    )
}

fn target() -> AssetRef {
    AssetRef {
        asset: AssetId::generate(),
        incarnation: IncarnationId::generate(),
    }
}

fn row(target: AssetRef, kind: K) -> Properties {
    let mut row = resource_props(target);
    row.extend(props([
        ("kind", Value::Int(kind as i64)),
        ("adoption", Value::Int(1)),
        ("revision", Value::Int(1)),
    ]));
    row
}

fn labels(store: &Store, target: AssetRef) -> Result<Vec<String>> {
    let tx = store.begin()?;
    let mut found = Vec::new();
    for resource in &RESOURCES {
        let rows = tx.query(
            &format!(
                "MATCH (n:{} {{asset_id:$asset}}) RETURN properties(n) AS p",
                resource.table.label
            ),
            params([("asset", text(target.asset.to_string()))]),
        )?;
        if !rows.is_empty() {
            found.push(resource.table.label.to_owned());
        }
    }
    Ok(found)
}

// The type of a kind is found by its number: a gap or a swap would store one
// kind under the type of another.
#[test]
fn every_kind_has_the_type_declared_under_its_number() {
    for (index, resource) in RESOURCES.iter().enumerate() {
        assert_eq!(resource.kind as usize, index + 1);
        assert!(K::try_from(resource.kind as i32).is_ok());
        assert_eq!(
            of(resource.kind as i32).map(|found| found.table.label),
            Some(resource.table.label)
        );
    }
    let next = RESOURCES.len() as i32 + 1;
    assert!(K::try_from(next).is_err(), "a delivered kind has no type");
    for unknown in [0, -1, next, i32::MIN, i32::MAX] {
        assert!(of(unknown).is_none());
    }
    let mut labels: Vec<_> = RESOURCES.iter().map(|r| r.table.label).collect();
    labels.sort_unstable();
    labels.dedup();
    assert_eq!(labels.len(), RESOURCES.len());
}

// A value name declared twice for one kind would leave two sources of one fact.
#[test]
fn a_kind_declares_every_property_once() {
    for resource in &RESOURCES {
        let mut names: Vec<_> = resource.table.columns().map(|column| column.name).collect();
        let declared = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), declared, "{}", resource.table.label);
        assert!(!names.contains(&resource.table.key));
    }
}

// Absent, cleared and set are three different answers, and a qualified claim
// never leaves the plain value of an earlier acceptance beside it.
#[test]
fn accepted_values_keep_absent_cleared_and_set_apart() -> TestResult {
    let mut row = row(target(), K::Device);
    let device = of_row(&row)?;
    let name = device.value("name").ok_or("name")?;
    let bays = device.value("drive_bays").ok_or("bays")?;
    assert_eq!(name.read(&row)?, None);

    assert!(name.store(&mut row, &field::Value::Text("Edge A".into()), AUTHORITY)?);
    assert_eq!(row.get("name_sort"), Some(&text("edge a")));
    assert!(!name.store(&mut row, &field::Value::Text("Edge A".into()), AUTHORITY)?);
    assert!(
        name.store(&mut row, &field::Value::Text("Edge A".into()), "other")?,
        "another authority accepted the value anew"
    );
    assert!(name.store(&mut row, &field::Value::Clear(0), AUTHORITY)?);
    assert!(!row.contains_key("name") && !row.contains_key("name_sort"));
    assert_eq!(
        name.read(&row)?.and_then(|value| value.field),
        Some(wire::Field {
            name: "name".into(),
            value: Some(field::Value::Clear(0)),
        })
    );
    name.withdraw(&mut row);
    assert_eq!(name.read(&row)?, None);

    for wrong in [
        field::Value::Text("4".into()),
        field::Value::Flag(true),
        field::Value::Clear(1),
    ] {
        assert!(matches!(
            bays.store(&mut row, &wrong, AUTHORITY),
            Err(Error::Invalid)
        ));
    }
    assert!(bays.store(&mut row, &field::Value::Integer(4), AUTHORITY)?);
    assert_eq!(accepted_values(&row, |_| true)?.len(), 1);
    row.insert("drive_bays".into(), text("4"));
    assert!(matches!(bays.read(&row), Err(Error::Corrupt)));
    assert!(matches!(
        accepted_values(&row, |_| true),
        Err(Error::Corrupt)
    ));
    assert!(accepted_values(&row, |name| name != "drive_bays")?.is_empty());
    row.insert("drive_bays".into(), Value::Int(4));
    row.insert("drive_bays_claim".into(), Value::Binary(vec![1]));
    assert!(matches!(bays.read(&row), Err(Error::Corrupt)));
    assert!(device.value("cpu_model").is_none());
    Ok(())
}

// Statements reach a resource through the common type, yet its own type still
// decides what it may hold, and a refusal leaves nothing behind.
#[test]
fn a_kind_refuses_the_values_of_another_through_the_common_type() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = store(dir.path())?;
    let target = target();
    let stored = row(target, K::Port);
    let mut tx = store.begin()?;
    assert!(tx.save_resource(target, stored.clone(), None)?);
    tx.commit()?;
    for (property, value) in [
        ("cpu_model", text("other kind")),
        ("name", Value::Int(1)),
        ("unknown", Value::Bool(true)),
    ] {
        let mut wrong = stored.clone();
        wrong.insert(property.into(), value);
        let mut tx = store.begin()?;
        assert!(
            tx.save_resource(target, wrong, Some(&stored)).is_err(),
            "{property}"
        );
        drop(tx);
        assert_eq!(store.begin()?.resource(target.asset)?, Some(stored.clone()));
    }
    Ok(())
}

// One identity names one resource in the whole inventory. A change of kind moves
// it to the other type in one transaction, and a rollback leaves the first.
#[test]
fn an_identity_belongs_to_one_kind_at_a_time() -> TestResult {
    let dir = tempfile::tempdir()?;
    let opened = store(dir.path())?;
    let target = target();
    let port = row(target, K::Port);
    let mut tx = opened.begin()?;
    tx.save_resource(target, port.clone(), None)?;
    tx.commit()?;
    let usage = opened.usage()?;

    let second = (|| {
        let mut tx = opened.begin()?;
        tx.save_resource(target, row(target, K::Cable), None)?;
        tx.commit()
    })();
    assert!(matches!(second, Err(Error::Conflict)), "{second:?}");

    let interface = row(target, K::Interface);
    let mut tx = opened.begin()?;
    tx.save_resource(target, interface.clone(), Some(&port))?;
    drop(tx);
    assert_eq!(labels(&opened, target)?, ["OmPort"]);

    let mut tx = opened.begin()?;
    assert!(tx.save_resource(target, interface.clone(), Some(&port))?);
    tx.commit()?;
    assert_eq!(labels(&opened, target)?, ["OmInterface"]);
    assert_eq!(opened.usage()?.rows, usage.rows);
    drop(opened);

    let opened = store(dir.path())?;
    assert_eq!(
        opened.begin()?.resource(target.asset)?,
        Some(interface.clone())
    );
    let mut tx = opened.begin()?;
    tx.remove_resource(target, &interface)?;
    tx.commit()?;
    assert_eq!(opened.begin()?.resource(target.asset)?, None);
    Ok(())
}

// The first use of an index in a process writes its guard. Opening uses each one, so the
// probe must be answered by that very index and be accepted for a column of any type.
#[test]
fn opening_uses_every_index_a_reader_can_meet() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = store(dir.path())?;
    let mut names = BTreeSet::new();
    for index in crate::disk::schema::readable() {
        let plan = store.db.explain_plan(&index.probe(), None)?.explain();
        assert!(
            plan.contains("IndexScan(") && plan.contains(&format!("ON {}(", index.name)),
            "{}: {plan}",
            index.name
        );
        assert!(names.insert(index.name.clone()), "{} twice", index.name);
    }
    assert!(names.contains("omasset_asset_id"));
    Ok(())
}

// Every exact read and every candidate lookup is answered from an index; a scan
// would grow with the inventory.
#[test]
fn exact_reads_of_resources_use_their_indexes() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = store(dir.path())?;
    let mut lookups: Vec<_> = CANDIDATE_VALUES
        .iter()
        .chain(&ipam::LOOKUPS)
        .map(|(label, property)| format!("MATCH (n:{label} {{{property}:'x'}}) RETURN n"))
        .collect();
    lookups.push("MATCH (n:OmAsset {asset_id:'x'}) RETURN n".into());
    lookups.push("MATCH (n:OmCustomValue {asset_id:'x'}) RETURN n".into());
    lookups.push("MATCH (n:OmCustomValue {definition_id:'x'}) RETURN n".into());
    for lookup in lookups {
        let plan = store.db.explain_cypher(&lookup)?;
        assert!(plan.contains("IndexScan"), "{lookup}: {plan}");
    }
    Ok(())
}
