use super::*;
use api::{reply::Result as Reply, request::Command};

// Exact selected export never includes other rows or descendants, and refuses
// stale selections and inaccessible members without returning a partial file.
#[test]
fn selected_csv_is_exact_revision_bound_and_read_only() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let first = create(&store, &actor, K::Device, "duplicate")?;
    let ignored = create(&store, &actor, K::Device, "duplicate")?;
    let second = create(&store, &actor, K::Device, "duplicate")?;
    let third = create(&store, &actor, K::Device, "=SUM(1,2) µ")?;
    call(
        &store,
        &actor,
        Command::Write(api::Write {
            target: Some(first.clone()),
            expected: Some(1),
            kind: K::Device as i32,
            changes: vec![text_field("description", "restricted detail")],
            ..Default::default()
        }),
    )?;
    static SELECTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    store.set_diagnostic_query_check(|db, statement| {
        if statement.contains("selected_ref") {
            SELECTED.store(true, std::sync::atomic::Ordering::Relaxed);
            let plan = db
                .explain_plan(statement, None)
                .expect("exact export plan")
                .explain();
            assert!(
                plan.contains("IndexScan(a:OmAsset ON omasset_asset_id(asset_id))"),
                "{plan}"
            );
            assert!(!plan.contains("NodeScan("), "{plan}");
        }
    });
    let before = store.usage()?;
    let revision = before.revision;
    let request = |targets, expected| {
        Command::Export(api::Export {
            spreadsheet: true,
            selection: Some(api::export::Selection::Selected(api::ExportSelection {
                targets,
                columns: vec!["name".into(), "description".into()],
                expected: Some(expected),
                include_prefix_cidr: false,
            })),
        })
    };
    let chosen = vec![first.clone(), second.clone(), third.clone()];
    let Reply::Download(download) = call(&store, &actor, request(chosen.clone(), revision))? else {
        panic!("expected download");
    };
    assert!(SELECTED.load(std::sync::atomic::Ordering::Relaxed));
    assert_eq!(download.revision, revision);
    assert!(download.incomplete);
    let mut csv = csv::Reader::from_reader(download.csv.as_bytes());
    assert_eq!(
        csv.headers()?.iter().collect::<Vec<_>>(),
        ["asset_id", "incarnation", "kind", "name", "description"]
    );
    let records = csv.records().collect::<Result<Vec<_>, _>>()?;
    assert_eq!(records.len(), 3);
    for selected in &chosen {
        assert!(
            records
                .iter()
                .any(|row| row[0] == selected.asset_id && row[1] == selected.incarnation)
        );
    }
    assert!(!records.iter().any(|row| row[0] == ignored.asset_id));
    assert!(records.iter().any(|row| &row[3] == "'=SUM(1,2) µ"));
    let mut field_limited = actor.clone();
    field_limited.grants[0].read = Fields::Selected(vec!["name".into()]);
    let Reply::Download(redacted) =
        call(&store, &field_limited, request(chosen.clone(), revision))?
    else {
        panic!("redacted download");
    };
    assert!(redacted.incomplete);
    assert!(!redacted.csv.contains("restricted detail"));
    let mut limited = actor.clone();
    limited.grants[0].scope = Scope::Targets(vec![AssetRef::try_from(&first)?]);
    assert!(matches!(
        call(&store, &limited, request(chosen.clone(), revision)),
        Err(Error::Denied)
    ));
    assert!(matches!(
        call(&store, &actor, request(vec![], revision)),
        Err(Error::Invalid)
    ));
    let mut replaced = second.clone();
    replaced.incarnation = ignored.incarnation;
    assert!(matches!(
        call(&store, &actor, request(vec![replaced], revision)),
        Err(Error::Denied)
    ));
    assert!(matches!(
        call(&store, &actor, request(vec![first.clone(); 101], revision)),
        Err(Error::Limit)
    ));
    assert!(matches!(
        call(
            &store,
            &actor,
            request(vec![first.clone(), first], revision)
        ),
        Err(Error::Invalid)
    ));
    assert!(matches!(
        call(&store, &actor, request(chosen.clone(), revision - 1)),
        Err(Error::Expired)
    ));
    assert_eq!(store.usage()?, before);
    create(&store, &actor, K::Device, "unrelated new resource")?;
    let updated = store.usage()?;
    let fresh = Command::Export(api::Export {
        spreadsheet: true,
        selection: Some(api::export::Selection::Selected(api::ExportSelection {
            targets: chosen,
            columns: vec!["name".into(), "description".into()],
            expected: None,
            include_prefix_cidr: false,
        })),
    });
    let Reply::Download(refreshed) = call(&store, &actor, fresh.clone())? else {
        panic!("refreshed download");
    };
    assert_eq!(refreshed.revision, updated.revision);
    assert_eq!(refreshed.csv, download.csv);
    assert!(matches!(call(&store, &limited, fresh), Err(Error::Denied)));
    assert_eq!(store.usage()?, updated);
    Ok(())
}

