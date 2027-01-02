use super::target_grants::among_absent;
use super::*;
use api::{reply::Result as Reply, request::Command};

fn account_call(
    store: &Store,
    actor: &Context,
    request: api::ExternalAccount,
) -> Result<api::ExternalAccountState, Error> {
    let result = store
        .workspace(
            actor,
            api::Request {
                working: Some(api::WorkingContext {
                    expected: Some(store.usage()?.revision),
                    ..Default::default()
                }),
                command: Some(Command::ExternalAccount(request)),
            },
            100,
        )?
        .result
        .ok_or(Error::Corrupt)?;
    let Reply::ExternalAccount(result) = result else {
        return Err(Error::Corrupt);
    };
    Ok(result)
}
fn metadata(kind: api::ExternalAccountKind) -> api::AccountMetadata {
    api::AccountMetadata {
        issuer: "registrar.example".into(),
        subject: "personal-7".into(),
        kind: kind as i32,
        delegation: api::AccountDelegation::OwnerOnly as i32,
        login: Some("founder".into()),
        ..Default::default()
    }
}

// A replacement cannot implicitly delete a redacted credential-provider reference.
#[test]
fn account_metadata_rejects_omitted_unreadable_values() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let account = create(&store, &operator(), K::ProviderAccount, "Selected account")?;
    let mut saved = metadata(api::ExternalAccountKind::Administration);
    saved.credential_binding_id = Some(account.asset_id.clone());
    account_call(
        &store,
        &operator(),
        api::ExternalAccount {
            target: Some(account.clone()),
            expected: Some(1),
            metadata: Some(saved.clone()),
            ..Default::default()
        },
    )?;
    let mut limited = operator();
    limited.grants[0].read = Fields::Selected(vec![
        "name".into(),
        "issuer".into(),
        "subject".into(),
        "account_kind".into(),
        "delegation".into(),
        "login".into(),
    ]);
    let before = store.usage()?;
    assert!(matches!(
        account_call(
            &store,
            &limited,
            api::ExternalAccount {
                target: Some(account.clone()),
                expected: Some(2),
                metadata: Some(metadata(api::ExternalAccountKind::Administration)),
                ..Default::default()
            }
        ),
        Err(Error::Denied)
    ));
    assert_eq!(store.usage()?, before);
    assert_eq!(
        account_call(
            &store,
            &operator(),
            api::ExternalAccount {
                target: Some(account.clone()),
                ..Default::default()
            }
        )?
        .metadata,
        Some(saved.clone())
    );
    // An explicit write-only replacement remains permitted; omission is the ambiguous case.
    saved.credential_binding_id =
        Some(create(&store, &operator(), K::Domain, "binding.test")?.asset_id);
    account_call(
        &store,
        &limited,
        api::ExternalAccount {
            target: Some(account),
            expected: Some(2),
            metadata: Some(saved),
            ..Default::default()
        },
    )?;
    Ok(())
}
fn setup(store: &Store) -> Result<(wire::AssetRef, wire::AssetRef), Error> {
    let actor = operator();
    let domain = create(store, &actor, K::Domain, "example.test")?;
    let account = create(store, &actor, K::ProviderAccount, "Personal registrar")?;
    account_call(
        store,
        &actor,
        api::ExternalAccount {
            target: Some(account.clone()),
            expected: Some(1),
            metadata: Some(metadata(api::ExternalAccountKind::Administration)),
            add: vec![api::AccountLink {
                kind: api::AccountLinkKind::ManagedResource as i32,
                target: Some(domain.clone()),
            }],
            ..Default::default()
        },
    )?;
    Ok((domain, account))
}
fn owner_call(
    store: &Store,
    actor: &Context,
    request: api::OwnerRequest,
) -> Result<api::OwnerRequestState, Error> {
    let reply = store
        .workspace(
            actor,
            api::Request {
                command: Some(Command::OwnerRequest(request)),
                working: Some(api::WorkingContext {
                    expected: Some(store.usage()?.revision),
                    ..Default::default()
                }),
            },
            100,
        )?
        .result
        .ok_or(Error::Corrupt)?;
    let Reply::OwnerRequest(state) = reply else {
        return Err(Error::Corrupt);
    };
    Ok(state)
}

