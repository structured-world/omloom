use super::*;
use api::{reply::Result as Reply, request::Command};
use std::collections::BTreeSet;

// Anonymous packages reuse only explicitly confirmed target custody. New boots
// cannot silently inherit a prior package's host/OS/interface associations.
#[test]
fn anonymous_packages_require_fresh_matching_and_keep_current_custody() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let mut input = host_import::draft();
    input.report.as_mut().ok_or("report")?.source_basis.clear();
    let review = host_import::preview(&store, input.clone())?;
    let accepted = host_import::accept(&store, &review)?;
    let before = store.usage()?;
    assert_eq!(
        host_import::accept(&store, &review)?.targets,
        accepted.targets
    );
    assert_eq!(store.usage()?, before, "lost-reply replay writes nothing");
    input.report.as_mut().ok_or("report")?.observed_at = 200;
    for (selection, target) in input.selection.iter_mut().zip(&accepted.targets) {
        selection.target = Some(target.clone());
    }
    input.report.as_mut().ok_or("report")?.findings[1].fields =
        vec![text_field("name", "Observed OS label")];
    host_import::accept(&store, &host_import::preview(&store, input.clone())?)?;
    let Reply::Detail(detail) = call(
        &store,
        &operator(),
        Command::Read(api::Read {
            target: Some(accepted.targets[1].clone()),
            ..Default::default()
        }),
    )?
    else {
        return Err("detail".into());
    };
    assert_eq!(
        detail.item.as_ref().ok_or("item")?.fields,
        vec![text_field("name", "Native OS")]
    );
    assert_eq!(
        detail.observed[0]
            .evidence
            .as_ref()
            .ok_or("evidence")?
            .fields,
        vec![text_field("name", "Observed OS label")]
    );
    let rows = store.usage()?.rows;
    input.report.as_mut().ok_or("report")?.observed_at = 300;
    host_import::accept(&store, &host_import::preview(&store, input.clone())?)?;
    assert_eq!(store.usage()?.rows[0], rows[0]);
    assert_eq!(
        store.usage()?.rows[1],
        rows[1],
        "fresh equal packages do not accumulate evidence history"
    );
    drop(store);
    let store = Store::open(dir.path(), policy())?;
    let before = store.usage()?;
    assert!(matches!(
        call(&store, &operator(), Command::HostImport(input.clone()))?,
        Reply::Mutation(_)
    ));
    assert_eq!(store.usage()?, before);
    input.selection.iter_mut().for_each(|v| v.target = None);
    let other = host_import::accept(&store, &host_import::preview(&store, input)?)?;
    assert_ne!(
        other.targets, accepted.targets,
        "a separately confirmed adoption cannot silently reuse anonymous identities"
    );
    Ok(())
}

// Refresh source options must never contain a selection absent from the new
// package, even when prior manual host custody exists.
#[test]
fn anonymous_refresh_without_hardware_omits_host_source_option() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let mut input = host_import::draft();
    input.report.as_mut().ok_or("report")?.source_basis.clear();
    let accepted = host_import::accept(&store, &host_import::preview(&store, input.clone())?)?;
    let mut report = input.report.ok_or("report")?;
    report.findings.remove(0);
    report.findings[0].parent = None;
    let before = store.usage()?;
    let Reply::HostSourceOptions(options) = call(
        &store,
        &operator(),
        Command::HostSources(api::HostSources {
            host: accepted.targets.first().cloned(),
            report: Some(report),
            ..Default::default()
        }),
    )?
    else {
        return Err("source options".into());
    };
    assert!(options.sources.is_empty());
    assert_eq!(store.usage()?, before);
    Ok(())
}