// Built-in local VLAN facts retain their integer meaning through CSV preview and acceptance.
#[test]
fn csv_address_vlan_tag_remains_typed() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let Reply::Preview(preview) = call(
        &store,
        &actor,
        Command::Import(api::Import {
            source: "address-fixture".into(),
            kind: K::AddressReference as i32,
            csv: "external_id,address,vlan_tag\naddress-1,192.0.2.10,42\n".into(),
            mappings: ["address", "vlan_tag"]
                .into_iter()
                .map(|name| api::Mapping {
                    source: name.into(),
                    field: name.into(),
                })
                .collect(),
            ..Default::default()
        }),
    )?
    else {
        panic!("preview")
    };
    assert!(preview.id.is_some(), "{preview:?}");
    let Reply::Mutation(mutation) = call(
        &store,
        &actor,
        Command::Import(api::Import {
            preview: preview.id,
            ..Default::default()
        }),
    )?
    else {
        panic!("mutation")
    };
    let Reply::Detail(detail) = call(
        &store,
        &actor,
        Command::Read(api::Read {
            target: Some(mutation.targets[0].clone()),
            ..Default::default()
        }),
    )?
    else {
        panic!("detail")
    };
    let fields = detail.item.ok_or("item")?.fields;
    assert!(
        fields
            .iter()
            .any(|f| f.name == "vlan_tag" && f.value == Some(wire::field::Value::Integer(42)))
    );
    // Typed filters must find the imported integer and reject text instead of silently missing it.
    let before = store.usage()?;
    for (value, expected) in [(42, 1), (43, 0)] {
        let mut q = query();
        q.predicates = vec![api::Predicate {
            field: "vlan_tag".into(),
            value: Some(wire::Field {
                name: "vlan_tag".into(),
                value: Some(wire::field::Value::Integer(value)),
            }),
            ..Default::default()
        }];
        let Reply::Page(page) = call(&store, &actor, Command::Query(q))? else {
            panic!("page")
        };
        assert_eq!(page.total, expected);
        if expected == 1 {
            assert_eq!(page.items[0].target, Some(mutation.targets[0].clone()));
        }
    }
    let mut q = query();
    q.predicates = vec![api::Predicate {
        field: "vlan_tag".into(),
        value: Some(text_field("vlan_tag", "42")),
        ..Default::default()
    }];
    assert!(matches!(
        call(&store, &actor, Command::Query(q)),
        Err(Error::Invalid)
    ));
    assert_eq!(store.usage()?, before);
    Ok(())
}

// Spreadsheet protection applies to untrusted text, never to typed negative numbers.
#[test]
fn csv_preserves_numbers_and_neutralizes_text_prefixes() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let mut columns = Vec::new();
    for (name, kind) in [
        ("Payload", api::FieldType::Text),
        ("Count", api::FieldType::Integer),
        ("Enabled", api::FieldType::Boolean),
    ] {
        let Reply::Definitions(definitions) = call(
            &store,
            &actor,
            Command::Definition(api::Definition {
                name: name.into(),
                r#type: kind as i32,
                kinds: vec![K::Device as i32],
                ..Default::default()
            }),
        )?
        else {
            panic!("definition");
        };
        columns.push(definitions.items[0].id.clone());
    }
    let values = [
        "-5",
        "=1+1",
        " +1",
        "@SUM(1)",
        "\tplain",
        "\rplain",
        "\nplain",
        "＝1+1",
        "＋1",
        "－1",
        "＠SUM(1)",
        "ordinary",
    ];
    for (index, value) in values.iter().enumerate() {
        let target = create(&store, &actor, K::Device, &format!("case-{index:02}"))?;
        call(
            &store,
            &actor,
            Command::Write(api::Write {
                target: Some(target),
                expected: Some(1),
                kind: K::Device as i32,
                changes: vec![
                    text_field(&columns[0], value),
                    wire::Field {
                        name: columns[1].clone(),
                        value: Some(wire::field::Value::Integer(-5)),
                    },
                    wire::Field {
                        name: columns[2].clone(),
                        value: Some(wire::field::Value::Flag(true)),
                    },
                ],
                ..Default::default()
            }),
        )?;
    }
    let before = store.usage()?;
    for spreadsheet in [true, false] {
        let mut query = query();
        query.columns = columns.clone();
        let Reply::Download(download) = call(
            &store,
            &actor,
            Command::Export(api::Export {
                selection: Some(api::export::Selection::Query(Box::new(query))),
                spreadsheet,
            }),
        )?
        else {
            panic!("download");
        };
        let mut reader = csv::Reader::from_reader(download.csv.as_bytes());
        let rows = reader.records().collect::<Result<Vec<_>, _>>()?;
        assert_eq!(rows.len(), values.len());
        for (row, value) in rows.iter().zip(values) {
            assert_eq!(&row[4], "-5", "typed integer must stay numeric");
            assert_eq!(&row[5], "true");
            let expected = if spreadsheet && value != "ordinary" {
                format!("'{value}")
            } else {
                value.into()
            };
            assert_eq!(&row[3], expected);
        }
    }
    assert_eq!(store.usage()?, before, "exports cannot write");
    Ok(())
}
