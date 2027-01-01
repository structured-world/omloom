use super::*;

pub(super) struct PlacementEffect<'a> {
    pub(super) proposal: &'a api::PhysicalPlacement,
    pub(super) item: AssetRef,
}

impl Tx<'_> {
    fn readmit_physical_replacements(
        &mut self,
        context: &Context,
        plan: &api::PhysicalPlan,
        selected: &BTreeMap<u32, bool>,
        working: &api::WorkingContext,
    ) -> Result<()> {
        let id = plan.id.as_deref().ok_or(Error::Corrupt)?;
        let mut proposal = api::PhysicalPlan {
            id: Some(id.into()),
            ..Default::default()
        };
        let mut indexes = [None; crate::plans::MAX_STEPS];
        for (&index, &done) in selected {
            let step = &plan.steps[index as usize];
            if !done || step.state == api::PhysicalStepState::Recorded as i32 {
                continue;
            }
            let Some(api::physical_step::Action::Replacement(replacement)) = &step.action else {
                continue;
            };
            if replacement.volume.is_some() {
                let row = self
                    .get(&reservations::reservation_key(id, index as usize))?
                    .ok_or(Error::Conflict)?;
                if string(&row, "claim")? != format!("plan/{id}/{index}") {
                    return Err(Error::Corrupt);
                }
            }
            self.clear_physical_reservation(id, index as usize)?;
            indexes[index as usize] = Some(proposal.steps.len() as u32);
            proposal.steps.push(step.clone());
        }
        // External prerequisites were checked on the original graph. Preserve ordering among
        // this atomic batch, without replaying recorded steps or counting its holds twice.
        for step in &mut proposal.steps {
            if let Some(control) = &mut step.control {
                control.after.retain_mut(|dependency| {
                    if let Some(index) = indexes[dependency.step as usize] {
                        dependency.step = index;
                        true
                    } else {
                        false
                    }
                });
            }
        }
        self.assess_physical(context, &proposal, working)
            .map_err(|failure| failure.error)?;
        Ok(())
    }
    pub(super) fn installed_bindings(&self, item: AssetRef) -> Result<Vec<wire::Relation>> {
        let rows=self.query("MATCH (a:OmAsset {asset_id:$key})-[:OmRelationFrom]->(r:OmRow) WHERE r.kind=$kind RETURN properties(r) AS p LIMIT 2",params([("key",text(asset_key(item))),("kind",int(wire::RelationKind::InstalledIn as u64)?)]))?;
        if rows.len() > 1 {
            return Err(Error::Conflict);
        }
        rows.iter().map(inventory::relation_projection).collect()
    }
    pub(super) fn record_physical_placement(
        &mut self,
        context: &Context,
        effect: PlacementEffect<'_>,
        report: &api::PhysicalCompletion,
        index: usize,
        working: &api::WorkingContext,
        now: u64,
    ) -> Result<()> {
        let plan = report.plan.as_ref().ok_or(Error::Invalid)?.id.as_str();
        let placement = effect.proposal;
        let item = effect.item;
        let enclosure = parse_target(placement.enclosure.as_ref())?;
        self.physical_access(context, item, working, true)?;
        self.physical_access(context, enclosure, working, true)?;
        self.require_no_pending_operations(item)?;
        let reservation = self.get(&reservations::reservation_key(plan, index))?;
        if reservation.is_none() && !report.actual_state {
            return Err(Error::Conflict);
        }
        if let Some(row) = &reservation
            && string(row, "claim")? != format!("plan/{plan}/{index}")
        {
            return Err(Error::Corrupt);
        }
        if let Some(lock) = self.get(&format!("physical-lock/{}", network::identity(item)))?
            && string(&lock, "owner")? != plan
        {
            return Err(Error::Conflict);
        }
        // Consume this hold inside the same transaction so re-admission does not count it twice.
        // Any rejected report rolls back the consumption together with all other effects.
        self.clear_physical_reservation(plan, index)?;
        if !report.actual_state {
            let proposal = api::PhysicalPlan {
                id: Some(plan.into()),
                steps: vec![api::PhysicalStep {
                    action: Some(api::physical_step::Action::Placement(
                        api::PhysicalPlacement {
                            item: Some(target_wire(item)),
                            enclosure: placement.enclosure.clone(),
                            volume: placement.volume,
                            material: None,
                        },
                    )),
                    ..Default::default()
                }],
                ..Default::default()
            };
            self.assess_physical(context, &proposal, working)
                .map_err(|failure| failure.error)?;
        }
        let existing = self.installed_bindings(item)?;
        let binding = if let Some(existing) = existing.first() {
            if existing.to != placement.enclosure {
                return Err(Error::UnsafeTransition);
            }
            existing.clone()
        } else {
            let relation = wire::Relation {
                relation_id: RelationId::generate().to_string(),
                from: Some(target_wire(item)),
                to: Some(target_wire(enclosure)),
                kind: wire::RelationKind::InstalledIn as i32,
                revision: 1,
                authority_id: self.workspace_authority()?,
            };
            let selection = self.selection(context, working, true)?;
            self.check_relationship(context, &selection, &relation)?;
            self.save_physical_relation(&relation, &context.actor, now, plan, report.actual_state)?;
            relation
        };
        self.store_physical_pose(
            &binding,
            placement.volume.as_ref().ok_or(Error::Invalid)?,
            &context.actor,
        )?;
        Ok(())
    }
    pub(super) fn complete_physical_steps(
        &mut self,
        context: &Context,
        value: api::PhysicalCompletion,
        working: &api::WorkingContext,
        now: u64,
    ) -> Result<api::PhysicalPlan> {
        let key = value.plan.as_ref().ok_or(Error::Invalid)?;
        if key.revision == 0
            || value.completed_steps.len() + value.not_performed_steps.len() > 64
            || value.discrepancy.as_ref().is_some_and(|s| s.len() > 2048)
        {
            return Err(Error::Invalid);
        }
        let mut plan = self.load_physical_plan(context, key, working, true)?;
        self.refresh_plan_control(context, &mut plan, working, now)?;
        let state = api::PhysicalPlanState::try_from(plan.state).map_err(|_| Error::Corrupt)?;
        if !matches!(
            state,
            api::PhysicalPlanState::Reserved
                | api::PhysicalPlanState::Partial
                | api::PhysicalPlanState::Cancelled
        ) && !(value.actual_state && state == api::PhysicalPlanState::Draft)
        {
            return Err(Error::UnsafeTransition);
        }
        let mut selected = BTreeMap::new();
        for (indexes, done) in [
            (&value.completed_steps, true),
            (&value.not_performed_steps, false),
        ] {
            for index in indexes {
                if *index as usize >= plan.steps.len() || selected.insert(*index, done).is_some() {
                    return Err(Error::Invalid);
                }
            }
        }
        for (&index, &done) in &selected {
            let step = &plan.steps[index as usize];
            if done
                && step.state != api::PhysicalStepState::Recorded as i32
                && step.readiness != api::PlanReadiness::Ready as i32
            {
                if !value.actual_state {
                    return Err(Error::UnsafeTransition);
                }
                if value
                    .discrepancy
                    .as_ref()
                    .is_none_or(|s| s.trim().is_empty())
                {
                    return Err(Error::Invalid);
                }
            }
        }
        if value.actual_state && state == api::PhysicalPlanState::Draft {
            // Unreported and declined work must not acquire resources belonging to other plans.
            for (&index, &done) in &selected {
                if !done {
                    continue;
                }
                let step = &plan.steps[index as usize];
                match step.action.as_ref().ok_or(Error::Corrupt)? {
                    api::physical_step::Action::Placement(p) => {
                        if let Some(item) = Placement::from(p).actual(&plan.materials)? {
                            self.lock_physical_part(item, &key.id)?;
                        }
                    }
                    api::physical_step::Action::Replacement(r) => {
                        for part in [r.previous.as_ref(), r.replacement.as_ref()]
                            .into_iter()
                            .flatten()
                        {
                            self.lock_physical_part(parse_target(Some(part))?, &key.id)?;
                        }
                    }
                    api::physical_step::Action::Wiring(w) => {
                        for target in wiring::targets(w)? {
                            self.lock_physical_part(target, &key.id)?;
                        }
                    }
                }
            }
        }
        let replacements = selected
            .iter()
            .filter_map(|(&index, &done)| {
                let step = &plan.steps[index as usize];
                if !done || step.state == api::PhysicalStepState::Recorded as i32 {
                    return None;
                }
                match &step.action {
                    Some(api::physical_step::Action::Replacement(r)) => Some(r),
                    _ => None,
                }
            })
            .collect::<Vec<_>>();
        if !replacements.is_empty() {
            if !value.actual_state {
                self.readmit_physical_replacements(context, &plan, &selected, working)?;
            }
            self.record_physical_replacements(context, &replacements, &value, working, now)?;
        }
        let mut changed = false;
        // Explicit hardware transitions precede placement realization in this atomic report.
        for replacements_first in [true, false] {
            for (&index, &done) in &selected {
                if matches!(
                    plan.steps[index as usize].action,
                    Some(api::physical_step::Action::Replacement(_))
                ) != replacements_first
                {
                    continue;
                }
                let wiring_basis = match &plan.steps[index as usize].action {
                    Some(api::physical_step::Action::Wiring(w))
                        if done
                            && plan.steps[index as usize].state
                                != api::PhysicalStepState::Recorded as i32 =>
                    {
                        Some(match w.basis.as_ref().ok_or(Error::Corrupt)? {
                            api::physical_wiring::Basis::ExpectedEndRevision(revision) => *revision,
                            api::physical_wiring::Basis::AfterStep(prior) => {
                                let prior =
                                    plan.steps.get(*prior as usize).ok_or(Error::Corrupt)?;
                                if prior.state != api::PhysicalStepState::Recorded as i32 {
                                    return Err(Error::UnsafeTransition);
                                }
                                let Some(api::physical_step::Action::Wiring(prior)) = &prior.action
                                else {
                                    return Err(Error::Corrupt);
                                };
                                prior.result_revision.ok_or(Error::Corrupt)?
                            }
                        })
                    }
                    _ => None,
                };
                let placement_item = if done {
                    match plan.steps[index as usize].action.as_ref() {
                        Some(api::physical_step::Action::Placement(p)) => {
                            Placement::from(p).actual(&plan.materials)?
                        }
                        _ => None,
                    }
                } else {
                    None
                };
                let step = &mut plan.steps[index as usize];
                let action = step.action.as_mut().ok_or(Error::Corrupt)?;
                let desired = if done {
                    api::PhysicalStepState::Recorded
                } else {
                    api::PhysicalStepState::NotPerformed
                };
                if step.state == desired as i32 {
                    continue;
                }
                if matches!(
                    api::PhysicalStepState::try_from(step.state),
                    Ok(api::PhysicalStepState::Recorded | api::PhysicalStepState::NotPerformed)
                ) {
                    return Err(Error::Conflict);
                }
                if done {
                    match action {
                        api::physical_step::Action::Placement(p) => self
                            .record_physical_placement(
                                context,
                                PlacementEffect {
                                    proposal: p,
                                    item: placement_item.ok_or(Error::Incomplete)?,
                                },
                                &value,
                                index as usize,
                                working,
                                now,
                            )?,
                        api::physical_step::Action::Replacement(_) => {
                            self.clear_physical_reservation(&key.id, index as usize)?;
                        }
                        api::physical_step::Action::Wiring(w) => {
                            self.record_wiring(
                                context,
                                w,
                                wiring_basis.ok_or(Error::Corrupt)?,
                                &value,
                                working,
                                now,
                            )?;
                        }
                    }
                } else {
                    self.clear_physical_reservation(&key.id, index as usize)?;
                }
                step.state = desired as i32;
                self.put(
                    &format!("plan/{}/{index}", key.id),
                    &format!("plan/{}", key.id),
                    Class::Inventory,
                    step_row(step)?,
                )?;
                changed = true;
            }
        }
        if let Some(discrepancy) = value.discrepancy {
            let header = format!("plan/{}", key.id);
            let mut row = self.get(&header)?.ok_or(Error::Corrupt)?;
            if row.get("description").and_then(Value::as_str) != Some(discrepancy.as_str()) {
                operations::strip_envelope(&mut row);
                row.insert("description".into(), text(discrepancy));
                self.put(&header, "plans", Class::Inventory, row)?;
                changed = true;
            }
        }
        self.refresh_plan_control(context, &mut plan, working, now)?;
        self.release_resolved_physical_locks(&plan)?;
        let terminal = plan.steps.iter().all(|step| {
            matches!(
                api::PhysicalStepState::try_from(step.state),
                Ok(api::PhysicalStepState::Recorded | api::PhysicalStepState::NotPerformed)
            ) && (step.state != api::PhysicalStepState::Recorded as i32
                || step
                    .control
                    .as_ref()
                    .and_then(|c| c.check.as_ref())
                    .is_none()
                || step.checked_state == Some(api::RequirementState::Satisfied as i32))
        });
        // Complete also refreshes postconditions; an unstarted plan must not become partial.
        let reported = plan.steps.iter().any(|step| {
            matches!(
                api::PhysicalStepState::try_from(step.state),
                Ok(api::PhysicalStepState::Recorded | api::PhysicalStepState::NotPerformed)
            )
        });
        let next = if !reported {
            state
        } else if terminal {
            plan.reserved_until_ms = None;
            if plan
                .steps
                .iter()
                .any(|s| s.state == api::PhysicalStepState::Recorded as i32)
                && plan.steps.iter().all(|s| {
                    s.state == api::PhysicalStepState::Recorded as i32
                        || s.readiness == api::PlanReadiness::Unselected as i32
                })
            {
                api::PhysicalPlanState::Completed
            } else {
                api::PhysicalPlanState::Cancelled
            }
        } else {
            api::PhysicalPlanState::Partial
        };
        if !changed && plan.state == next as i32 {
            return Ok(plan);
        }
        self.physical_state(context, &mut plan, next, now)?;
        Ok(plan)
    }
}
