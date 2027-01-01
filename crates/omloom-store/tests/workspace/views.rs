use super::*;

// An invalid ownership filter cannot be saved and later replayed as a broader view.
#[test]
fn saved_views_validate_responsibility_filters_without_matching_assets() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    for filter in [
        api::ResponsibilityFilter {
            facet: 0,
            issuer: "company.example".into(),
            subject: "team".into(),
        },
        api::ResponsibilityFilter {
            facet: api::ResponsibilityFacet::ClaimedOwner as i32,
            issuer: String::new(),
            subject: "team".into(),
        },
        api::ResponsibilityFilter {
            facet: api::ResponsibilityFacet::ClaimedOwner as i32,
            issuer: "company.example".into(),
            subject: "x".repeat(257),
        },
    ] {
        let before = store.usage()?;
        assert!(matches!(
            call(
                &store,
                &operator(),
                api::request::Command::SaveView(api::SaveView {
                    view: Some(api::SavedView {
                        name: "Owner view".into(),
                        query: Some(Box::new(api::Query {
                            responsibility: Some(filter),
                            ..query()
                        })),
                        ..Default::default()
                    }),
                    ..Default::default()
                })
            ),
            Err(Error::Invalid)
        ));
        assert_eq!(store.usage()?, before);
    }
    Ok(())
}

// Schema metadata must stay transport-readable after creation and revision-checked edits.
#[test]
fn saved_view_admission_preserves_metadata_reply_budget() -> TestResult {
    use api::{reply::Result as Reply, request::Command};
    use prost::Message;
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let small = api::SavedView {
        name: "Small view".into(),
        query: Some(Box::new(query())),
        ..Default::default()
    };
    let Reply::Views(saved) = call(
        &store,
        &actor,
        Command::SaveView(api::SaveView {
            view: Some(small),
            ..Default::default()
        }),
    )?
    else {
        panic!("view");
    };
    let small = saved.items[0].clone();
    let mut large_query = query();
    large_query.predicates = (0..8)
        .map(|_| api::Predicate {
            field: "description".into(),
            value: Some(text_field("description", &"x".repeat(950))),
            ..Default::default()
        })
        .collect();
    let mut refused = false;
    for index in 0..80 {
        let before = store.usage()?;
        let result = call(
            &store,
            &actor,
            Command::SaveView(api::SaveView {
                view: Some(api::SavedView {
                    name: format!("Large {index}"),
                    query: Some(Box::new(large_query.clone())),
                    ..Default::default()
                }),
                ..Default::default()
            }),
        );
        match result {
            Ok(Reply::Views(_)) => {}
            Err(Error::Limit) => {
                assert_eq!(store.usage()?, before);
                refused = true;
                break;
            }
            other => panic!("save result: {other:?}"),
        }
    }
    assert!(refused, "oversized saved-view collection admitted");
    let mut expanded = small.clone();
    expanded.query = Some(Box::new(large_query));
    let before = store.usage()?;
    assert!(matches!(
        call(
            &store,
            &actor,
            Command::SaveView(api::SaveView {
                view: Some(expanded),
                ..Default::default()
            })
        ),
        Err(Error::Limit)
    ));
    assert_eq!(store.usage()?, before);
    let Reply::Views(views) = call(&store, &actor, Command::Views(api::Empty {}))? else {
        panic!("views");
    };
    assert!(views.items.contains(&small));
    assert!(
        api::Reply {
            result: Some(Reply::Views(views))
        }
        .encoded_len()
            <= MAX_REPLY_BYTES
    );
    assert_eq!(store.usage()?, before, "reads must not persist state");
    call(
        &store,
        &actor,
        Command::SaveView(api::SaveView {
            view: Some(small),
            remove: true,
            ..Default::default()
        }),
    )?;
    Ok(())
}