// A contextual request uses the exact inspected pair and typed values, while
// recovery of its accepted operation stays caller-bound after the basis changes.
#[test]
fn contextual_owner_request_prepares_and_recovers_typed_properties() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let (domain, account) = setup(&store)?;
    let mut ids = Vec::new();
    for (name, kind) in [
        ("TTL", api::FieldType::Integer),
        ("Enabled", api::FieldType::Boolean),
        ("Alias", api::FieldType::Text),
    ] {
        let Reply::Definitions(definitions) = call(
            &store,
            &actor,
            Command::Definition(api::Definition {
                name: name.into(),
                r#type: kind as i32,
                kinds: vec![K::Domain as i32],
                ..Default::default()
            }),
        )?
        else {
            return Err("definition".into());
        };
        ids.push(definitions.items[0].id.clone());
    }
    let values = vec![
        wire::Field {
            name: ids[0].clone(),
            value: Some(wire::field::Value::Integer(0)),
        },
        wire::Field {
            name: ids[1].clone(),
            value: Some(wire::field::Value::Flag(false)),
        },
        wire::Field {
            name: ids[2].clone(),
            value: Some(wire::field::Value::Clear(0)),
        },
    ];
    call(
        &store,
        &actor,
        Command::Write(api::Write {
            target: Some(domain.clone()),
            expected: Some(1),
            kind: K::Domain as i32,
            changes: values.clone(),
            ..Default::default()
        }),
    )?;
    let before = store.usage()?;
    for (a, t, expected) in [
        (Some(account.clone()), None, domain.clone()),
        (None, Some(domain.clone()), account.clone()),
    ] {
        let Reply::OwnerRequestPreparation(prepared) = call(
            &store,
            &actor,
            Command::OwnerRequest(api::OwnerRequest {
                action: api::OwnerRequestAction::Prepare as i32,
                account: a,
                target: t,
                ..Default::default()
            }),
        )?
        else {
            return Err("binding choices".into());
        };
        assert_eq!(prepared.choices.len(), 1);
        assert_eq!(prepared.choices[0].target.as_ref(), Some(&expected));
        assert!(prepared.fields.is_empty());
    }
    let prepare = api::OwnerRequest {
        action: api::OwnerRequestAction::Prepare as i32,
        account: Some(account.clone()),
        target: Some(domain.clone()),
        ..Default::default()
    };
    let Reply::OwnerRequestPreparation(prepared) =
        call(&store, &actor, Command::OwnerRequest(prepare.clone()))?
    else {
        return Err("property preparation".into());
    };
    assert_eq!(prepared.fields.len(), 4);
    assert_eq!(
        prepared
            .fields
            .iter()
            .find(|field| field.key == "dns_name")
            .ok_or("DNS field")?
            .current,
        None
    );
    for value in &values {
        assert_eq!(
            prepared
                .fields
                .iter()
                .find(|field| field.key == value.name)
                .and_then(|field| field.current.as_ref()),
            Some(value)
        );
    }
    assert_eq!(store.usage()?, before);
    let mut limited = actor.clone();
    limited.grants[0].read = Fields::Selected(vec![
        "name".into(),
        "account.requests".into(),
        "account.bindings".into(),
        "delegation".into(),
        ids[0].clone(),
    ]);
    let Reply::OwnerRequestPreparation(filtered) =
        call(&store, &limited, Command::OwnerRequest(prepare))?
    else {
        return Err("filtered preparation".into());
    };
    assert_eq!(filtered.fields.len(), 1);
    assert_eq!(filtered.fields[0].key, ids[0]);
    let request = api::OwnerRequest {
        action: api::OwnerRequestAction::Create as i32,
        account: Some(account.clone()),
        target: Some(domain.clone()),
        account_revision: Some(prepared.account.ok_or("account")?.revision),
        target_revision: Some(prepared.target.ok_or("target")?.revision),
        change: "change-properties".into(),
        retry_key: "typed-property-attempt".into(),
        expires_at_ms: 10_000,
        arguments: values,
        ..Default::default()
    };
    assert!(
        matches!(owner_call(&store, &limited, request.clone()), Err(Error::Rejected(cause)) if matches!(*cause, Error::Denied))
    );
    let mut invalid = request.clone();
    invalid.arguments[1].value = Some(wire::field::Value::Text("not a boolean".into()));
    let Err(Error::Rejected(cause)) = owner_call(&store, &actor, invalid) else {
        return Err("the request must be rejected as not committed".into());
    };
    assert_eq!(
        refused_field::<()>(Err(*cause)),
        (
            "owner_request.arguments[1].value".into(),
            FieldReason::WrongType
        )
    );
    let mut local = request.clone();
    local
        .arguments
        .push(text_field("description", "Local notes"));
    assert!(
        matches!(owner_call(&store, &actor, local), Err(Error::Rejected(cause)) if matches!(*cause, Error::Denied))
    );
    assert_eq!(store.usage()?, before);
    call(
        &store,
        &actor,
        Command::Definition(api::Definition {
            name: "New property".into(),
            kinds: vec![K::Domain as i32],
            ..Default::default()
        }),
    )?;
    let before_stale = store.usage()?;
    assert!(matches!(store.workspace(&actor, api::Request {
        command: Some(Command::OwnerRequest(request.clone())),
        working: Some(api::WorkingContext { expected: Some(prepared.revision), ..Default::default() }),
    }, 100), Err(Error::Rejected(cause)) if matches!(*cause, Error::Conflict)));
    assert_eq!(store.usage()?, before_stale);
    let original = store.asset(AssetRef::try_from(&domain)?)?;
    let saved = owner_call(&store, &actor, request.clone())?;
    let operation = saved.operation.as_ref().ok_or("operation")?;
    assert_eq!(saved.arguments.len(), 3);
    assert_eq!(store.asset(AssetRef::try_from(&domain)?)?, original);
    let another = create(&store, &actor, K::Domain, "example.test")?;
    account_call(
        &store,
        &actor,
        api::ExternalAccount {
            target: Some(account.clone()),
            expected: request.account_revision,
            add: vec![api::AccountLink {
                kind: api::AccountLinkKind::ManagedResource as i32,
                target: Some(another.clone()),
            }],
            ..Default::default()
        },
    )?;
    let Reply::OwnerRequestPreparation(choices) = call(
        &store,
        &actor,
        Command::OwnerRequest(api::OwnerRequest {
            action: api::OwnerRequestAction::Prepare as i32,
            account: Some(account.clone()),
            ..Default::default()
        }),
    )?
    else {
        return Err("ambiguous binding choices".into());
    };
    assert_eq!(choices.choices.len(), 2);
    assert!(
        choices
            .choices
            .iter()
            .any(|item| item.target.as_ref() == Some(&domain))
    );
    assert!(
        choices
            .choices
            .iter()
            .any(|item| item.target.as_ref() == Some(&another))
    );
    let lookup = api::OwnerRequest {
        action: api::OwnerRequestAction::Lookup as i32,
        account: Some(account),
        retry_key: request.retry_key.clone(),
        ..Default::default()
    };
    let mut different = actor.clone();
    different.actor = "different-caller".into();
    assert!(matches!(
        owner_call(&store, &different, lookup.clone()),
        Err(Error::Missing)
    ));
    create(&store, &actor, K::Domain, "Unrelated revision")?;
    let prior = store.usage()?;
    let recovered = owner_call(&store, &actor, lookup.clone())?;
    assert_eq!(
        recovered
            .operation
            .as_ref()
            .ok_or("recovered")?
            .operation_id,
        operation.operation_id
    );
    let redacted = owner_call(&store, &limited, lookup.clone())?;
    assert!(!redacted.arguments_complete);
    assert_eq!(redacted.arguments.len(), 1);
    assert_eq!(redacted.arguments[0].name, ids[0]);
    assert_eq!(store.usage()?, prior);
    drop(store);
    let store = Store::open(dir.path(), policy())?;
    assert_eq!(
        owner_call(&store, &actor, lookup)?
            .operation
            .as_ref()
            .ok_or("reopened")?
            .operation_id,
        operation.operation_id
    );
    Ok(())
}

