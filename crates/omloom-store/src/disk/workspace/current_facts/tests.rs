use super::*;
use crate::disk::workspace::host_import::recreation::RECREATION;
type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

fn policy() -> Policy {
    Policy {
        classes: [crate::Budget {
            rows: 20_000,
            bytes: 32 * 1_048_576,
        }; CLASSES],
        total_bytes: 128 * 1_048_576,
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

// Individually bounded sources may together retain more recreation rows than
// one retrieval batch. Retiring their runtime must reclaim all of those rows.
#[test]
fn runtime_retirement_reclaims_recreations_across_batches() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let runtime = new_target();
    let unrelated = new_target();
    let dismissed = |owner: AssetRef, source: &str| {
        let mut row = stored::resource_props(owner);
        row.extend(props([
            ("source_ref", text(source)),
            ("observed", Value::Int(1)),
            ("digest", Value::Binary(vec![0; 32])),
        ]));
        row
    };
    let mut tx = store.begin()?;
    for index in 0..=MAX_CHILDREN {
        let row = dismissed(runtime, &format!("source-{}", index / 32));
        tx.save_against(&RECREATION, &format!("item-{index}"), row, None)?;
    }
    tx.save_against(&RECREATION, "other", dismissed(unrelated, "other"), None)?;
    tx.commit()?;
    let mut tx = store.begin()?;
    tx.retire_runtime_recreations(runtime)?;
    tx.commit()?;
    let left = store.begin()?.all(&RECREATION, 1)?;
    assert_eq!(left.len(), 1);
    assert_eq!(string(&left[0], "candidate_id")?, "other");
    Ok(())
}
fn evidence(target: AssetRef) -> api::HostNetwork {
    api::HostNetwork {
        installation: Some(target_wire(target)),
        source: "collector".into(),
        basis: "boot".into(),
        observed_at: 100,
        socket_coverage: "verified".into(),
        route_coverage: "verified".into(),
        application_coverage: "verified".into(),
        packet_filter_coverage: "blocked".into(),
        routes: vec![api::LocalRoute {
            destination: "default".into(),
            gateway: "192.0.2.1".into(),
            interface: "en0".into(),
            flags: "UG".into(),
            family: "IPv4".into(),
            ..Default::default()
        }],
        ..Default::default()
    }
}

// Metadata refresh rewrites no value, exact replay fsyncs nothing, and archive reclaims owned facts.
#[test]
fn current_fact_write_cost_and_retirement_are_bounded() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let owner = new_target();
    let mut value = evidence(owner);
    let mut tx = store.begin()?;
    tx.accept_network(&value)?;
    tx.commit()?;
    store.db.persist()?;
    let usage = store.usage()?;
    let syncs = store.db.engine().journal_syncs();
    store.db.query_registry().reset();
    let mut tx = store.begin()?;
    tx.accept_network(&value)?;
    tx.commit()?;
    assert_eq!(store.usage()?, usage);
    assert_eq!(store.db.engine().journal_syncs(), syncs);
    assert!(
        store
            .db
            .query_registry()
            .top_by_impact(64)
            .iter()
            .all(|q| !q.canonical_query.contains("SET"))
    );
    value.observed_at = 200;
    store.db.query_registry().reset();
    let mut tx = store.begin()?;
    tx.accept_network(&value)?;
    tx.commit()?;
    let writes: u64 = store
        .db
        .query_registry()
        .top_by_impact(64)
        .iter()
        .filter(|q| q.canonical_query.contains("SET"))
        .map(|q| q.count)
        .sum();
    assert_eq!(
        writes, 3,
        "only the source checkpoint, fact window and transaction root may change"
    );
    assert_eq!(store.usage()?.rows, usage.rows);
    assert_eq!(store.usage()?.bytes, usage.bytes);
    let mut tx = store.begin()?;
    tx.retire_current_facts(owner)?;
    tx.commit()?;
    assert_eq!(store.usage()?.rows[Class::Inventory as usize], 0);
    Ok(())
}

// Native route flags can distinguish two concurrent entries with the same visible next hop.
#[test]
fn native_route_variants_remain_distinct_until_complete_replacement() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let mut value = evidence(new_target());
    value.routes[0].flags = "UGScg".into();
    let mut scoped = value.routes[0].clone();
    scoped.flags = "UGS1cIg".into();
    value.routes.push(scoped);
    let mut tx = store.begin()?;
    tx.accept_network(&value)?;
    tx.commit()?;
    let tx = store.begin()?;
    let routes = tx.query(
        "MATCH (n:OmRow {layer:'network-route'}) RETURN properties(n) AS p",
        None,
    )?;
    assert_eq!(routes.len(), 2);
    tx.commit()?;
    value.observed_at = 200;
    value.routes_complete = true;
    value.routes.remove(0);
    let mut tx = store.begin()?;
    tx.accept_network(&value)?;
    tx.commit()?;
    let tx = store.begin()?;
    let routes = tx.query(
        "MATCH (n:OmRow {layer:'network-route'}) RETURN properties(n) AS p",
        None,
    )?;
    assert_eq!(routes.len(), 1);
    assert_eq!(
        binary(&routes[0], "payload")?,
        value.routes[0].encode_to_vec()
    );
    tx.commit()?;
    Ok(())
}