// A retired definition stays while a source still reports the field or a candidate under
// review still carries it: their values would otherwise lose their meaning.
#[test]
fn definition_cleanup_keeps_what_sources_still_report() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let define = |name: &str, known: Option<api::Definition>| -> Result<api::Definition, Error> {
        let change = known.map_or_else(
            || api::Definition {
                name: name.into(),
                kinds: vec![K::Device as i32],
                ..Default::default()
            },
            |known| api::Definition {
                retired: true,
                ..known
            },
        );
        let api::reply::Result::Definitions(result) =
            call(&store, &actor, api::request::Command::Definition(change))?
        else {
            return Err(Error::Corrupt);
        };
        result
            .items
            .into_iter()
            .find(|definition| definition.name == name)
            .ok_or(Error::Corrupt)
    };
    let reported = define("Reported", None)?;
    let reviewed = define("Reviewed", None)?;
    let unused = define("Unused", None)?;
    let mut device = asset();
    device.observed = vec![observation(
        &omloom_contracts::ids::SourceId::generate().to_string(),
        100,
        vec![text_field(&reported.id, "seen")],
    )];
    store.save_asset(
        &admit(wire::record::Body::Asset(device)),
        None,
        "operator",
        100,
    )?;
    let connection = omloom_contracts::ids::ConnectionId::generate();
    let scan = store.start_scan(connection, None)?;
    store.ingest_scan(
        &admit(wire::record::Body::Scan(wire::ScanBatch {
            scan_id: scan.scan.to_string(),
            connection_id: connection.to_string(),
            cursor: "page".into(),
            completeness: wire::ScanCompleteness::Partial as i32,
            candidates: vec![wire::ScanCandidate {
                candidate_id: omloom_contracts::ids::CandidateId::generate().to_string(),
                source: Some(wire::SourceObject {
                    object_kind: "device".into(),
                    object_id: "one".into(),
                    ..Default::default()
                }),
                kind: K::Device as i32,
                evidence: observation(
                    &omloom_contracts::ids::SourceId::generate().to_string(),
                    100,
                    vec![text_field(&reviewed.id, "found")],
                )
                .evidence,
            }],
            ..Default::default()
        })),
        100,
    )?;
    for definition in [reported, reviewed, unused] {
        let name = definition.name.clone();
        define(&name, Some(definition))?;
    }
    let swept = store.workspace_cleanup_definitions(16, None)?;
    assert_eq!((swept.removed, swept.pinned), (1, 2));
    assert!(swept.cursor.is_none());
    Ok(())
}

// Retained definitions cannot starve eligible later cleanup pages or cause idle writes.
#[test]
fn definition_cleanup_progresses_past_retained_fields() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let host = create(&store, &actor, K::Device, "retained values")?;
    let mut definitions = Vec::new();
    for i in 0..18 {
        let name = format!("Field {i}");
        let api::reply::Result::Definitions(result) = call(
            &store,
            &actor,
            api::request::Command::Definition(api::Definition {
                name: name.clone(),
                kinds: vec![K::Device as i32],
                ..Default::default()
            }),
        )?
        else {
            panic!("definitions")
        };
        definitions.push(
            result
                .items
                .into_iter()
                .find(|d| d.name == name)
                .expect("created definition"),
        );
    }
    let first = store.diagnostic_database().execute_cypher_shared(
        "MATCH (n:OmFieldDefinition) RETURN n.definition_id AS id ORDER BY n.definition_id LIMIT 16",
        None,
        None,
        None,
        None,
    )?;
    let retained = first
        .rows
        .iter()
        .map(|r| {
            r.get("id")
                .and_then(|v| v.as_str())
                .expect("definition")
                .to_owned()
        })
        .collect::<Vec<_>>();
    call(
        &store,
        &actor,
        api::request::Command::Write(api::Write {
            target: Some(host.clone()),
            expected: Some(1),
            kind: K::Device as i32,
            changes: retained.iter().map(|id| text_field(id, "keep")).collect(),
            parent: None,
        }),
    )?;
    for mut definition in definitions {
        definition.retired = true;
        call(
            &store,
            &actor,
            api::request::Command::Definition(definition),
        )?;
    }
    let before = store.usage()?;
    let mut removed = 0;
    let first = store.workspace_cleanup_definitions(16, None)?;
    assert_eq!(first.pinned, 16);
    assert_eq!(first.removed, 0);
    assert!(first.cursor.is_some());
    let mut cursor = first.cursor;
    for _ in 0..3 {
        let page = store.workspace_cleanup_definitions(16, cursor.as_deref())?;
        assert!(page.removed + page.pinned <= 16);
        removed += page.removed;
        cursor = page.cursor;
    }
    let after = store.usage()?;
    assert_eq!(
        removed, 2,
        "retained first page starved eligible definitions"
    );
    assert_eq!(after.rows[0] + 2, before.rows[0]);
    assert!(after.bytes[0] < before.bytes[0]);
    let api::reply::Result::Detail(detail) = call(
        &store,
        &actor,
        api::request::Command::Read(api::Read {
            target: Some(host),
            ..Default::default()
        }),
    )?
    else {
        panic!("detail")
    };
    let item = detail.item.expect("host");
    for id in retained {
        assert!(item.fields.contains(&text_field(&id, "keep")));
    }
    let before = store.usage()?;
    assert_eq!(store.workspace_cleanup_definitions(16, None)?.removed, 0);
    assert_eq!(
        store.usage()?,
        before,
        "skipping retained definitions wrote state"
    );
    Ok(())
}