// A selected managed resource authorizes preparation and admission of the same visible binding.
#[test]
fn contextual_owner_request_admits_prepared_focused_pair() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let (domain, account) = setup(&store)?;
    let mut working = api::WorkingContext {
        roots: vec![account.clone(), domain.clone()],
        focus: Some(domain.clone()),
        ..Default::default()
    };
    let mut request = api::OwnerRequest {
        action: api::OwnerRequestAction::Prepare as i32,
        account: Some(account),
        target: Some(domain),
        ..Default::default()
    };
    let Some(Reply::OwnerRequestPreparation(prepared)) = store
        .workspace(
            &actor,
            api::Request {
                working: Some(working.clone()),
                command: Some(Command::OwnerRequest(request.clone())),
            },
            100,
        )?
        .result
    else {
        return Err("preparation".into());
    };
    working.expected = Some(prepared.revision);
    request.action = api::OwnerRequestAction::Create as i32;
    request.account_revision = prepared.account.map(|item| item.revision);
    request.target_revision = prepared.target.map(|item| item.revision);
    request.change = "change-properties".into();
    request.arguments = vec![text_field("dns_name", "prepared.example")];
    request.retry_key = "focused-pair".into();
    request.expires_at_ms = 10_000;
    let account = request.account.clone();
    let retry_key = request.retry_key.clone();
    let Some(Reply::OwnerRequest(created)) = store
        .workspace(
            &actor,
            api::Request {
                working: Some(working.clone()),
                command: Some(Command::OwnerRequest(request)),
            },
            100,
        )?
        .result
    else {
        return Err("created request".into());
    };
    let Some(Reply::OwnerRequest(recovered)) = store
        .workspace(
            &actor,
            api::Request {
                working: Some(working),
                command: Some(Command::OwnerRequest(api::OwnerRequest {
                    action: api::OwnerRequestAction::Lookup as i32,
                    account,
                    retry_key,
                    ..Default::default()
                })),
            },
            100,
        )?
        .result
    else {
        return Err("recovered request".into());
    };
    assert_eq!(created, recovered);
    Ok(())
}

// Every eligible account remains available through bounded preparation pages.
#[test]
fn owner_preparation_paginates_eligible_bindings() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let (domain, first) = setup(&store)?;
    // The managed domain, then its accounts.
    let mut all = vec![domain.clone(), first.clone()];
    let mut expected = std::collections::BTreeSet::from([first.asset_id]);
    for index in 0..32 {
        let account = create(
            &store,
            &actor,
            K::ProviderAccount,
            &format!("Registrar {index}"),
        )?;
        let mut details = metadata(api::ExternalAccountKind::Administration);
        details.subject = account.asset_id.clone();
        account_call(
            &store,
            &actor,
            api::ExternalAccount {
                target: Some(account.clone()),
                expected: Some(1),
                metadata: Some(details),
                add: vec![api::AccountLink {
                    kind: api::AccountLinkKind::ManagedResource as i32,
                    target: Some(domain.clone()),
                }],
                ..Default::default()
            },
        )?;
        all.push(account.clone());
        expected.insert(account.asset_id);
    }
    let before = store.usage()?;
    let mut request = api::OwnerRequest {
        action: api::OwnerRequestAction::Prepare as i32,
        target: Some(domain),
        ..Default::default()
    };
    let Reply::OwnerRequestPreparation(first) =
        call(&store, &actor, Command::OwnerRequest(request.clone()))?
    else {
        return Err("first choices page".into());
    };
    assert_eq!(first.choices.len(), 32);
    let first_next = first.next;
    request.preparation_cursor.clone_from(&first_next);
    assert!(request.preparation_cursor.is_some());
    let Reply::OwnerRequestPreparation(last) =
        call(&store, &actor, Command::OwnerRequest(request.clone()))?
    else {
        return Err("last choices page".into());
    };
    assert_eq!(last.choices.len(), 1);
    assert!(last.next.is_none());
    let actual = first
        .choices
        .into_iter()
        .chain(last.choices)
        .map(|item| {
            item.target
                .ok_or(Error::Corrupt)
                .map(|target| target.asset_id)
        })
        .collect::<Result<std::collections::BTreeSet<_>, _>>()?;
    assert_eq!(actual, expected);

    // A long grant offers exactly the accounts on which it permits the request itself.
    request.preparation_cursor = None;
    let every: Vec<_> = all
        .iter()
        .map(AssetRef::try_from)
        .collect::<Result<_, _>>()?;
    let mut readable = actor.grants[0].clone();
    readable.scope = Scope::Targets(among_absent(&every, 1_101));
    readable.writable = false;
    let mut requestable = actor.grants[0].clone();
    requestable.scope = Scope::Targets(among_absent(&every[..3], 1_101));
    let limited = Context {
        grants: vec![readable, requestable],
        ..actor.clone()
    };
    let Reply::OwnerRequestPreparation(offered) =
        call(&store, &limited, Command::OwnerRequest(request.clone()))?
    else {
        return Err("choices of a long grant".into());
    };
    let offered: std::collections::BTreeSet<_> = offered
        .choices
        .into_iter()
        .filter_map(|item| item.target)
        .map(|target| target.asset_id)
        .collect();
    let permitted = all[1..3].iter().map(|target| target.asset_id.clone());
    assert_eq!(offered, permitted.collect());
    request.preparation_cursor = first_next;

    assert_eq!(store.usage()?, before);
    let mut changed_authority = actor.clone();
    changed_authority.authority_revision += 1;
    assert!(matches!(
        call(
            &store,
            &changed_authority,
            Command::OwnerRequest(request.clone())
        ),
        Err(Error::Expired)
    ));
    create(&store, &actor, K::Domain, "Changed choices basis")?;
    assert!(matches!(
        call(&store, &actor, Command::OwnerRequest(request)),
        Err(Error::Expired)
    ));
    Ok(())
}