// Eligibility probes reuse existing manual custody, reveal only permitted
// targets inside this host, and never retain another candidate/source registry.
#[test]
fn anonymous_refresh_probes_current_scoped_custody_without_writes() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let mut input = host_import::draft();
    input.report.as_mut().ok_or("report")?.source_basis.clear();
    let accepted = host_import::accept(&store, &host_import::preview(&store, input.clone())?)?;
    let Reply::HostSourceOptions(options) = call(
        &store,
        &operator(),
        Command::HostSources(api::HostSources {
            host: Some(accepted.targets[0].clone()),
            report: input.report,
            ..Default::default()
        }),
    )?
    else {
        return Err("sources".into());
    };
    let source = options.sources[0].reference.clone();
    let other = create(&store, &operator(), K::Device, "Unmapped candidate")?;
    let before = store.usage()?;
    let action = || {
        Command::HostSources(api::HostSources {
            host: Some(accepted.targets[0].clone()),
            probe: Some(api::HostSourceProbe {
                source_ref: source.clone(),
                targets: vec![
                    accepted.targets[1].clone(),
                    accepted.targets[2].clone(),
                    other.clone(),
                ],
            }),
            ..Default::default()
        })
    };
    let Reply::HostSourceOptions(value) = call(&store, &operator(), action())? else {
        return Err("probe".into());
    };
    assert_eq!(
        value.sources[0]
            .matchable_targets
            .iter()
            .map(|v| (&v.asset_id, &v.incarnation))
            .collect::<BTreeSet<_>>(),
        accepted.targets[1..]
            .iter()
            .map(|v| (&v.asset_id, &v.incarnation))
            .collect()
    );
    let mut limited = operator();
    limited.grants[0].scope = Scope::Targets(vec![
        AssetRef::try_from(&accepted.targets[0])?,
        AssetRef::try_from(&accepted.targets[1])?,
    ]);
    let Reply::HostSourceOptions(value) = call(&store, &limited, action())? else {
        return Err("restricted probe".into());
    };
    assert_eq!(
        value.sources[0].matchable_targets,
        vec![accepted.targets[1].clone()]
    );
    assert_eq!(store.usage()?, before);
    Ok(())
}

fn candidates(
    store: &Store,
    actor: &Context,
    finding: api::HostFinding,
    cursor: Option<String>,
) -> Result<api::IdentityCandidates, Error> {
    let Reply::IdentityCandidates(value) = call(
        store,
        actor,
        Command::FindIdentityCandidates(api::FindIdentityCandidates {
            finding: Some(finding),
            cursor,
            ..Default::default()
        }),
    )?
    else {
        return Err(Error::Corrupt);
    };
    Ok(value)
}

// Observed comparisons are shown directly in the candidate review. Their
// values must remain readable text/numbers rather than Rust enum diagnostics.
#[test]
fn observed_candidate_values_are_user_facing() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let mut input = host_import::draft();
    let report = input.report.as_mut().ok_or("report")?;
    report.source_basis.clear();
    report.findings[0]
        .fields
        .push(text_field("model", "Same chassis"));
    report.findings[1].fields.push(wire::Field {
        name: "logical_cpus".into(),
        value: Some(wire::field::Value::Integer(8)),
    });
    let findings = report.findings.clone();
    let accepted = host_import::accept(&store, &host_import::preview(&store, input.clone())?)?;
    input.report.as_mut().ok_or("report")?.observed_at = 200;
    for (selection, target) in input.selection.iter_mut().zip(accepted.targets) {
        selection.target = Some(target);
    }
    host_import::accept(&store, &host_import::preview(&store, input)?)?;
    let before = store.usage()?;
    for (finding, name, expected) in [
        (&findings[0], "model", "Same chassis"),
        (&findings[1], "logical_cpus", "8"),
    ] {
        let result = candidates(&store, &operator(), finding.clone(), None)?;
        assert_eq!(result.explanations.len(), 1);
        let messages: Vec<_> = result.explanations[0]
            .matches
            .iter()
            .filter(|message| message.starts_with(&format!("{name}: source ")))
            .collect();
        assert_eq!(messages.len(), 1);
        assert_eq!(
            messages[0]
                .split_once(" reports ")
                .ok_or("observed explanation")?
                .1,
            format!("{expected}; inspect its collection window before assuming continuity")
        );
    }
    assert_eq!(store.usage()?, before);
    Ok(())
}