// Migration and an inventory edit share one database CAS boundary; restore cannot expose half a schema change.
#[test]
fn concurrent_migration_and_edit_keep_one_interpretation_after_restore() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let context = operator();
    let host = create(&store, &context, K::Device, "host")?;
    let api::reply::Result::Definitions(created) = call(
        &store,
        &context,
        api::request::Command::Definition(api::Definition {
            name: "Capacity".into(),
            kinds: vec![K::Device as i32],
            ..Default::default()
        }),
    )?
    else {
        panic!("definition");
    };
    let mut definition = created.items[0].clone();
    call(
        &store,
        &context,
        api::request::Command::Write(api::Write {
            target: Some(host.clone()),
            expected: Some(1),
            kind: K::Device as i32,
            changes: vec![text_field(&definition.id, "42")],
            parent: None,
        }),
    )?;
    definition.r#type = api::FieldType::Integer as i32;
    let migration = api::Migration {
        definition: Some(definition.clone()),
        expected: store.usage()?.revision,
        apply: true,
        convert_types: true,
        ..Default::default()
    };
    let edit = api::Write {
        target: Some(host.clone()),
        expected: Some(2),
        kind: K::Device as i32,
        changes: vec![text_field("name", "edited")],
        parent: None,
    };
    let barrier = std::sync::Barrier::new(2);
    let outcomes = std::thread::scope(|scope| {
        let first = scope.spawn(|| {
            barrier.wait();
            call(
                &store,
                &context,
                api::request::Command::Migration(migration),
            )
        });
        let second = scope.spawn(|| {
            barrier.wait();
            call(&store, &context, api::request::Command::Write(edit))
        });
        [
            first.join().expect("migration worker"),
            second.join().expect("edit worker"),
        ]
    });
    assert_eq!(outcomes.iter().filter(|r| r.is_ok()).count(), 1);
    assert_eq!(
        outcomes
            .iter()
            .filter(|r| matches!(r, Err(Error::Conflict)))
            .count(),
        1
    );
    let api::reply::Result::Definitions(current) = call(
        &store,
        &context,
        api::request::Command::Definitions(api::Empty {}),
    )?
    else {
        panic!("definitions");
    };
    let current = current.items[0].clone();
    let asset = store.asset(AssetRef::try_from(&host)?)?;
    let field = asset
        .intended
        .iter()
        .find_map(|v| v.field.as_ref().filter(|f| f.name == definition.id))
        .expect("value");
    if outcomes[0].is_ok() {
        assert_eq!(current.r#type, api::FieldType::Integer as i32);
        assert_eq!(field.value, Some(wire::field::Value::Integer(42)));
    } else {
        assert_eq!(current.r#type, api::FieldType::Text as i32);
        assert_eq!(field.value, Some(wire::field::Value::Text("42".into())));
    }
    let mut bytes = Vec::new();
    store.export(&mut bytes)?;
    let destination = tempfile::tempdir()?;
    let restored = Store::restore(destination.path(), &bytes, policy(), bytes.len() as u64)?;
    assert_eq!(restored.asset(AssetRef::try_from(&host)?)?, asset);
    let api::reply::Result::Definitions(after) = call(
        &restored,
        &context,
        api::request::Command::Definitions(api::Empty {}),
    )?
    else {
        panic!("definitions");
    };
    assert_eq!(after.items[0], current);
    Ok(())
}

// Definition visibility is separate from data permission and publication is an explicit mutation.
#[test]
fn personal_publication_and_shared_edit_conflicts() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let mut owner = operator();
    owner.teams.push("engineering".into());
    create(&store, &owner, K::Device, "private-host")?;
    let result = call(
        &store,
        &owner,
        api::request::Command::SaveView(api::SaveView {
            view: Some(api::SavedView {
                name: "Private topology".into(),
                query: Some(Box::new(query())),
                ..Default::default()
            }),
            ..Default::default()
        }),
    )?;
    let api::reply::Result::Views(saved) = result else {
        panic!("saved definition")
    };
    let mut view = saved.items[0].clone();
    let mut colleague = owner.clone();
    colleague.actor = "fixture-colleague".into();
    colleague.teams = vec!["operations".into()];
    colleague.grants[0].scope = Scope::Kinds(vec![K::VirtualMachine]);
    let api::reply::Result::Views(hidden) = call(
        &store,
        &colleague,
        api::request::Command::Views(api::Empty {}),
    )?
    else {
        panic!("views")
    };
    assert!(hidden.items.is_empty());
    let before = store.usage()?;
    call(
        &store,
        &owner,
        api::request::Command::SaveView(api::SaveView {
            view: Some(view.clone()),
            ..Default::default()
        }),
    )?;
    assert_eq!(store.usage()?, before);
    view.audiences = vec!["operations".into(), "engineering".into()];
    view.editors = vec!["operations".into()];
    call(
        &store,
        &owner,
        api::request::Command::SaveView(api::SaveView {
            view: Some(view.clone()),
            publish: false,
            remove: false,
        }),
    )?;
    assert_eq!(store.usage()?, before);
    let api::reply::Result::Views(published) = call(
        &store,
        &owner,
        api::request::Command::SaveView(api::SaveView {
            view: Some(view),
            publish: true,
            remove: false,
        }),
    )?
    else {
        panic!("published")
    };
    let mut view = published.items[0].clone();
    let api::reply::Result::Views(visible) = call(
        &store,
        &colleague,
        api::request::Command::Views(api::Empty {}),
    )?
    else {
        panic!("views")
    };
    assert_eq!(visible.items.len(), 1);
    let api::reply::Result::Page(page) = call(
        &store,
        &colleague,
        api::request::Command::Query(*view.query.clone().expect("query")),
    )?
    else {
        panic!("page")
    };
    assert_eq!(
        page.total, 0,
        "A published view never grants its owner's host scope"
    );
    view.name = "Shared edit".into();
    call(
        &store,
        &colleague,
        api::request::Command::SaveView(api::SaveView {
            view: Some(view.clone()),
            publish: true,
            remove: false,
        }),
    )?;
    assert!(matches!(
        call(
            &store,
            &owner,
            api::request::Command::SaveView(api::SaveView {
                view: Some(view),
                publish: true,
                remove: false
            })
        ),
        Err(Error::Conflict)
    ));
    Ok(())
}