// Every admitted property and its permitted current value must remain accessible
// when the combined schema and values exceed a single transport frame.
#[test]
fn owner_preparation_bounds_combined_schema_and_values() -> TestResult {
    use prost::Message;
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let (domain, account) = setup(&store)?;
    let mut values = Vec::new();
    for index in 0..102 {
        let choice = index < 42;
        let Reply::Definitions(created) = call(
            &store,
            &actor,
            Command::Definition(api::Definition {
                name: format!("Property {index}"),
                r#type: if choice {
                    api::FieldType::Choice
                } else {
                    api::FieldType::Text
                } as i32,
                kinds: vec![K::Domain as i32],
                choices: if choice {
                    (0..64)
                        .map(|n| format!("{n:03}{}", "x".repeat(157)))
                        .collect()
                } else {
                    Vec::new()
                },
                ..Default::default()
            }),
        )?
        else {
            return Err("definition".into());
        };
        if !choice {
            values.push(text_field(&created.items[0].id, &"x".repeat(2048)));
        }
    }
    for (revision, batch) in (1..).zip(values.chunks(32)) {
        call(
            &store,
            &actor,
            Command::Write(api::Write {
                target: Some(domain.clone()),
                expected: Some(revision),
                kind: K::Domain as i32,
                changes: batch.to_vec(),
                ..Default::default()
            }),
        )?;
    }
    let mut request = api::OwnerRequest {
        action: api::OwnerRequestAction::Prepare as i32,
        account: Some(account),
        target: Some(domain),
        ..Default::default()
    };
    let before = store.usage()?;
    let mut seen = std::collections::BTreeSet::new();
    let mut current = 0;
    let mut first_cursor = None;
    loop {
        let result = store.workspace(
            &actor,
            api::Request {
                command: Some(Command::OwnerRequest(request.clone())),
                working: Some(api::WorkingContext::default()),
            },
            100,
        )?;
        assert!(
            result.encoded_len() <= omloom_store::workspace::MAX_REPLY_BYTES,
            "{} bytes",
            result.encoded_len()
        );
        let Some(Reply::OwnerRequestPreparation(page)) = result.result else {
            return Err("preparation page".into());
        };
        assert_eq!(page.revision, before.revision);
        for field in page.fields {
            assert!(seen.insert(field.key));
            if field.current.is_some() {
                current += 1;
            }
        }
        if first_cursor.is_none() {
            first_cursor = page.next.clone();
        }
        request.preparation_cursor = page.next;
        if request.preparation_cursor.is_none() {
            break;
        }
    }
    assert_eq!(seen.len(), 103);
    assert_eq!(current, values.len());
    assert_eq!(store.usage()?, before);
    request.preparation_cursor = first_cursor;
    assert!(request.preparation_cursor.is_some());
    let mut stale_authority = actor.clone();
    stale_authority.authority_revision += 1;
    assert!(matches!(
        call(
            &store,
            &stale_authority,
            Command::OwnerRequest(request.clone())
        ),
        Err(Error::Expired)
    ));
    create(&store, &actor, K::Domain, "Changed page basis")?;
    assert!(matches!(
        call(&store, &actor, Command::OwnerRequest(request)),
        Err(Error::Expired)
    ));
    Ok(())
}

// The durable owner-action namespace must not reduce the advertised 64-byte token range.
#[test]
fn owner_request_accepts_the_full_action_token_range() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let (domain, account) = setup(&store)?;
    for length in [58, 59, 64, 65] {
        let request = api::OwnerRequest {
            action: api::OwnerRequestAction::Create as i32,
            account: Some(account.clone()),
            account_revision: Some(2),
            target: Some(domain.clone()),
            target_revision: Some(1),
            change: "a".repeat(length),
            retry_key: format!("length-{length}"),
            expires_at_ms: 10_000,
            ..Default::default()
        };
        let before = store.usage()?;
        if length == 65 {
            assert_eq!(
                refused_field(owner_call(&store, &operator(), request)),
                (
                    "owner_request.change".into(),
                    FieldReason::TooLong { bytes: 64 }
                )
            );
            assert_eq!(store.usage()?, before);
        } else {
            let saved = owner_call(&store, &operator(), request.clone())?;
            assert_eq!(saved.change, request.change);
            let replay = owner_call(&store, &operator(), request)?;
            assert_eq!(saved.operation, replay.operation);
        }
    }
    Ok(())
}

// Selected account identity and metadata persist once; hidden fields and capabilities remain independent.
#[test]
fn accounts_keep_selected_current_metadata_without_secret_or_grant_copies() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let (_, account) = setup(&store)?;
    let actor = operator();
    let state = account_call(
        &store,
        &actor,
        api::ExternalAccount {
            target: Some(account.clone()),
            ..Default::default()
        },
    )?;
    assert_eq!(state.links.len(), 1);
    assert!(state.metadata_fully_readable);
    let before = store.usage()?;
    account_call(
        &store,
        &actor,
        api::ExternalAccount {
            target: Some(account.clone()),
            expected: Some(2),
            metadata: Some(metadata(api::ExternalAccountKind::Administration)),
            ..Default::default()
        },
    )?;
    assert_eq!(store.usage()?, before);
    let mut auditor = actor;
    auditor.grants[0].writable = false;
    auditor.grants[0].read = Fields::Selected(vec!["name".into(), "account_kind".into()]);
    let state = account_call(
        &store,
        &auditor,
        api::ExternalAccount {
            target: Some(account.clone()),
            ..Default::default()
        },
    )?;
    let permitted = state.metadata.ok_or("metadata")?;
    assert!(permitted.issuer.is_empty());
    assert!(permitted.subject.is_empty());
    assert!(permitted.login.is_none());
    assert!(state.links.is_empty());
    assert!(state.authorized.is_empty());
    assert!(!state.metadata_fully_readable);
    assert!(matches!(
        account_call(
            &store,
            &auditor,
            api::ExternalAccount {
                target: Some(account.clone()),
                expected: Some(2),
                metadata: Some(metadata(api::ExternalAccountKind::Administration)),
                remove: vec![api::AccountLink {
                    kind: api::AccountLinkKind::ManagedResource as i32,
                    target: Some(create(&store, &operator(), K::Domain, "other.test")?)
                }],
                ..Default::default()
            }
        ),
        Err(Error::Denied)
    ));
    drop(store);
    let store = Store::open(dir.path(), policy())?;
    assert_eq!(
        account_call(
            &store,
            &operator(),
            api::ExternalAccount {
                target: Some(account),
                ..Default::default()
            }
        )?
        .links
        .len(),
        1
    );
    Ok(())
}

