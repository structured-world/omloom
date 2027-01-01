use super::*;

// A common upstream is a counterexample only after that subject is authorized, not merely discovered.
#[test]
fn hidden_shared_power_upstream_is_restricted_without_target_disclosure() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let a = create(&store, &actor, K::PowerFeed, "Visible feed A")?;
    let b = create(&store, &actor, K::PowerFeed, "Visible feed B")?;
    let hidden = create(&store, &actor, K::Device, "Hidden shared upstream")?;
    for item in [&a, &b, &hidden] {
        survey(&store, &actor, item)?;
    }
    supply(&store, &actor, &a, &hidden)?;
    supply(&store, &actor, &b, &hidden)?;
    let mut limited = actor.clone();
    limited.grants[0].scope =
        Scope::Targets(vec![AssetRef::try_from(&a)?, AssetRef::try_from(&b)?]);
    let sources = [a, b];
    let before = store.usage()?;
    for boundaries in [Vec::new(), vec![hidden.clone()]] {
        let result = evaluate(&store, &limited, &sources, &boundaries)?;
        assert_eq!(result.reason, api::RequirementReason::Restricted as i32);
        assert!(result.results.iter().all(|v| v.target.is_none()));
        assert!(
            result
                .results
                .iter()
                .flat_map(|v| &v.power_paths)
                .flat_map(|path| &path.nodes)
                .all(|node| node.target.as_ref() != Some(&hidden)
                    && node.name.as_deref() != Some("Hidden shared upstream"))
        );
    }
    let allowed = evaluate(&store, &actor, &sources, &[])?;
    assert_eq!(allowed.state, api::RequirementState::Failed as i32);
    assert_eq!(allowed.results[0].target.as_ref(), Some(&hidden));
    assert_eq!(allowed.results[0].power_paths.len(), 2);
    for (index, path) in allowed.results[0].power_paths.iter().enumerate() {
        assert_eq!(path.source as usize, index);
        assert_eq!(path.nodes[0].target.as_ref(), Some(&sources[index]));
        assert_eq!(path.nodes[1].target.as_ref(), Some(&hidden));
    }
    assert_eq!(store.usage()?, before);
    let visible = create(&store, &actor, K::PowerFeed, "Visible shared source")?;
    for source in &sources {
        supply(&store, &actor, source, &visible)?;
    }
    limited.grants[0].scope = Scope::Targets(vec![
        AssetRef::try_from(&sources[0])?,
        AssetRef::try_from(&sources[1])?,
        AssetRef::try_from(&visible)?,
    ]);
    let before = store.usage()?;
    let counterexample = evaluate(&store, &limited, &sources, &[])?;
    assert_eq!(counterexample.state, api::RequirementState::Failed as i32);
    assert_eq!(counterexample.results[0].target.as_ref(), Some(&visible));
    assert_eq!(counterexample.results[0].power_paths.len(), 2);
    assert!(
        counterexample.results[0]
            .power_paths
            .iter()
            .flat_map(|path| &path.nodes)
            .all(|node| node.target.as_ref() != Some(&hidden))
    );
    assert_eq!(store.usage()?, before);
    Ok(())
}

fn survey(store: &Store, actor: &Context, resource: &wire::AssetRef) -> TestResult {
    let definition = api::PhysicalDefinition {
        target: Some(resource.clone()),
        basis: "Reviewed current upstream supply connections".into(),
        power_sources_complete: true,
        ..Default::default()
    };
    let view = physical(
        store,
        actor,
        api::physical::Action::Define(api::PhysicalDefinitionEdit {
            definition: Some(definition.clone()),
        }),
    )?;
    assert_eq!(view.definitions, vec![definition]);
    Ok(())
}
fn supply(
    store: &Store,
    actor: &Context,
    from: &wire::AssetRef,
    to: &wire::AssetRef,
) -> TestResult {
    call(
        store,
        actor,
        Command::Relation(api::Relationship {
            relation: Some(wire::Relation {
                from: Some(from.clone()),
                to: Some(to.clone()),
                kind: wire::RelationKind::PoweredBy as i32,
                ..Default::default()
            }),
            remove: false,
        }),
    )?;
    Ok(())
}
fn evaluate(
    store: &Store,
    actor: &Context,
    sources: &[wire::AssetRef],
    boundaries: &[wire::AssetRef],
) -> Result<api::RequirementEvaluation, Error> {
    let result = call(
        store,
        actor,
        Command::EvaluateRequirements(api::EvaluateRequirements {
            cursor: None,
            anchor: sources.first().cloned(),
            nodes: vec![api::RequirementNode {
                expression: Some(api::requirement_node::Expression::PowerPaths(
                    api::PowerPathRequirement {
                        sources: sources.into(),
                        boundaries: boundaries.into(),
                    },
                )),
            }],
            root: 0,
        }),
    )?;
    match result {
        Reply::RequirementEvaluation(v) => Ok(v),
        _ => Err(Error::Corrupt),
    }
}