// Same-shape fleets remain tied and pageable. Contradictory serials do not
// disappear behind a generic shape match, and hidden evidence never admits a hit.
#[test]
fn descriptive_candidates_are_explained_paged_scoped_and_read_only() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let mut targets = Vec::new();
    for index in 0..30 {
        let Reply::Mutation(value) = call(
            &store,
            &operator(),
            Command::Write(api::Write {
                kind: K::Device as i32,
                changes: vec![
                    text_field("name", &format!("Fleet {index}")),
                    text_field("model", "Same chassis"),
                    text_field("serial", &format!("serial-{index}")),
                ],
                ..Default::default()
            }),
        )?
        else {
            return Err("create".into());
        };
        targets.push(value.targets[0].clone());
    }
    let finding = api::HostFinding {
        key: "hardware".into(),
        kind: K::Device as i32,
        fields: vec![
            text_field("model", "Same chassis"),
            text_field("serial", "new serial"),
        ],
        ..Default::default()
    };
    let before = store.usage()?;
    let started = std::time::Instant::now();
    #[cfg(feature = "diagnostics")]
    let mut store = store;
    #[cfg(feature = "diagnostics")]
    #[cfg(feature = "diagnostics")]
    static PROBED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    #[cfg(feature = "diagnostics")]
    store.set_diagnostic_query_check(|database, query| {
        if query.contains(" AS priority WHERE priority>0") {
            PROBED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let plan = database.explain_cypher(query).expect("candidate plan");
            assert!(plan.contains("IndexScan("), "{plan}");
            assert!(!plan.contains("NodeScan("), "{plan}");
            assert!(!plan.contains("Traverse"), "{plan}");
        }
    });
    let first = candidates(&store, &operator(), finding.clone(), None)?;
    #[cfg(feature = "diagnostics")]
    assert!(PROBED.load(std::sync::atomic::Ordering::Relaxed) > 0);
    assert_eq!(first.items.len(), 25);
    assert_eq!(first.explanations.len(), 25);
    assert!(
        first
            .explanations
            .iter()
            .all(|v| v.matches.iter().any(|v| v.starts_with("model:"))
                && v.conflicts.iter().any(|v| v.starts_with("serial:"))
                && !v.unknowns.is_empty())
    );
    let next = first.next.clone();
    let second = candidates(&store, &operator(), finding.clone(), first.next)?;
    assert_eq!(second.items.len(), 5);
    assert!(second.next.is_none());
    let actual = first
        .items
        .iter()
        .chain(&second.items)
        .map(|v| {
            v.target
                .as_ref()
                .ok_or("target")
                .map(|t| t.asset_id.clone())
        })
        .collect::<std::result::Result<BTreeSet<_>, _>>()?;
    assert_eq!(actual.len(), targets.len());
    let mut limited = operator();
    limited.grants[0].scope = Scope::Targets(vec![AssetRef::try_from(&targets[0])?]);
    let visible = candidates(&store, &limited, finding.clone(), None)?;
    assert_eq!(visible.items.len(), 1);
    assert_eq!(visible.items[0].target.as_ref(), Some(&targets[0]));
    limited.grants[0].read = Fields::Selected(vec!["name".into()]);
    assert!(
        candidates(&store, &limited, finding.clone(), None)?
            .items
            .is_empty()
    );
    eprintln!(
        "descriptive fleet: coverage=30/30, automatic bindings=0, pages=2, elapsed={:?}",
        started.elapsed()
    );
    assert_eq!(
        store.usage()?,
        before,
        "candidate inspection writes nothing"
    );
    let mut changed_authority = operator();
    changed_authority.authority_revision += 1;
    assert!(matches!(
        candidates(&store, &changed_authority, finding.clone(), next.clone()),
        Err(Error::Expired)
    ));
    create(&store, &operator(), K::Device, "An unrelated edit")?;
    assert!(matches!(
        candidates(&store, &operator(), finding, next),
        Err(Error::Expired)
    ));
    Ok(())
}

