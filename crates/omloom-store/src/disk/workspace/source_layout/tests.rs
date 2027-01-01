use super::*;
type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

// A native import must attribute a source without a binding, seen in the window of
// its previous report, before advancing its mapping: omitted facts stay, and no
// second source slot is taken.
#[test]
fn newer_host_import_qualifies_an_unbound_network_source_before_its_checkpoint() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let context = context();
    let mut request = api::HostImport {
        source: "Collector".into(),
        report: Some(Box::new(api::HostReport {
            version: 1,
            platform: "linux".into(),
            source_basis: "a".repeat(64),
            boot_basis: "b".repeat(64),
            observed_at: 100,
            findings: vec![api::HostFinding {
                key: "installation".into(),
                kind: wire::AssetKind::SoftwareInstallation as i32,
                fields: vec![wire::Field {
                    name: "name".into(),
                    value: Some(wire::field::Value::Text("Synthetic OS".into())),
                }],
                ..Default::default()
            }],
            network: Some(api::HostNetwork {
                route_coverage: "verified".into(),
                routes_complete: true,
                routes: vec![api::LocalRoute {
                    destination: "192.0.2.0/24".into(),
                    interface: "eth0".into(),
                    family: "IPv4".into(),
                    ..Default::default()
                }],
                ..Default::default()
            }),
            ..Default::default()
        })),
        selection: vec![api::HostSelection {
            key: "installation".into(),
            ..Default::default()
        }],
        network_parts: vec![api::HostNetworkPart::Routes as i32],
        ..Default::default()
    };
    let import = |request: api::HostImport| -> Result<api::Reply> {
        let working = api::WorkingContext {
            expected: Some(store.usage()?.revision),
            ..Default::default()
        };
        let preview = store.workspace_host_import(&context, request, &working, 100)?;
        let Some(api::reply::Result::Preview(preview)) = preview.result else {
            return Err(Error::Corrupt);
        };
        store.workspace_host_import(
            &context,
            api::HostImport {
                preview: preview.id,
                ..Default::default()
            },
            &api::WorkingContext {
                expected: Some(store.usage()?.revision),
                ..working
            },
            100,
        )
    };
    import(request.clone())?;
    let mut tx = store.begin()?;
    let mappings = tx.query("MATCH (n:OmRow {source:'Collector'}) WHERE n.key STARTS WITH 'host-mapping/' RETURN properties(n) AS p", None)?;
    assert_eq!(mappings.len(), 1);
    let target = super::super::super::target(&mappings[0])?;
    let name = "Collector / routes";
    let binding = format!("{}/routes", string(&mappings[0], "key")?);
    let native = Family::Network.key(target, name, Some(&binding));
    let unbound = Family::Network.key(target, name, None);
    tx.relocate_source(
        None,
        Relocation {
            from: target,
            to: target,
            old: &native,
            new: &unbound,
            name,
            binding: None,
            family: Family::Network,
        },
    )?;
    let mut row = tx.find(&NETWORK_SOURCE, &unbound)?.ok_or(Error::Missing)?;
    row.remove("binding");
    tx.save(&NETWORK_SOURCE, &unbound, row)?;
    tx.commit()?;
    let report = request.report.as_mut().ok_or(Error::Invalid)?;
    report.observed_at = 200;
    let network = report.network.as_mut().ok_or(Error::Invalid)?;
    network.routes_complete = false;
    network.routes[0].destination = "198.51.100.0/24".into();
    import(request)?;
    let tx = store.begin()?;
    assert!(
        tx.find(&NETWORK_SOURCE, &unbound)?.is_none(),
        "a proven source must be relocated"
    );
    assert_eq!(tx.current_sources(Family::Network, target)?.len(), 1);
    assert_eq!(seen(&tx, &ROUTE, &native)?, [100, 200]);
    Ok(())
}
/// When each fact of a source was last seen.
fn seen(tx: &Tx<'_>, table: &Table, source: &str) -> Result<Vec<u64>> {
    let facts = tx.current_facts(table, source, 64)?;
    let mut seen = tx
        .fact_windows(&facts)?
        .values()
        .map(|window| number(window, "observed_at"))
        .collect::<Result<Vec<_>>>()?;
    seen.sort();
    Ok(seen)
}
fn context() -> Context {
    Context {
        actor: "test".into(),
        fixture: "operator".into(),
        grants: vec![Grant {
            scope: Scope::All,
            read: Fields::All,
            write: Fields::All,
            writable: true,
        }],
        teams: Vec::new(),
        recipients: Vec::new(),
        schema_admin: false,
        authority_revision: 1,
    }
}
fn policy() -> Policy {
    Policy {
        classes: [crate::Budget {
            rows: 10000,
            bytes: 16 * 1024 * 1024,
        }; CLASSES],
        total_bytes: 128 * 1024 * 1024,
        detail_age_ms: 1000,
        physical_reservation_max_ms: 1000,
        review_age_ms: 500,
        review_per_source: crate::Budget {
            rows: 512,
            bytes: 1024 * 1024,
        },
        batch_rows: 128,
    }
}