// A retired or retyped predicate fails explicitly, including after a reopen; it never becomes all inventory.
#[test]
fn invalid_saved_predicate_is_not_silently_removed() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let context = operator();
    create(&store, &context, K::Device, "host")?;
    let api::reply::Result::Definitions(created) = call(
        &store,
        &context,
        api::request::Command::Definition(api::Definition {
            name: "Purpose".into(),
            kinds: vec![K::Device as i32],
            ..Default::default()
        }),
    )?
    else {
        panic!("definition")
    };
    let mut d = created.items[0].clone();
    let mut q = query();
    q.predicates.push(api::Predicate {
        field: d.id.clone(),
        definition_generation: Some(d.generation),
        value: Some(text_field(&d.id, "backup")),
    });
    let api::reply::Result::Views(saved) = call(
        &store,
        &context,
        api::request::Command::SaveView(api::SaveView {
            view: Some(api::SavedView {
                name: "Backup hosts".into(),
                query: Some(Box::new(q.clone())),
                ..Default::default()
            }),
            ..Default::default()
        }),
    )?
    else {
        panic!("view")
    };
    d.retired = true;
    call(&store, &context, api::request::Command::Definition(d))?;
    assert!(matches!(
        call(&store, &context, api::request::Command::Query(q.clone())),
        Err(Error::Incomplete)
    ));
    store.workspace_cleanup_definitions(32, None)?;
    drop(store);
    let store = Store::open(dir.path(), policy())?;
    let api::reply::Result::Views(views) = call(
        &store,
        &context,
        api::request::Command::Views(api::Empty {}),
    )?
    else {
        panic!("views")
    };
    assert_eq!(views.items[0].id, saved.items[0].id);
    assert_eq!(views.items[0].query.as_deref(), Some(&q));
    assert!(matches!(
        call(&store, &context, api::request::Command::Query(q)),
        Err(Error::Incomplete)
    ));
    Ok(())
}