// An account owner assertion never becomes verified success, queued work or executor authority.
#[test]
fn owner_requests_reuse_durable_operations_without_dispatch() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let (domain, account) = setup(&store)?;
    let actor = operator();
    let controller = api::ResponsibilityAssignment {
        facet: api::ResponsibilityFacet::AccountController as i32,
        mode: api::AssignmentMode::Explicit as i32,
        party: Some(api::PartyRef {
            issuer: "people.example".into(),
            subject: "founder".into(),
            kind: api::PartyKind::Individual as i32,
            name: "Founder".into(),
        }),
        ..Default::default()
    };
    store.workspace(
        &actor,
        api::Request {
            working: Some(api::WorkingContext {
                expected: Some(store.usage()?.revision),
                ..Default::default()
            }),
            command: Some(Command::Responsibility(api::Responsibility {
                target: Some(account.clone()),
                expected: Some(2),
                changes: vec![controller],
                action: api::ResponsibilityAction::Apply as i32,
                ..Default::default()
            })),
        },
        100,
    )?;
    let account_revision = store.asset(AssetRef::try_from(&account)?)?.revision;
    let request = api::OwnerRequest {
        action: api::OwnerRequestAction::Create as i32,
        account: Some(account.clone()),
        target: Some(domain),
        account_revision: Some(account_revision),
        target_revision: Some(1),
        change: "set-description".into(),
        arguments: vec![text_field("description", "Company domain")],
        retry_key: "requested-change".into(),
        expires_at_ms: 10_000,
        ..Default::default()
    };
    let created = owner_call(&store, &actor, request.clone())?;
    let operation = created.operation.ok_or("operation")?;
    assert_eq!(operation.state, wire::OperationState::Blocked as i32);
    assert_eq!(operation.outcome, wire::EffectOutcome::NotSent as i32);
    let before = store.usage()?;
    let replay = owner_call(&store, &actor, request)?;
    assert_eq!(
        replay.operation.as_ref().ok_or("operation")?.operation_id,
        operation.operation_id
    );
    assert_eq!(store.usage()?, before);
    assert!(matches!(
        store.claim(operation.operation_id.parse()?, "executor", 100, 200),
        Err(Error::UnsafeTransition)
    ));
    let transition = api::OwnerRequest {
        action: api::OwnerRequestAction::Approve as i32,
        account: Some(account.clone()),
        account_revision: Some(account_revision),
        operation_id: Some(operation.operation_id.clone()),
        expected: Some(1),
        ..Default::default()
    };
    let mut auditor = actor.clone();
    auditor.grants[0].writable = false;
    assert!(matches!(
        owner_call(&store, &auditor, transition.clone()),
        Err(Error::Denied)
    ));
    let mut approver = actor.clone();
    approver.actor = "company-approver".into();
    approver.grants[0].write = Fields::Selected(vec!["account.approve".into()]);
    let approved = owner_call(&store, &approver, transition)?;
    assert!(approved.approved);
    let report = api::OwnerRequest {
        action: api::OwnerRequestAction::Report as i32,
        account: Some(account.clone()),
        account_revision: Some(account_revision),
        operation_id: Some(operation.operation_id),
        expected: Some(2),
        reported_outcome: wire::EffectOutcome::Confirmed as i32,
        ..Default::default()
    };
    assert!(matches!(
        owner_call(&store, &approver, report.clone()),
        Err(Error::Denied)
    ));
    assert_eq!(
        store.asset(AssetRef::try_from(&account)?)?.revision,
        account_revision
    );
    let reported = owner_call(&store, &actor, report)?;
    assert!(reported.owner_reported);
    assert_eq!(
        reported.operation.as_ref().ok_or("operation")?.state,
        wire::OperationState::NeedsAttention as i32
    );
    drop(store);
    let store = Store::open(dir.path(), policy())?;
    let read = owner_call(
        &store,
        &actor,
        api::OwnerRequest {
            action: api::OwnerRequestAction::Read as i32,
            account: Some(account),
            operation_id: Some(reported.operation.ok_or("operation")?.operation_id),
            ..Default::default()
        },
    )?;
    assert!(read.approved && read.owner_reported);
    assert_eq!(
        read.arguments,
        vec![text_field("description", "Company domain")]
    );
    Ok(())
}

// The account card pages through the requests addressed to this account, and names none
// whose target the reader may not see.
#[test]
fn account_card_pages_its_own_visible_requests() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let (domain, account) = setup(&store)?;
    let other = create(&store, &actor, K::ProviderAccount, "Other registrar")?;
    let mut details = metadata(api::ExternalAccountKind::Administration);
    details.subject = "other".into();
    account_call(
        &store,
        &actor,
        api::ExternalAccount {
            target: Some(other.clone()),
            expected: Some(1),
            metadata: Some(details),
            add: vec![api::AccountLink {
                kind: api::AccountLinkKind::ManagedResource as i32,
                target: Some(domain.clone()),
            }],
            ..Default::default()
        },
    )?;
    let ask = |account: &wire::AssetRef, retry_key: String| -> Result<String, Error> {
        let state = owner_call(
            &store,
            &actor,
            api::OwnerRequest {
                action: api::OwnerRequestAction::Create as i32,
                account: Some(account.clone()),
                target: Some(domain.clone()),
                account_revision: Some(2),
                target_revision: Some(1),
                change: "set-description".into(),
                arguments: vec![text_field("description", &retry_key)],
                retry_key,
                expires_at_ms: 10_000,
                ..Default::default()
            },
        )?;
        Ok(state.operation.ok_or(Error::Corrupt)?.operation_id)
    };
    let foreign = ask(&other, "other".into())?;
    let asked = (0..21)
        .map(|index| ask(&account, format!("request-{index}")))
        .collect::<Result<std::collections::BTreeSet<_>, _>>()?;
    let page = |actor: &Context, cursor: Option<String>| {
        account_call(
            &store,
            actor,
            api::ExternalAccount {
                target: Some(account.clone()),
                requests_cursor: cursor,
                ..Default::default()
            },
        )
    };
    let first = page(&actor, None)?;
    assert_eq!(first.requests.len(), 20);
    assert_eq!(first.requests[0].target.as_ref(), Some(&domain));
    let next = first.requests_next.clone();
    assert!(next.is_some());
    let last = page(&actor, next.clone())?;
    assert_eq!(last.requests.len(), 1);
    assert!(last.requests_next.is_none());
    let listed = first
        .requests
        .into_iter()
        .chain(last.requests)
        .map(|request| request.operation_id)
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(listed, asked);
    assert!(!listed.contains(&foreign));

    let mut elsewhere = operator();
    elsewhere.grants[0].scope = Scope::Targets(vec![AssetRef::try_from(&account)?]);
    let hidden = page(&elsewhere, None)?;
    assert!(hidden.requests.is_empty());
    assert!(hidden.requests_next.is_none());

    create(&store, &actor, K::Domain, "changed.test")?;
    assert!(matches!(page(&actor, next), Err(Error::Expired)));
    Ok(())
}

// An account that becomes something else or leaves no longer holds its provider identity,
// so the same person can be recorded again.
#[test]
fn a_provider_identity_is_held_only_by_a_live_account() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let describe = |account: &wire::AssetRef| {
        account_call(
            &store,
            &actor,
            api::ExternalAccount {
                target: Some(account.clone()),
                expected: Some(1),
                metadata: Some(metadata(api::ExternalAccountKind::Administration)),
                ..Default::default()
            },
        )
    };
    let replace = |account: &wire::AssetRef, kind: K, adoption: wire::Adoption| -> TestResult {
        let mut changed = store.asset(AssetRef::try_from(account)?)?;
        let revision = changed.revision;
        changed.kind = kind as i32;
        changed.adoption = adoption as i32;
        store.save_asset(
            &admit(wire::record::Body::Asset(changed)),
            Some(revision),
            "operator",
            101,
        )?;
        Ok(())
    };
    let remove = |account: &wire::AssetRef| -> TestResult {
        call(
            &store,
            &actor,
            Command::Bulk(api::Bulk {
                targets: vec![account.clone()],
                expected: store.usage()?.revision,
                remove: true,
                ..Default::default()
            }),
        )?;
        Ok(())
    };
    let retype = |account: &wire::AssetRef| replace(account, K::Device, wire::Adoption::Adopted);
    let archive =
        |account: &wire::AssetRef| replace(account, K::ProviderAccount, wire::Adoption::Archived);
    let leave: [&dyn Fn(&wire::AssetRef) -> TestResult; 3] = [&remove, &archive, &retype];
    for leave in leave {
        let first = create(&store, &actor, K::ProviderAccount, "First")?;
        let second = create(&store, &actor, K::ProviderAccount, "Second")?;
        describe(&first)?;
        assert!(matches!(describe(&second), Err(Error::Conflict)));
        leave(&first)?;
        describe(&second)?;
        remove(&second)?;
    }
    Ok(())
}