// Feed names and absent edges do not qualify independent paths; only complete bounded paths do.
#[test]
fn power_path_checks_use_current_scoped_topology_without_snapshots() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let a = create(&store, &actor, K::PowerFeed, "Feed A")?;
    let b = create(&store, &actor, K::PowerFeed, "Feed B")?;
    let root_a = create(&store, &actor, K::PowerFeed, "Terminal A")?;
    let root_b = create(&store, &actor, K::PowerFeed, "Terminal B")?;
    let sources = [a.clone(), b.clone()];
    assert_eq!(
        evaluate(&store, &actor, &sources, &sources)?.reason,
        api::RequirementReason::Missing as i32
    );
    for resource in [&a, &b] {
        survey(&store, &actor, resource)?;
    }
    assert_eq!(
        evaluate(&store, &actor, &sources, &sources)?.state,
        api::RequirementState::Satisfied as i32
    );
    assert_eq!(
        evaluate(
            &store,
            &actor,
            &[a.clone(), a.clone()],
            std::slice::from_ref(&a)
        )?
        .state,
        api::RequirementState::Failed as i32
    );
    supply(&store, &actor, &a, &root_a)?;
    supply(&store, &actor, &b, &root_b)?;
    assert_eq!(
        evaluate(&store, &actor, &sources, &sources)?.reason,
        api::RequirementReason::ScopeMismatch as i32
    );
    let terminals = [root_a.clone(), root_b.clone()];
    assert_eq!(
        evaluate(&store, &actor, &sources, &terminals)?.reason,
        api::RequirementReason::Missing as i32
    );
    for resource in &terminals {
        survey(&store, &actor, resource)?;
    }
    let before = store.usage()?;
    survey(&store, &actor, &root_b)?;
    assert_eq!(
        store.usage()?,
        before,
        "Equal source assertions add no rows or audit detail"
    );
    assert_eq!(
        evaluate(&store, &actor, &sources, &terminals)?.state,
        api::RequirementState::Satisfied as i32
    );
    assert_eq!(store.usage()?, before);
    supply(&store, &actor, &b, &root_a)?;
    let before = store.usage()?;
    assert_eq!(
        evaluate(&store, &actor, &sources, &terminals)?.state,
        api::RequirementState::Failed as i32
    );
    let mut limited = actor.clone();
    limited.grants[0].scope = Scope::Targets(vec![
        AssetRef::try_from(&a)?,
        AssetRef::try_from(&b)?,
        AssetRef::try_from(&root_b)?,
    ]);
    let denied = evaluate(&store, &limited, &sources, &terminals)?;
    assert_eq!(denied.reason, api::RequirementReason::Restricted as i32);
    assert!(
        denied
            .results
            .iter()
            .all(|r| r.target.is_none() && r.evidence.is_empty())
    );
    limited = actor.clone();
    limited.grants[0].read = Fields::Selected(vec!["name".into(), "relations".into()]);
    assert_eq!(
        evaluate(&store, &limited, &sources, &terminals)?.reason,
        api::RequirementReason::Restricted as i32
    );
    assert_eq!(store.usage()?, before);
    drop(store);
    let store = Store::open(dir.path(), policy())?;
    assert_eq!(
        evaluate(&store, &actor, &sources, &terminals)?.state,
        api::RequirementState::Failed as i32
    );
    assert_eq!(store.usage()?, before);
    Ok(())
}