// A source entered by hand under the label of a native one is attributed only when
// the mapping proves it was seen in the same window. Without that proof its dated
// facts stay its own and are marked, beside the native source.
#[test]
fn a_source_sharing_only_its_label_stays_unresolved() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let target = new_target();
    let value = api::InterfaceAddresses {
        interface: Some(target_wire(target)),
        source: "Collector".into(),
        observed_at: 100,
        addresses: vec![api::CurrentAddress {
            address: "192.0.2.1".into(),
            ..Default::default()
        }],
        complete: true,
    };
    let binding = "host-mapping/proof";
    let mut tx = store.begin()?;
    tx.accept_addresses(&value)?;
    tx.put(
        binding,
        &format!("{}/host-mappings", asset_key(target)),
        Class::Inventory,
        props([("source", text(&value.source)), ("observed", int(99)?)]),
    )?;
    tx.commit()?;
    let mut tx = store.begin()?;
    let by_hand = Family::Addresses.key(target, &value.source, None);
    let native = tx.native_source(target, &value.source, binding, binding, Family::Addresses)?;
    assert!(tx.find(&ADDRESS_SOURCE, &native)?.is_none());
    let kept = tx.find(&ADDRESS_SOURCE, &by_hand)?.ok_or(Error::Missing)?;
    assert_eq!(kept.get("unresolved"), Some(&Value::Bool(true)));
    assert_eq!(seen(&tx, &ADDRESS, &by_hand)?, [100]);

    // The same native object cannot report about another resource.
    tx.accept_native_addresses(&context(), &value, binding)?;
    assert_eq!(tx.current_sources(Family::Addresses, target)?.len(), 2);
    assert!(matches!(
        tx.native_source(
            new_target(),
            &value.source,
            binding,
            binding,
            Family::Addresses
        ),
        Err(Error::Conflict)
    ));
    Ok(())
}

// Qualifying a proven source preserves older omitted facts and their collection
// windows. Repeating the same partial input must remain a no-op.
#[test]
fn source_qualification_preserves_partial_windows_and_replay() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let target = new_target();
    let mut value = api::InterfaceAddresses {
        interface: Some(target_wire(target)),
        source: "Collector".into(),
        observed_at: 100,
        addresses: vec![api::CurrentAddress {
            address: "192.0.2.1".into(),
            stability: api::AddressStability::Stable as i32,
            state: api::AddressState::Preferred as i32,
            ..Default::default()
        }],
        complete: true,
    };
    let binding = "host-mapping/proof";
    let mut tx = store.begin()?;
    tx.accept_addresses(&value)?;
    value.observed_at = 150;
    value.complete = false;
    value.addresses[0].address = "192.0.2.2".into();
    tx.accept_addresses(&value)?;
    tx.put(
        binding,
        &format!("{}/host-mappings", asset_key(target)),
        Class::Inventory,
        props([("source", text(&value.source)), ("observed", int(150)?)]),
    )?;
    tx.commit()?;
    let mut tx = store.begin()?;
    let old = Family::Addresses.key(target, &value.source, None);
    let key = tx.native_source(target, &value.source, binding, binding, Family::Addresses)?;
    assert!(tx.find(&ADDRESS_SOURCE, &old)?.is_none());
    assert_eq!(seen(&tx, &ADDRESS, &key)?, [100, 150]);
    tx.commit()?;
    let before = store.usage()?;
    let mut tx = store.begin()?;
    tx.accept_native_addresses(&context(), &value, binding)?;
    tx.commit()?;
    assert_eq!(store.usage()?, before);
    Ok(())
}
