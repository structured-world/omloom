use super::*;

impl Tx<'_> {
    /// Marks a part of finished work, which from then on leaves with age.
    pub(super) fn settle(
        &mut self,
        table: &'static table::Table,
        key: &str,
        old: &Properties,
        now: u64,
    ) -> Result<()> {
        let mut row = old.clone();
        row.insert("at".into(), int(now)?);
        self.save_against(table, key, row, Some(old))?;
        Ok(())
    }
    pub(super) fn load_physical_plan(
        &self,
        context: &Context,
        request: &api::PhysicalPlanKey,
        working: &api::WorkingContext,
        write: bool,
    ) -> Result<api::PhysicalPlan> {
        let id = PlanId::parse(&request.id)
            .map_err(|_| Error::Invalid)?
            .to_string();
        let row = self.find(&PLAN, &id)?.ok_or(Error::Missing)?;
        if string(&row, "actor")? != context.actor {
            return Err(Error::Denied);
        }
        if request.revision != 0 && number(&row, "revision")? != request.revision {
            return Err(Error::Conflict);
        }
        let state = i32::try_from(number(&row, "state")?).map_err(|_| Error::Corrupt)?;
        let terminal = matches!(
            api::PhysicalPlanState::try_from(state),
            Ok(api::PhysicalPlanState::Completed | api::PhysicalPlanState::Cancelled)
        );
        let count = usize::try_from(number(&row, "step_count")?).map_err(|_| Error::Corrupt)?;
        if count > crate::plans::MAX_STEPS {
            return Err(Error::Corrupt);
        }
        let materials = self.load_materials(
            &id,
            usize::try_from(number(&row, "material_count")?).map_err(|_| Error::Corrupt)?,
            settled(&row),
        )?;
        let mut rows = self.find_all(&STEP, (0..count).map(|index| step_id(&id, index)))?;
        let mut steps = Vec::with_capacity(count);
        for index in 0..count {
            let row = rows.remove(&step_id(&id, index)).ok_or(if terminal {
                Error::Expired
            } else {
                Error::Corrupt
            })?;
            let step = read_step(&row)?;
            match step.action.as_ref().ok_or(Error::Corrupt)? {
                api::physical_step::Action::Placement(p) => {
                    if let Some(item) = Placement::from(p).actual(&materials)? {
                        self.physical_access(context, item, working, write)?;
                    }
                    self.physical_access(
                        context,
                        parse_target(p.enclosure.as_ref())?,
                        working,
                        write,
                    )?;
                }
                api::physical_step::Action::Replacement(r) => {
                    self.replacement_access(context, r, working, write)?
                }
                api::physical_step::Action::Wiring(w) => {
                    self.wiring_access(context, w, working, write)?
                }
            }
            steps.push(step);
        }
        let plan = api::PhysicalPlan {
            id: Some(request.id.clone()),
            name: string(&row, "name")?,
            steps,
            materials,
            state,
            revision: number(&row, "revision")?,
            reserved_until_ms: optional(&row, "reserved_until")?,
        };
        if !plan.materials.is_empty() {
            self.material_access(context, &plan.materials, working, write)?;
        }
        Ok(plan)
    }
    pub(super) fn physical_state(
        &mut self,
        context: &Context,
        plan: &mut api::PhysicalPlan,
        state: api::PhysicalPlanState,
        now: u64,
    ) -> Result<()> {
        let id = plan.id.as_ref().ok_or(Error::Corrupt)?;
        let old = self.find(&PLAN, id)?.ok_or(Error::Corrupt)?;
        let mut row = old.clone();
        plan.state = state as i32;
        plan.revision = number(&self.root, "revision")?
            .checked_add(1)
            .ok_or(Error::Limit)?;
        row.insert("state".into(), int(state as u64)?);
        row.insert("revision".into(), int(plan.revision)?);
        if let Some(until) = plan.reserved_until_ms {
            row.insert("reserved_until".into(), int(until)?);
        } else {
            row.remove("reserved_until");
        }
        let finished = matches!(
            state,
            api::PhysicalPlanState::Completed | api::PhysicalPlanState::Cancelled
        ) && plan.steps.iter().all(|step| {
            matches!(
                api::PhysicalStepState::try_from(step.state),
                Ok(api::PhysicalStepState::Recorded | api::PhysicalStepState::NotPerformed)
            )
        });
        if finished {
            row.insert("at".into(), int(now)?);
            if !plan.materials.is_empty() {
                self.retire_materials(id, now)?;
            }
            let steps = self.find_all(&STEP, (0..plan.steps.len()).map(|i| step_id(id, i)))?;
            if steps.len() != plan.steps.len() {
                return Err(Error::Corrupt);
            }
            for (key, step) in &steps {
                self.settle(&STEP, key, step, now)?;
            }
        } else {
            row.remove("at");
        }
        self.save_against(&PLAN, id, row, Some(&old))?;
        self.audit(id, &context.actor, "physical-plan", plan.revision, now)?;
        Ok(())
    }
    pub(super) fn reserve_physical(
        &mut self,
        context: &Context,
        key: &api::PhysicalPlanKey,
        working: &api::WorkingContext,
        now: u64,
        until: u64,
    ) -> Result<api::PhysicalPlan> {
        if key.revision == 0 || until <= now {
            return Err(Error::Invalid);
        }
        if until - now > self.store.policy.physical_reservation_max_ms {
            return Err(Error::Invalid);
        }
        int(until)?;
        let mut plan = self.load_physical_plan(context, key, working, true)?;
        if plan.state != api::PhysicalPlanState::Draft as i32 {
            return Err(Error::Conflict);
        }
        let claims = self
            .assess_physical(context, &plan, working)
            .map_err(|failure| failure.error)?;
        for claim in &claims {
            self.acquire(claim, &key.id)?;
        }
        for (index, p) in allocation_steps(&plan) {
            let enclosure = parse_target(p.enclosure.as_ref())?;
            if p.volume.is_none() && !shared_enclosure(number(&self.asset(enclosure)?, "kind")?) {
                continue;
            }
            self.save(
                &RESERVATION,
                &step_id(&key.id, index),
                props([(records::ENCLOSURE_ID.name, text(asset_key(enclosure)))]),
            )?;
        }
        for (index, step) in plan.steps.iter_mut().enumerate() {
            step.state = api::PhysicalStepState::Reserved as i32;
            self.save_step(&key.id, index, step)?;
        }
        plan.reserved_until_ms = Some(until);
        self.physical_state(context, &mut plan, api::PhysicalPlanState::Reserved, now)?;
        Ok(plan)
    }
    pub(super) fn cancel_physical(
        &mut self,
        context: &Context,
        key: &api::PhysicalPlanKey,
        working: &api::WorkingContext,
        now: u64,
    ) -> Result<api::PhysicalPlan> {
        if key.revision == 0 {
            return Err(Error::Invalid);
        }
        let mut plan = self.load_physical_plan(context, key, working, true)?;
        if plan.state == api::PhysicalPlanState::Cancelled as i32 {
            return Ok(plan);
        }
        if plan.state == api::PhysicalPlanState::Completed as i32 {
            return Err(Error::UnsafeTransition);
        }
        let held = plan.state != api::PhysicalPlanState::Draft as i32;
        // Cancelling future intent never silently releases unresolved reserved work.
        if plan.state == api::PhysicalPlanState::Draft as i32 {
            for (index, step) in plan.steps.iter_mut().enumerate() {
                step.state = api::PhysicalStepState::NotPerformed as i32;
                self.save_step(&key.id, index, step)?;
            }
        }
        self.physical_state(context, &mut plan, api::PhysicalPlanState::Cancelled, now)?;
        if held {
            self.release_resolved_physical_locks(&plan)?;
        }
        Ok(plan)
    }
}