// A shared physical UPS is a real dependency, not another duplicated power-feed inventory.
#[test]
fn feed_paths_follow_existing_hardware_and_input_ports() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let a = create(&store, &actor, K::PowerFeed, "Rack feed A")?;
    let b = create(&store, &actor, K::PowerFeed, "Rack feed B")?;
    let pdu_a = create(&store, &actor, K::PowerFeed, "PDU A")?;
    let pdu_b = create(&store, &actor, K::PowerFeed, "PDU B")?;
    let ups = create(&store, &actor, K::Device, "One physical UPS")?;
    let inlet = create(&store, &actor, K::Port, "UPS input")?;
    let utility = create(&store, &actor, K::PowerFeed, "Selected utility boundary")?;
    for resource in [&a, &b, &pdu_a, &pdu_b, &ups, &inlet, &utility] {
        survey(&store, &actor, resource)?;
    }
    for (from, to) in [
        (&a, &pdu_a),
        (&b, &pdu_b),
        (&pdu_a, &ups),
        (&pdu_b, &ups),
        (&ups, &inlet),
        (&inlet, &utility),
    ] {
        supply(&store, &actor, from, to)?;
    }
    let sources = [a.clone(), b.clone()];
    let result = evaluate(&store, &actor, &sources, std::slice::from_ref(&utility))?;
    assert_eq!(result.state, api::RequirementState::Failed as i32);
    assert_eq!(result.results[0].target, Some(ups.clone()));
    let mut limited = actor;
    limited.grants[0].scope = Scope::Targets(vec![
        AssetRef::try_from(&a)?,
        AssetRef::try_from(&b)?,
        AssetRef::try_from(&pdu_a)?,
        AssetRef::try_from(&pdu_b)?,
        AssetRef::try_from(&ups)?,
    ]);
    let result = evaluate(&store, &limited, &sources, &[utility])?;
    assert_eq!(
        result.state,
        api::RequirementState::Failed as i32,
        "A visible shared UPS is a complete counterexample without reading its private upstream network"
    );
    assert_eq!(result.results[0].target.as_ref(), Some(&ups));
    let paths = &result.results[0].power_paths;
    assert_eq!(paths.len(), 2);
    for (index, pdu) in [&pdu_a, &pdu_b].into_iter().enumerate() {
        assert_eq!(
            paths[index]
                .nodes
                .iter()
                .filter_map(|node| node.target.as_ref())
                .collect::<Vec<_>>(),
            [&sources[index], pdu, &ups]
        );
        assert_eq!(
            paths[index].nodes[2].name.as_deref(),
            Some("One physical UPS")
        );
    }
    let mut hidden_names = limited.clone();
    hidden_names.grants[0].read = Fields::Selected(vec!["relations".into(), "physical".into()]);
    let no_names = evaluate(&store, &hidden_names, &sources, &[])?;
    assert_eq!(no_names.state, api::RequirementState::Failed as i32);
    assert!(
        no_names.results[0]
            .power_paths
            .iter()
            .flat_map(|path| &path.nodes)
            .all(|node| node.name.is_none())
    );
    let partial = evaluate(&store, &limited, &sources, &[])?;
    assert_eq!(
        partial.state,
        api::RequirementState::Failed as i32,
        "A known shared UPS needs no invented terminal source to establish the counterexample"
    );
    Ok(())
}

// Only exact, fully disclosed direct bindings qualify an automatic pair. Rack choices are contextual inputs.
#[test]
fn recorded_power_input_choices_are_bounded_and_authorized() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let rack = create(&store, &actor, K::Rack, "Rack")?;
    let device = create(&store, &actor, K::Device, "Server")?;
    let a = create(&store, &actor, K::Port, "Input A")?;
    let b = create(&store, &actor, K::Port, "Input B")?;
    for port in [&a, &b] {
        supply(&store, &actor, &device, port)?;
    }
    call(
        &store,
        &actor,
        Command::Relation(api::Relationship {
            relation: Some(wire::Relation {
                from: Some(device.clone()),
                to: Some(rack.clone()),
                kind: wire::RelationKind::InstalledIn as i32,
                ..Default::default()
            }),
            remove: false,
        }),
    )?;
    const READS: [&str; 3] = [
        "-[r:POWERED_BY]->(o:OmAsset) RETURN",
        "RETURN {asset_id:d.asset_id,incarnation:d.incarnation,kind:d.kind,adoption:d.adoption}",
        "adoption:n.adoption,name:n.name",
    ];
    static SEEN: [std::sync::atomic::AtomicBool; READS.len()] =
        [const { std::sync::atomic::AtomicBool::new(false) }; READS.len()];
    store.set_diagnostic_query_check(|db, statement| {
        if let Some(read) = READS.iter().position(|read| statement.contains(read)) {
            SEEN[read].store(true, std::sync::atomic::Ordering::Relaxed);
            let plan = db
                .explain_plan(statement, None)
                .expect("bounded power input plan")
                .explain();
            assert!(
                plan.contains("IndexScan(") && plan.contains("ON omasset_asset_id(asset_id)"),
                "{plan}"
            );
            assert!(!plan.contains("NodeScan("), "{plan}");
        }
    });
    let inputs =
        |actor: &Context, anchor: &wire::AssetRef| -> Result<api::PowerInputChoices, Error> {
            let Reply::Detail(detail) = call(
                &store,
                actor,
                Command::Read(api::Read {
                    target: Some(anchor.clone()),
                    power_inputs: true,
                    ..Default::default()
                }),
            )?
            else {
                return Err(Error::Corrupt);
            };
            detail.power_inputs.ok_or(Error::Corrupt)
        };
    assert!(!inputs(&actor, &device)?.complete);
    survey(&store, &actor, &device)?;
    let before = store.usage()?;
    let pair = inputs(&actor, &device)?;
    assert!(pair.complete);
    assert_eq!(pair.inputs.len(), 2);
    assert!(
        pair.inputs
            .iter()
            .any(|entry| entry.target.as_ref() == Some(&a))
    );
    assert!(
        pair.inputs
            .iter()
            .any(|entry| entry.target.as_ref() == Some(&b))
    );
    let rack_inputs = inputs(&actor, &rack)?;
    assert!(!rack_inputs.complete);
    assert_eq!(rack_inputs.inputs.len(), 2);
    for (read, seen) in READS.iter().zip(&SEEN) {
        assert!(seen.load(std::sync::atomic::Ordering::Relaxed), "{read}");
    }
    let mut restricted = actor.clone();
    restricted.grants[0].scope =
        Scope::Targets(vec![AssetRef::try_from(&device)?, AssetRef::try_from(&a)?]);
    let partial = inputs(&restricted, &device)?;
    assert!(!partial.complete);
    assert_eq!(partial.inputs.len(), 1);
    assert_eq!(partial.inputs[0].target.as_ref(), Some(&a));
    assert_eq!(store.usage()?, before);
    Ok(())
}