// A label-only rename must not break the meaning of an existing typed predicate.
#[test]
fn renamed_definition_keeps_filter_interpretation() -> TestResult {
    let directory = tempfile::tempdir()?;
    let store = Store::open(directory.path(), policy())?;
    let context = operator();
    let target = create(&store, &context, K::Device, "host")?;
    let api::reply::Result::Definitions(created) = call(
        &store,
        &context,
        api::request::Command::Definition(api::Definition {
            name: "Owner label".into(),
            kinds: vec![K::Device as i32],
            ..Default::default()
        }),
    )?
    else {
        panic!("definition")
    };
    let mut definition = created.items[0].clone();
    call(
        &store,
        &context,
        api::request::Command::Write(api::Write {
            target: Some(target),
            expected: Some(1),
            kind: K::Device as i32,
            changes: vec![text_field(&definition.id, "operations")],
            parent: None,
        }),
    )?;
    let mut q = query();
    q.predicates.push(api::Predicate {
        field: definition.id.clone(),
        definition_generation: Some(definition.generation),
        value: Some(text_field(&definition.id, "operations")),
    });
    definition.name = "Responsible team".into();
    call(
        &store,
        &context,
        api::request::Command::Definition(definition),
    )?;
    let api::reply::Result::Page(page) = call(&store, &context, api::request::Command::Query(q))?
    else {
        panic!("page")
    };
    assert_eq!(page.total, 1);
    Ok(())
}