fn claim(kind: api::HostIdentityKind, digest: char) -> api::HostIdentityClaim {
    api::HostIdentityClaim {
        kind: kind as i32,
        namespace: "fixture/identifiers".into(),
        digest: digest.to_string().repeat(64),
        quality: api::HostIdentityQuality::Movable as i32,
    }
}

// The strongest evidence the reader may see decides the place of a candidate, and one that
// agrees in several ways is listed once. Evidence that is hidden neither ranks nor admits.
#[test]
fn candidates_are_ranked_by_the_evidence_their_reader_may_see() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let mut input = host_import::draft();
    let report = input.report.as_mut().ok_or("report")?;
    report.findings[0].identity = vec![claim(api::HostIdentityKind::HardwareUuid, '1')];
    let identified = host_import::accept(&store, &host_import::preview(&store, input)?)?
        .targets
        .remove(0);
    let device = |fields: &[(&str, &str)]| -> Result<wire::AssetRef, Error> {
        let write = api::Write {
            kind: K::Device as i32,
            changes: fields.iter().map(|(n, v)| text_field(n, v)).collect(),
            ..Default::default()
        };
        match call(&store, &operator(), Command::Write(write))? {
            Reply::Mutation(mut created) => Ok(created.targets.remove(0)),
            _ => Err(Error::Corrupt),
        }
    };
    let named = device(&[("name", "Rack twin")])?;
    let described = device(&[("name", "Rack twin"), ("model", "Same chassis")])?;
    device(&[("name", "Unrelated"), ("model", "Other chassis")])?;
    let finding = api::HostFinding {
        key: "hardware".into(),
        kind: K::Device as i32,
        identity: vec![claim(api::HostIdentityKind::HardwareUuid, '1')],
        fields: vec![
            text_field("name", "Rack twin"),
            text_field("model", "Same chassis"),
        ],
        ..Default::default()
    };
    // Only a source reports the model of this one; nobody accepted it.
    let mut reported = asset();
    reported.observed = vec![observation(
        &omloom_contracts::ids::SourceId::generate().to_string(),
        50,
        vec![text_field("model", "Same chassis")],
    )];
    let observed = reported.target.clone().ok_or("target")?;
    store.save_asset(
        &admit(wire::record::Body::Asset(reported)),
        None,
        "provider",
        50,
    )?;
    let mut modelled = vec![&described, &observed];
    modelled.sort_by(|a, b| a.asset_id.cmp(&b.asset_id));
    let before = store.usage()?;
    let mut reader = operator();
    for (read, expected) in [
        (
            Fields::All,
            [vec![&identified], modelled.clone(), vec![&named]].concat(),
        ),
        (
            Fields::Selected(vec!["name".into(), "model".into()]),
            [modelled.clone(), vec![&named]].concat(),
        ),
        (
            Fields::Selected(vec!["model".into(), "identity_evidence".into()]),
            [vec![&identified], modelled.clone()].concat(),
        ),
        (Fields::Selected(vec!["description".into()]), vec![]),
    ] {
        reader.grants[0].read = read;
        let found = candidates(&store, &reader, finding.clone(), None)?;
        let found: Vec<_> = found
            .items
            .iter()
            .filter_map(|v| v.target.as_ref())
            .collect();
        assert_eq!(found, expected);
    }
    // Without the model both twins agree by name alone, so only identity orders them.
    reader.grants[0].read = Fields::Selected(vec!["name".into()]);
    let mut twins = vec![&named, &described];
    twins.sort_by(|a, b| a.asset_id.cmp(&b.asset_id));
    let found = candidates(&store, &reader, finding, None)?;
    let found: Vec<_> = found
        .items
        .iter()
        .filter_map(|v| v.target.as_ref())
        .collect();
    assert_eq!(found, twins);
    assert_eq!(store.usage()?, before);
    Ok(())
}