// Owner assertions refine uncertainty but cannot contradict a previously definite effect.
#[test]
fn owner_reports_preserve_definite_effect_knowledge() -> TestResult {
    for definite in [
        wire::EffectOutcome::Confirmed,
        wire::EffectOutcome::ConfirmedNoEffect,
    ] {
        let dir = tempfile::tempdir()?;
        let store = Store::open(dir.path(), policy())?;
        let (domain, account) = setup(&store)?;
        let actor = operator();
        let created = owner_call(
            &store,
            &actor,
            api::OwnerRequest {
                action: api::OwnerRequestAction::Create as i32,
                account: Some(account.clone()),
                account_revision: Some(2),
                target: Some(domain),
                target_revision: Some(1),
                change: "set-description".into(),
                arguments: vec![text_field("description", "Requested description")],
                retry_key: "monotonic-report".into(),
                expires_at_ms: 10_000,
                ..Default::default()
            },
        )?
        .operation
        .ok_or("operation")?;
        let mut transition = api::OwnerRequest {
            action: api::OwnerRequestAction::Approve as i32,
            account: Some(account),
            account_revision: Some(2),
            operation_id: Some(created.operation_id.clone()),
            expected: Some(created.revision),
            ..Default::default()
        };
        let approved = owner_call(&store, &actor, transition.clone())?
            .operation
            .ok_or("operation")?;
        transition.action = api::OwnerRequestAction::Report as i32;
        transition.expected = Some(approved.revision);
        transition.reported_outcome = wire::EffectOutcome::Unknown as i32;
        let unknown = owner_call(&store, &actor, transition.clone())?
            .operation
            .ok_or("operation")?;
        transition.expected = Some(unknown.revision);
        transition.reported_outcome = definite as i32;
        let known = owner_call(&store, &actor, transition.clone())?
            .operation
            .ok_or("operation")?;
        transition.expected = Some(known.revision);
        let before = store.usage()?;
        owner_call(&store, &actor, transition.clone())?;
        assert_eq!(store.usage()?, before);
        for other in [
            wire::EffectOutcome::Unknown,
            wire::EffectOutcome::Confirmed,
            wire::EffectOutcome::ConfirmedNoEffect,
        ] {
            if other == definite {
                continue;
            }
            transition.reported_outcome = other as i32;
            assert!(matches!(
                owner_call(&store, &actor, transition.clone()),
                Err(Error::UnsafeTransition)
            ));
            assert_eq!(store.usage()?, before);
        }
        drop(store);
        let store = Store::open(dir.path(), policy())?;
        assert_eq!(
            store.operation(created.operation_id.parse()?)?.outcome,
            definite
        );
    }
    Ok(())
}

// A controller edit invalidates the previously accepted account basis, even with a fresh client revision.
#[test]
fn owner_request_cannot_cross_controller_revision() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let (domain, account) = setup(&store)?;
    let actor = operator();
    let current = store.asset(AssetRef::try_from(&account)?)?.revision;
    let state = owner_call(
        &store,
        &actor,
        api::OwnerRequest {
            action: api::OwnerRequestAction::Create as i32,
            account: Some(account.clone()),
            target: Some(domain.clone()),
            account_revision: Some(current),
            target_revision: Some(store.asset(AssetRef::try_from(&domain)?)?.revision),
            change: "set-description".into(),
            arguments: vec![text_field("description", "Requested change")],
            retry_key: "controller-change".into(),
            expires_at_ms: 10_000,
            ..Default::default()
        },
    )?;
    store.workspace(
        &actor,
        api::Request {
            working: Some(api::WorkingContext {
                expected: Some(store.usage()?.revision),
                ..Default::default()
            }),
            command: Some(Command::Responsibility(api::Responsibility {
                target: Some(account.clone()),
                expected: Some(current),
                action: api::ResponsibilityAction::Apply as i32,
                changes: vec![api::ResponsibilityAssignment {
                    facet: api::ResponsibilityFacet::AccountController as i32,
                    mode: api::AssignmentMode::Explicit as i32,
                    party: Some(api::PartyRef {
                        issuer: "people.example".into(),
                        subject: "successor".into(),
                        kind: api::PartyKind::Individual as i32,
                        name: "Successor".into(),
                    }),
                    ..Default::default()
                }],
                ..Default::default()
            })),
        },
        100,
    )?;
    let operation = state.operation.ok_or("operation")?;
    let before = store.usage()?;
    assert!(matches!(
        owner_call(
            &store,
            &actor,
            api::OwnerRequest {
                action: api::OwnerRequestAction::Approve as i32,
                account: Some(account.clone()),
                account_revision: Some(store.asset(AssetRef::try_from(&account)?)?.revision),
                operation_id: Some(operation.operation_id),
                expected: Some(operation.revision),
                ..Default::default()
            }
        ),
        Err(Error::Conflict)
    ));
    assert_eq!(store.usage()?, before);
    Ok(())
}

// Removing/retyping a referenced target or an account with pending owner work must not strand it.
#[test]
fn account_references_protect_resource_lifecycles() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let (domain, account) = setup(&store)?;
    let actor = operator();
    let before = store.usage()?;
    assert!(matches!(
        call(
            &store,
            &actor,
            Command::Bulk(api::Bulk {
                targets: vec![domain.clone()],
                expected: before.revision,
                remove: true,
                ..Default::default()
            })
        ),
        Err(Error::Conflict)
    ));
    assert_eq!(store.usage()?, before);
    owner_call(
        &store,
        &actor,
        api::OwnerRequest {
            action: api::OwnerRequestAction::Create as i32,
            account: Some(account.clone()),
            target: Some(domain),
            account_revision: Some(2),
            target_revision: Some(1),
            change: "set-description".into(),
            arguments: vec![text_field("description", "Company domain")],
            retry_key: "pending-owner".into(),
            expires_at_ms: 10_000,
            ..Default::default()
        },
    )?;
    let before = store.usage()?;
    assert!(matches!(
        call(
            &store,
            &actor,
            Command::Bulk(api::Bulk {
                targets: vec![account],
                expected: before.revision,
                remove: true,
                ..Default::default()
            })
        ),
        Err(Error::UnsafeTransition)
    ));
    assert_eq!(store.usage()?, before);
    Ok(())
}