// Exhausting the discovery allowance in one predicate does not restore it for a sibling predicate.
#[test]
fn power_requirements_share_the_discovered_node_budget() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let a = create(&store, &actor, K::PowerFeed, "Large fanout")?;
    let b = create(&store, &actor, K::PowerFeed, "Other input")?;
    let c = create(&store, &actor, K::PowerFeed, "Separate C")?;
    let d = create(&store, &actor, K::PowerFeed, "Separate D")?;
    let parents = (0..127).map(|index| format!("Upstream {index}"));
    for parent in create_many(&store, &actor, None, K::PowerFeed, parents, "")? {
        supply(&store, &actor, &a, &parent)?;
    }
    for source in [&c, &d] {
        survey(&store, &actor, source)?;
    }
    let before = store.usage()?;
    let predicate = |sources, boundaries| api::RequirementNode {
        expression: Some(api::requirement_node::Expression::PowerPaths(
            api::PowerPathRequirement {
                sources,
                boundaries,
            },
        )),
    };
    let Reply::RequirementEvaluation(result) = call(
        &store,
        &actor,
        Command::EvaluateRequirements(api::EvaluateRequirements {
            anchor: Some(a.clone()),
            root: 2,
            cursor: None,
            nodes: vec![
                predicate(vec![a, b], vec![]),
                predicate(vec![c.clone(), d.clone()], vec![c, d]),
                api::RequirementNode {
                    expression: Some(api::requirement_node::Expression::Group(
                        api::RequirementGroup {
                            kind: api::RequirementGroupKind::All as i32,
                            members: vec![0, 1],
                            minimum: 0,
                        },
                    )),
                },
            ],
        }),
    )?
    else {
        panic!("requirement evaluation");
    };
    for node in &result.results[..2] {
        assert_eq!(node.reason, api::RequirementReason::Incomplete as i32);
    }
    assert!(result.results[1].power_paths.is_empty());
    assert_eq!(store.usage()?, before);
    Ok(())
}