// Clones and moved components can repeat real identifiers. Layer-specific
// evidence must return both candidates without choosing or merging either.
#[test]
fn clones_reinstall_and_moved_interfaces_remain_explained_candidates() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let mut targets = Vec::new();
    let mut report = None;
    for basis in ['c', 'd'] {
        let mut input = host_import::draft();
        let value = input.report.as_mut().ok_or("report")?;
        value.source_basis = basis.to_string().repeat(64);
        value.findings[0].identity = vec![claim(api::HostIdentityKind::HardwareUuid, '1')];
        value.findings[1].identity = vec![claim(api::HostIdentityKind::InstallationId, '2')];
        value.findings[2].identity = vec![claim(api::HostIdentityKind::FactoryMac, '3')];
        report = Some(value.clone());
        targets.push(host_import::accept(&store, &host_import::preview(&store, input)?)?.targets);
    }
    let report = report.ok_or("report")?;
    let before = store.usage()?;
    for (index, finding) in report.findings.iter().enumerate() {
        let result = candidates(&store, &operator(), finding.clone(), None)?;
        assert_eq!(result.items.len(), 2);
        let actual = result
            .items
            .iter()
            .filter_map(|v| v.target.clone())
            .collect::<Vec<_>>();
        assert!(actual.contains(&targets[0][index]));
        assert!(actual.contains(&targets[1][index]));
        assert!(
            result
                .explanations
                .iter()
                .all(|v| v.matches.iter().any(|v| v.contains("cloning or movement")))
        );
    }
    let Some(Reply::IdentityCandidates(rooted)) = store
        .workspace(
            &operator(),
            api::Request {
                command: Some(Command::FindIdentityCandidates(
                    api::FindIdentityCandidates {
                        finding: Some(report.findings[1].clone()),
                        ..Default::default()
                    },
                )),
                working: Some(api::WorkingContext {
                    roots: vec![targets[0][0].clone()],
                    ..Default::default()
                }),
            },
            100,
        )?
        .result
    else {
        return Err("rooted candidates".into());
    };
    assert_eq!(rooted.items.len(), 1);
    assert_eq!(rooted.items[0].target.as_ref(), Some(&targets[0][1]));
    let mut reinstall = report.findings[1].clone();
    reinstall.identity[0].digest = "4".repeat(64);
    let result = candidates(&store, &operator(), reinstall, None)?;
    assert_eq!(
        result.items.len(),
        2,
        "descriptive search still works when the installation ID changes"
    );
    assert!(result.explanations.iter().all(|v| {
        v.conflicts
            .iter()
            .any(|v| v.contains("different reported identifier"))
    }));
    let mut forged_host = report.findings[2].clone();
    forged_host.kind = K::Device as i32;
    assert!(matches!(
        candidates(&store, &operator(), forged_host, None),
        Err(Error::Invalid)
    ));
    assert_eq!(store.usage()?, before);
    Ok(())
}

// An accepted name is found among more resources than one page holds, also after
// reopening, and looking for it writes nothing.
#[test]
fn an_accepted_name_is_matched_beyond_one_page_without_writes() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    for index in 0..129 {
        create(&store, &operator(), K::Device, &format!("Existing {index}"))?;
    }
    let before = store.usage()?;
    let finding = api::HostFinding {
        key: "hardware".into(),
        kind: K::Device as i32,
        fields: vec![text_field("name", "Existing 128")],
        ..Default::default()
    };
    let result = candidates(&store, &operator(), finding.clone(), None)?;
    assert_eq!(result.items.len(), 1);
    assert_eq!(result.items[0].fields, finding.fields);
    assert_eq!(store.usage()?, before);
    drop(store);
    let store = Store::open(dir.path(), policy())?;
    assert_eq!(store.usage()?, before);
    assert_eq!(
        candidates(&store, &operator(), finding, None)?.items.len(),
        1
    );
    assert_eq!(store.usage()?, before);
    Ok(())
}