// Unchanged migrations need no new state or audit, and schema administration cannot grant data access.
#[test]
fn migration_requires_data_rights_and_does_not_write_noops() -> TestResult {
    let directory = tempfile::tempdir()?;
    let store = Store::open(directory.path(), policy())?;
    let context = operator();
    let target = create(&store, &context, K::Device, "host")?;
    let api::reply::Result::Definitions(created) = call(
        &store,
        &context,
        api::request::Command::Definition(api::Definition {
            name: "Purpose".into(),
            kinds: vec![K::Device as i32],
            ..Default::default()
        }),
    )?
    else {
        panic!("definition")
    };
    let definition = created.items[0].clone();
    call(
        &store,
        &context,
        api::request::Command::Write(api::Write {
            target: Some(target),
            expected: Some(1),
            kind: K::Device as i32,
            changes: vec![text_field(&definition.id, "backup")],
            parent: None,
        }),
    )?;
    let before = store.usage()?;
    call(
        &store,
        &context,
        api::request::Command::Migration(api::Migration {
            definition: Some(definition.clone()),
            expected: before.revision,
            apply: true,
            ..Default::default()
        }),
    )?;
    assert_eq!(store.usage()?, before);
    let mut restricted = context.clone();
    restricted.grants[0].read = Fields::Selected(vec!["name".into()]);
    restricted.grants[0].write = Fields::Selected(vec!["name".into()]);
    let mut next = definition;
    next.r#type = api::FieldType::Choice as i32;
    next.choices = vec!["backup".into()];
    assert!(matches!(
        call(
            &store,
            &restricted,
            api::request::Command::Migration(api::Migration {
                definition: Some(next),
                expected: store.usage()?.revision,
                apply: true,
                ..Default::default()
            })
        ),
        Err(Error::Denied)
    ));
    Ok(())
}

// Narrowing applicability must show exactly what is removed and require explicit consent.
#[test]
fn applicability_migration_previews_removal_without_silent_data_loss() -> TestResult {
    let directory = tempfile::tempdir()?;
    let store = Store::open(directory.path(), policy())?;
    let context = operator();
    let host = create(&store, &context, K::Device, "host")?;
    let vm = create(&store, &context, K::VirtualMachine, "vm")?;
    let api::reply::Result::Definitions(created) = call(
        &store,
        &context,
        api::request::Command::Definition(api::Definition {
            name: "Purpose".into(),
            kinds: vec![K::Device as i32, K::VirtualMachine as i32],
            ..Default::default()
        }),
    )?
    else {
        panic!("definition");
    };
    let mut definition = created.items[0].clone();
    for (target, kind) in [(host.clone(), K::Device), (vm.clone(), K::VirtualMachine)] {
        call(
            &store,
            &context,
            api::request::Command::Write(api::Write {
                target: Some(target),
                expected: Some(1),
                kind: kind as i32,
                changes: vec![text_field(&definition.id, "backup")],
                parent: None,
            }),
        )?;
    }
    definition.kinds = vec![K::Device as i32];
    let before = store.usage()?;
    let mut migration = api::Migration {
        definition: Some(definition.clone()),
        expected: before.revision,
        ..Default::default()
    };
    let api::reply::Result::MigrationPreview(preview) = call(
        &store,
        &context,
        api::request::Command::Migration(migration.clone()),
    )?
    else {
        panic!("preview");
    };
    assert_eq!(
        (preview.affected, preview.removed, preview.invalid),
        (2, 0, 1)
    );
    assert_eq!(preview.issues[0].target.as_ref(), Some(&vm));
    assert_eq!(store.usage()?, before);
    migration.remove_inapplicable = true;
    let api::reply::Result::MigrationPreview(preview) = call(
        &store,
        &context,
        api::request::Command::Migration(migration.clone()),
    )?
    else {
        panic!("preview");
    };
    assert_eq!(
        (preview.affected, preview.removed, preview.invalid),
        (2, 1, 0)
    );
    assert_eq!(store.usage()?, before);
    migration.apply = true;
    call(
        &store,
        &context,
        api::request::Command::Migration(migration),
    )?;
    assert!(
        store
            .asset(AssetRef::try_from(&host)?)?
            .intended
            .iter()
            .any(|v| v.field.as_ref().is_some_and(|f| f.name == definition.id))
    );
    assert!(
        store
            .asset(AssetRef::try_from(&vm)?)?
            .intended
            .iter()
            .all(|v| v.field.as_ref().is_none_or(|f| f.name != definition.id))
    );
    assert_eq!(store.asset(AssetRef::try_from(&vm)?)?.revision, 3);
    Ok(())
}