// Cyclic paths explain the reachable cycle boundary with its permitted Unicode name.
#[test]
fn power_cycle_explains_the_permitted_chain() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let a = create(&store, &actor, K::PowerFeed, "Input A")?;
    let b = create(&store, &actor, K::PowerFeed, "Input B")?;
    let long_name = "界".repeat(53);
    let first = create(&store, &actor, K::PowerFeed, &long_name)?;
    let second = create(&store, &actor, K::PowerFeed, "Cycle return")?;
    for source in [&a, &b, &first, &second] {
        survey(&store, &actor, source)?;
    }
    for (from, to) in [(&a, &first), (&first, &second), (&second, &first)] {
        supply(&store, &actor, from, to)?;
    }
    let before = store.usage()?;
    let result = evaluate(&store, &actor, &[a.clone(), b.clone()], &[b])?;
    assert_eq!(result.state, api::RequirementState::Unknown as i32);
    assert_eq!(result.reason, api::RequirementReason::Cycle as i32);
    let finding = &result.results[0];
    assert_eq!(finding.target.as_ref(), Some(&first));
    let path = &finding.power_paths[0];
    assert_eq!(
        path.nodes
            .iter()
            .filter_map(|node| node.target.as_ref())
            .collect::<Vec<_>>(),
        [&a, &first]
    );
    let label = path.nodes[1].name.as_deref().ok_or(Error::Corrupt)?;
    assert_eq!(label, long_name);
    assert_eq!(store.usage()?, before);
    Ok(())
}

// The trusted record API admits longer names than the workspace editor. Their
// projection must retain exact identities without consuming the reply budget.
#[test]
fn power_witness_bounds_trusted_record_labels() -> TestResult {
    use prost::Message;
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let a = create(&store, &actor, K::PowerFeed, "Input A")?;
    let b = create(&store, &actor, K::PowerFeed, "Input B")?;
    let shared = create(&store, &actor, K::PowerFeed, "Shared input")?;
    let mut asset = store.asset(AssetRef::try_from(&shared)?)?;
    let original = "界".repeat(1300);
    let name = asset
        .intended
        .iter_mut()
        .filter_map(|field| field.field.as_mut())
        .find(|field| field.name == "name")
        .ok_or(Error::Corrupt)?;
    name.value = Some(wire::field::Value::Text(original.clone()));
    let revision = asset.revision;
    let bytes = wire::Record {
        body: Some(wire::record::Body::Asset(asset)),
    }
    .encode_to_vec();
    let record = omloom_contracts::decode(
        &bytes,
        omloom_contracts::Limits::default(),
        &omloom_contracts::MemoryBudget::new(16 * 1024 * 1024),
    )?;
    store.save_asset(&record, Some(revision), "fixture", 100)?;
    for source in [&a, &b] {
        supply(&store, &actor, source, &shared)?;
    }
    let before = store.usage()?;
    let result = evaluate(&store, &actor, &[a, b], &[])?;
    assert_eq!(result.state, api::RequirementState::Failed as i32);
    for path in &result.results[0].power_paths {
        let last = path.nodes.last().ok_or(Error::Corrupt)?;
        assert_eq!(last.target.as_ref(), Some(&shared));
        let label = last.name.as_deref().ok_or(Error::Corrupt)?;
        assert!(label.len() <= 512 && label.ends_with('…'));
        assert!(original.starts_with(label.trim_end_matches('…')));
    }
    assert_eq!(result.results[0].power_paths.len(), 2);
    assert_eq!(store.usage()?, before);
    Ok(())
}

// Two references to one asset with different incarnations cannot alias one metadata row.
#[test]
fn power_paths_validate_every_requested_incarnation() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let a = create(&store, &actor, K::PowerFeed, "Live feed")?;
    let b = create(&store, &actor, K::PowerFeed, "Different incarnation")?;
    survey(&store, &actor, &a)?;
    let stale = wire::AssetRef {
        asset_id: a.asset_id.clone(),
        incarnation: b.incarnation,
    };
    let inputs = [a, stale];
    let result = evaluate(&store, &actor, &inputs, &inputs)?;
    assert_eq!(result.reason, api::RequirementReason::Restricted as i32);
    assert!(result.results.iter().all(|r| r.target.is_none()));
    Ok(())
}

// Recording manual work evaluates the persisted power postcondition through the common evaluator.
#[test]
fn recorded_step_evaluates_its_power_postcondition() -> TestResult {
    assert_recorded_power_postcondition(true)
}

// Healthy recorded paths must remain satisfied, not inherit a failure-only completion result.
#[test]
fn recorded_step_preserves_a_satisfied_power_postcondition() -> TestResult {
    assert_recorded_power_postcondition(false)
}