// Retyping cannot strand outgoing account-owned bindings behind a non-account kind.
#[test]
fn account_owned_bindings_block_retyping_without_requests() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let (domain, account) = setup(&store)?;
    let target = AssetRef::try_from(&account)?;
    let old = store.asset(target)?;
    let mut replacement = asset();
    replacement.target = Some(account.clone());
    replacement.kind = K::Device as i32;
    replacement.revision = old.revision;
    let before = store.usage()?;
    assert!(matches!(
        store.save_asset(
            &admit(wire::record::Body::Asset(replacement)),
            Some(old.revision),
            "editor",
            100
        ),
        Err(Error::Conflict)
    ));
    assert_eq!(store.usage()?, before);
    let state = account_call(
        &store,
        &operator(),
        api::ExternalAccount {
            target: Some(account),
            ..Default::default()
        },
    )?;
    assert_eq!(state.links.len(), 1);
    assert_eq!(state.links[0].target.as_ref(), Some(&domain));
    Ok(())
}

// Account bindings are peer relationships and require both endpoints in the working selection.
#[test]
fn account_binding_requires_explicit_endpoint_context() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let account = create(&store, &actor, K::ProviderAccount, "Selected account")?;
    let domain = create(&store, &actor, K::Domain, "Outside selected account")?;
    let link = api::AccountLink {
        kind: api::AccountLinkKind::ManagedResource as i32,
        target: Some(domain.clone()),
    };
    let edit = |remove: bool, focused: bool| -> Result<api::Reply, Error> {
        store.workspace(
            &actor,
            api::Request {
                working: Some(api::WorkingContext {
                    expected: Some(store.usage()?.revision),
                    focus: focused.then(|| account.clone()),
                    roots: if focused {
                        vec![]
                    } else {
                        vec![account.clone(), domain.clone()]
                    },
                }),
                command: Some(Command::ExternalAccount(api::ExternalAccount {
                    target: Some(account.clone()),
                    expected: Some(
                        store
                            .asset(AssetRef::try_from(&account).map_err(|_| Error::Invalid)?)?
                            .revision,
                    ),
                    add: if remove { vec![] } else { vec![link.clone()] },
                    remove: if remove { vec![link.clone()] } else { vec![] },
                    ..Default::default()
                })),
            },
            100,
        )
    };
    let before = store.usage()?;
    assert!(matches!(edit(false, true), Err(Error::Denied)));
    assert_eq!(store.usage()?, before);
    edit(false, false)?;
    let before = store.usage()?;
    assert!(matches!(edit(true, true), Err(Error::Denied)));
    assert_eq!(store.usage()?, before);
    edit(true, false)?;
    assert!(
        account_call(
            &store,
            &actor,
            api::ExternalAccount {
                target: Some(account),
                ..Default::default()
            }
        )?
        .links
        .is_empty()
    );
    Ok(())
}

// Two teams share exactly two identities; separate SMTP accounts expose neither mail administration nor each other.
#[test]
fn overlapping_departments_and_smtp_consumers_keep_independent_authority() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let private_a = create(&store, &actor, K::Device, "Developer A private")?;
    let private_b = create(&store, &actor, K::Device, "Developer B private")?;
    let shared_one = create(&store, &actor, K::Device, "Shared one")?;
    let shared_two = create(&store, &actor, K::Device, "Shared two")?;
    let mail = create(&store, &actor, K::Service, "Mail service")?;
    let endpoint = create(&store, &actor, K::Interface, "SMTP endpoint")?;
    let product_a = create(&store, &actor, K::Service, "Product A")?;
    let product_b = create(&store, &actor, K::Service, "Product B")?;
    let account_a = create(&store, &actor, K::ProviderAccount, "SMTP product A")?;
    let account_b = create(&store, &actor, K::ProviderAccount, "SMTP product B")?;
    for (account, product, subject) in [
        (&account_a, &product_a, "product-a"),
        (&account_b, &product_b, "product-b"),
    ] {
        account_call(
            &store,
            &actor,
            api::ExternalAccount {
                target: Some(account.clone()),
                expected: Some(1),
                metadata: Some(api::AccountMetadata {
                    issuer: "mail.example".into(),
                    subject: subject.into(),
                    kind: api::ExternalAccountKind::Programmatic as i32,
                    delegation: api::AccountDelegation::Scoped as i32,
                    login: Some(subject.into()),
                    sender: Some(format!("{subject}@example.test")),
                    ..Default::default()
                }),
                add: vec![
                    api::AccountLink {
                        kind: api::AccountLinkKind::Service as i32,
                        target: Some(mail.clone()),
                    },
                    api::AccountLink {
                        kind: api::AccountLinkKind::Endpoint as i32,
                        target: Some(endpoint.clone()),
                    },
                    api::AccountLink {
                        kind: api::AccountLinkKind::Consumer as i32,
                        target: Some(product.clone()),
                    },
                ],
                ..Default::default()
            },
        )?;
    }
    let team = |targets: Vec<wire::AssetRef>| -> Result<Context, Box<dyn std::error::Error>> {
        let mut context = operator();
        context.grants[0].scope = Scope::Targets(
            targets
                .iter()
                .map(AssetRef::try_from)
                .collect::<Result<Vec<_>, _>>()?,
        );
        context.grants[0].write = Fields::Selected(vec!["account.use".into()]);
        Ok(context)
    };
    let mut a = team(vec![
        private_a.clone(),
        shared_one.clone(),
        shared_two.clone(),
        product_a,
        account_a.clone(),
    ])?;
    let b = team(vec![
        private_b,
        shared_one.clone(),
        shared_two.clone(),
        product_b,
        account_b.clone(),
    ])?;
    let devices = |context: &Context| -> Result<Vec<wire::AssetRef>, Error> {
        let Reply::Page(page) = call(
            &store,
            context,
            Command::Query(api::Query {
                kinds: vec![K::Device as i32],
                ..query()
            }),
        )?
        else {
            return Err(Error::Corrupt);
        };
        assert_eq!(page.total, page.items.len() as u64);
        page.items
            .into_iter()
            .map(|item| item.target.ok_or(Error::Corrupt))
            .collect::<Result<Vec<_>, _>>()
    };
    let devices_a = devices(&a)?;
    let devices_b = devices(&b)?;
    assert_eq!(devices_a.len(), 3);
    assert_eq!(devices_b.len(), 3);
    let overlap: Vec<_> = devices_a
        .iter()
        .filter(|target| devices_b.contains(target))
        .cloned()
        .collect();
    assert_eq!(overlap.len(), 2);
    assert!(overlap.contains(&shared_one) && overlap.contains(&shared_two));
    let state = account_call(
        &store,
        &a,
        api::ExternalAccount {
            target: Some(account_a.clone()),
            ..Default::default()
        },
    )?;
    assert_eq!(
        state.metadata.ok_or("metadata")?.kind,
        api::ExternalAccountKind::Programmatic as i32
    );
    assert_eq!(state.links.len(), 1);
    assert_eq!(state.links[0].kind, api::AccountLinkKind::Consumer as i32);
    assert!(
        state
            .authorized
            .contains(&(api::AccountCapability::WorkloadUse as i32))
    );
    assert!(
        !state
            .authorized
            .contains(&(api::AccountCapability::RevealSecret as i32))
    );
    assert!(
        !state
            .authorized
            .contains(&(api::AccountCapability::ShareReference as i32))
    );
    assert!(matches!(
        account_call(
            &store,
            &a,
            api::ExternalAccount {
                target: Some(account_b),
                ..Default::default()
            }
        ),
        Err(Error::Denied)
    ));
    assert!(matches!(
        account_call(
            &store,
            &a,
            api::ExternalAccount {
                target: Some(account_a),
                expected: Some(2),
                metadata: Some(metadata(api::ExternalAccountKind::Administration)),
                ..Default::default()
            }
        ),
        Err(Error::Denied)
    ));
    let mut auditor = actor;
    auditor.grants[0].writable = false;
    assert_eq!(devices(&auditor)?.len(), 4);
    let audited = account_call(
        &store,
        &auditor,
        api::ExternalAccount {
            target: Some(create(
                &store,
                &operator(),
                K::ProviderAccount,
                "Audit card",
            )?),
            ..Default::default()
        },
    )?;
    assert!(audited.authorized.is_empty());
    a.grants.push(Grant {
        scope: Scope::Targets(vec![AssetRef::try_from(&shared_one)?]),
        read: Fields::Selected(vec!["name".into()]),
        write: Fields::Selected(Vec::new()),
        writable: false,
    });
    a.grants[0].scope = Scope::Targets(vec![AssetRef::try_from(&private_a)?]);
    a.authority_revision += 1;
    assert_eq!(devices(&a)?.len(), 2);
    Ok(())
}

