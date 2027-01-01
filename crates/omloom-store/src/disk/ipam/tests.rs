use super::*;
use crate::{
    Budget, CLASSES, Policy,
    disk::{Store, props, table::ASSET},
};
use omloom_contracts::ids::{AssetId, IncarnationId};

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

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

fn stored(tx: &mut Tx<'_>, kind: K, facts: Properties) -> Result<AssetRef> {
    let target = AssetRef {
        asset: AssetId::generate(),
        incarnation: IncarnationId::generate(),
    };
    let mut row = stored::resource_props(target);
    row.extend(props([
        ("kind", Value::Int(kind as i64)),
        ("adoption", Value::Int(1)),
        ("revision", Value::Int(1)),
    ]));
    row.extend(facts);
    tx.save_resource(target, row, None)?;
    Ok(target)
}

// Lists read every kind through the common type, which declares no network fact.
// A fact it does not declare must still select, and its absence must not.
#[test]
fn a_fact_of_one_kind_selects_through_the_common_type() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = store(dir.path())?;
    let mut tx = store.begin()?;
    let prefix = stored(
        &mut tx,
        K::Prefix,
        props([("cidr", text("192.0.2.0/24")), ("prefix_len", int(24)?)]),
    )?;
    stored(&mut tx, K::Prefix, Properties::new())?;
    stored(&mut tx, K::Port, Properties::new())?;
    tx.commit()?;
    let tx = store.begin()?;
    for condition in ["n.cidr='192.0.2.0/24'", "n.prefix_len>=24"] {
        let rows = tx.query(
            &format!("MATCH (n:{ASSET}) WHERE {condition} RETURN properties(n) AS p"),
            None,
        )?;
        assert_eq!(rows.len(), 1, "{condition}");
        assert_eq!(stored::resource(&rows[0])?, prefix, "{condition}");
    }
    let absent = tx.query(
        &format!("MATCH (n:{ASSET}) WHERE n.cidr IS NULL RETURN properties(n) AS p"),
        None,
    )?;
    assert_eq!(absent.len(), 2);
    Ok(())
}

// A block and an address answer to the type they share, by its index, and nothing
// of another kind does although it carries a fact of the same name.
#[test]
fn blocks_are_found_by_the_type_they_share() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = store(dir.path())?;
    let mut tx = store.begin()?;
    let link = || props([("link_scope", text("link"))]);
    let prefix = stored(&mut tx, K::Prefix, link())?;
    let address = stored(&mut tx, K::IpAddress, link())?;
    stored(&mut tx, K::Vlan, link())?;
    tx.commit()?;
    let statement = format!("MATCH (n:{BLOCK} {{link_scope:$link}}) RETURN properties(n) AS p");
    let mut found = store
        .begin()?
        .query(&statement, params([("link", text("link"))]))?
        .iter()
        .map(stored::resource)
        .collect::<Result<Vec<_>>>()?;
    found.sort();
    let mut expected = vec![prefix, address];
    expected.sort();
    assert_eq!(found, expected);
    Ok(())
}

// An allocation has one holder, and an address is never taken for the block that
// begins with it.
#[test]
fn an_allocation_names_its_holder() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = store(dir.path())?;
    let mut tx = store.begin()?;
    let held = |allocation: &str| props([("allocation", text(allocation))]);
    let prefix = stored(&mut tx, K::Prefix, held("space/192.0.2.0/24"))?;
    let address = stored(&mut tx, K::IpAddress, held("space/192.0.2.0"))?;
    let vlan = stored(&mut tx, K::Vlan, held("link/10"))?;
    assert_eq!(
        tx.allocated(K::Prefix, "space/192.0.2.0/24")?,
        Some(prefix),
        "the change sees its own allocations"
    );
    assert_eq!(
        tx.allocated(K::IpAddress, "space/192.0.2.0")?,
        Some(address)
    );
    assert_eq!(tx.allocated(K::Vlan, "link/10")?, Some(vlan));
    assert_eq!(tx.allocated(K::AddressGroup, "link/10")?, None);
    assert_eq!(tx.allocated(K::Prefix, "space/198.51.100.0/24")?, None);
    Ok(())
}