fn assert_recorded_power_postcondition(shared_supply: bool) -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let rack = create(&store, &actor, K::Rack, "Planning rack")?;
    let item = create(&store, &actor, K::Device, "Installed server")?;
    let feeds = [
        create(&store, &actor, K::PowerFeed, "Terminal feed A")?,
        create(&store, &actor, K::PowerFeed, "Terminal feed B")?,
    ];
    let terminals = [
        create(&store, &actor, K::PowerFeed, "Independent terminal A")?,
        create(&store, &actor, K::PowerFeed, "Independent terminal B")?,
    ];
    for feed in feeds.iter().chain(&terminals) {
        survey(&store, &actor, feed)?;
    }
    supply(&store, &actor, &feeds[0], &terminals[0])?;
    supply(&store, &actor, &feeds[1], &terminals[1])?;
    assert_eq!(
        evaluate(&store, &actor, &feeds, &terminals)?.state,
        api::RequirementState::Satisfied as i32
    );
    let mut plan = draft(&store, &actor, item, rack.clone())?;
    plan.steps[0].control = Some(api::PlanControl {
        check: Some(api::EvaluateRequirements {
            cursor: None,
            anchor: Some(rack),
            nodes: vec![api::RequirementNode {
                expression: Some(api::requirement_node::Expression::PowerPaths(
                    api::PowerPathRequirement {
                        sources: feeds.to_vec(),
                        boundaries: terminals.to_vec(),
                    },
                )),
            }],
            root: 0,
        }),
        ..Default::default()
    });
    let saved = physical(
        &store,
        &actor,
        api::physical::Action::Save(api::PhysicalSave { plan: Some(plan) }),
    )?
    .plan
    .ok_or(Error::Corrupt)?;
    if shared_supply {
        supply(&store, &actor, &feeds[1], &terminals[0])?;
    }
    let expected = evaluate(&store, &actor, &feeds, &terminals)?;
    assert_eq!(
        expected.state,
        if shared_supply {
            api::RequirementState::Failed
        } else {
            api::RequirementState::Satisfied
        } as i32
    );
    let recorded = physical(
        &store,
        &actor,
        api::physical::Action::Complete(api::PhysicalCompletion {
            plan: Some(api::PhysicalPlanKey {
                id: saved.id.ok_or(Error::Corrupt)?,
                revision: saved.revision,
            }),
            completed_steps: vec![0],
            actual_state: true,
            discrepancy: Some("Recorded manually completed installation".into()),
            ..Default::default()
        }),
    )?
    .plan
    .ok_or(Error::Corrupt)?;
    assert_eq!(
        recorded.steps[0].state,
        api::PhysicalStepState::Recorded as i32
    );
    assert_eq!(recorded.steps[0].checked_state, Some(expected.state));
    assert_eq!(recorded.steps[0].checked_reason, Some(expected.reason));
    Ok(())
}

// The typed power predicate survives the existing plan codec without an early source/geometry gate.
#[test]
fn power_postcondition_uses_the_common_persisted_plan() -> TestResult {
    let dir = tempfile::tempdir()?;
    let store = Store::open(dir.path(), policy())?;
    let actor = operator();
    let rack = create(&store, &actor, K::Rack, "Unmeasured planning rack")?;
    let item = create(&store, &actor, K::Device, "Partly specified server")?;
    let a = create(&store, &actor, K::PowerFeed, "Unqualified feed A")?;
    let b = create(&store, &actor, K::PowerFeed, "Unqualified feed B")?;
    let mut plan = draft(&store, &actor, item, rack.clone())?;
    let check = api::EvaluateRequirements {
        cursor: None,
        anchor: Some(rack),
        nodes: vec![api::RequirementNode {
            expression: Some(api::requirement_node::Expression::PowerPaths(
                api::PowerPathRequirement {
                    sources: vec![a, b],
                    boundaries: vec![],
                },
            )),
        }],
        root: 0,
    };
    plan.steps[0].control = Some(api::PlanControl {
        check: Some(check.clone()),
        ..Default::default()
    });
    let saved = physical(
        &store,
        &actor,
        api::physical::Action::Save(api::PhysicalSave { plan: Some(plan) }),
    )?
    .plan
    .ok_or(Error::Corrupt)?;
    assert_eq!(
        saved.steps[0]
            .control
            .as_ref()
            .and_then(|c| c.check.as_ref()),
        Some(&check)
    );
    let key = api::PhysicalPlanKey {
        id: saved.id.ok_or(Error::Corrupt)?,
        revision: saved.revision,
    };
    drop(store);
    let store = Store::open(dir.path(), policy())?;
    let before = store.usage()?;
    let loaded = physical(&store, &actor, api::physical::Action::Load(key))?
        .plan
        .ok_or(Error::Corrupt)?;
    assert_eq!(
        loaded.steps[0]
            .control
            .as_ref()
            .and_then(|c| c.check.as_ref()),
        Some(&check)
    );
    assert_eq!(store.usage()?, before);
    Ok(())
}