// Reading/using a selected account cannot publish its identity through a shared view definition.
#[test]
fn account_card_sharing_requires_its_own_capability() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let (_, account) = setup(&store)?;
    let mut actor = operator();
    actor.grants[0].write = Fields::Selected(vec!["account.use".into()]);
    let mut publish = api::SaveView {
        view: Some(api::SavedView {
            name: "Selected account".into(),
            query: Some(Box::new(api::Query {
                focus: Some(account.clone()),
                ..query()
            })),
            audiences: vec!["operations".into()],
            ..Default::default()
        }),
        publish: true,
        ..Default::default()
    };
    let before = store.usage()?;
    assert!(matches!(
        call(&store, &actor, Command::SaveView(publish.clone())),
        Err(Error::Denied)
    ));
    assert_eq!(store.usage()?, before);
    let mut focused = publish.clone();
    let query = publish
        .view
        .as_mut()
        .expect("view")
        .query
        .as_mut()
        .expect("query");
    query.focus = None;
    query.view = api::View::Network as i32;
    query.network = Some(Box::new(api::NetworkSelection {
        layout: Some(api::NetworkLayout {
            pins: vec![api::NetworkPin {
                target: Some(account.clone()),
                x: 10,
                y: 10,
            }],
            ..Default::default()
        }),
        ..Default::default()
    }));
    assert!(matches!(
        call(&store, &actor, Command::SaveView(publish.clone())),
        Err(Error::Denied)
    ));
    assert_eq!(store.usage()?, before);
    actor.grants[0].write = Fields::Selected(vec!["account.share".into()]);
    focused.view.as_mut().expect("view").name = "Focused account".into();
    let Reply::Views(focused) = call(&store, &actor, Command::SaveView(focused))? else {
        panic!("focused view");
    };
    let focused = &focused.items[0];
    assert_eq!(focused.audiences, vec!["operations"]);
    assert_eq!(
        focused
            .query
            .as_ref()
            .and_then(|query| query.focus.as_ref()),
        Some(&account)
    );
    let Reply::Views(reloaded) = call(&store, &actor, Command::Views(api::Empty {}))? else {
        panic!("reloaded views");
    };
    let reloaded = reloaded
        .items
        .iter()
        .find(|view| view.id == focused.id)
        .expect("published view");
    assert_eq!(reloaded.audiences, vec!["operations"]);
    assert_eq!(
        reloaded
            .query
            .as_ref()
            .and_then(|query| query.focus.as_ref()),
        Some(&account)
    );
    let Reply::Views(published) = call(&store, &actor, Command::SaveView(publish))? else {
        panic!("view");
    };
    assert_eq!(published.items[0].audiences, vec!["operations"]);
    Ok(())
}

// Denying binding disclosure must not bypass the account's hard selected-binding admission limit.
#[test]
fn hidden_binding_projection_cannot_bypass_account_limits() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let (_, account) = setup(&store)?;
    let actor = operator();
    let mut links = Vec::new();
    for index in 0..32 {
        links.push(api::AccountLink {
            kind: api::AccountLinkKind::ManagedResource as i32,
            target: Some(create(
                &store,
                &actor,
                K::Domain,
                &format!("domain-{index}.test"),
            )?),
        });
    }
    let extra = links.pop().ok_or("extra")?;
    let mut restricted = actor;
    restricted.grants[0].read = Fields::Selected(vec!["name".into()]);
    restricted.grants[0].write = Fields::Selected(vec!["account.bindings".into()]);
    account_call(
        &store,
        &restricted,
        api::ExternalAccount {
            target: Some(account.clone()),
            expected: Some(2),
            add: links,
            ..Default::default()
        },
    )?;
    let before = store.usage()?;
    assert!(matches!(
        account_call(
            &store,
            &restricted,
            api::ExternalAccount {
                target: Some(account),
                expected: Some(3),
                add: vec![extra],
                ..Default::default()
            }
        ),
        Err(Error::Limit)
    ));
    assert_eq!(store.usage()?, before);
    Ok(())
}
