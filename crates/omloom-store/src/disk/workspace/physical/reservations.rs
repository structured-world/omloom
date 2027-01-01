use super::*;
use crate::disk::table::{Column, Table, Type, table};

/// The plan a held thing waits for. It is released when that work settles.
const HOLDER: &[Column] = &[Column::new("plan_id", Type::Text).required()];

/// A part no other plan may move, connect or take out.
pub(super) static PART_HOLD: Table =
    table!("OmPartHold", "asset_id", |_| Ok(Class::Pending), HOLDER);
/// A position no other plan may fill.
pub(super) static POSITION_HOLD: Table =
    table!("OmPositionHold", "asset_id", |_| Ok(Class::Pending), HOLDER);
/// A cable end no other plan may attach.
pub(super) static CABLE_END_HOLD: Table =
    table!("OmCableEndHold", "end_id", |_| Ok(Class::Pending), HOLDER);

/// What a reserved plan keeps to itself until the work is settled.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::disk) enum Hold {
    Part(AssetRef),
    Position(AssetRef),
    /// The identity of a cable end.
    CableEnd(String),
}
impl Hold {
    fn record(&self) -> (&'static Table, String) {
        match self {
            Self::Part(item) => (&PART_HOLD, asset_key(*item)),
            Self::Position(position) => (&POSITION_HOLD, asset_key(*position)),
            Self::CableEnd(end) => (&CABLE_END_HOLD, end.clone()),
        }
    }
}

impl Tx<'_> {
    /// The plan that holds this, if any does.
    pub(super) fn holder(&self, hold: &Hold) -> Result<Option<String>> {
        let (table, key) = hold.record();
        self.find(table, &key)?
            .map(|row| string(&row, "plan_id"))
            .transpose()
    }
    /// Whether another plan holds this. Without a plan every hold is another's.
    pub(super) fn is_held_elsewhere(&self, hold: &Hold, plan: Option<&str>) -> Result<bool> {
        let holder = self.holder(hold)?;
        Ok(holder.is_some() && holder.as_deref() != plan)
    }
    pub(in crate::disk) fn require_not_held(&self, hold: &Hold, plan: Option<&str>) -> Result<()> {
        if self.is_held_elsewhere(hold, plan)? {
            return Err(Error::Conflict);
        }
        Ok(())
    }
    pub(super) fn acquire(&mut self, hold: &Hold, plan: &str) -> Result<()> {
        let (table, key) = hold.record();
        self.save(table, &key, props([("plan_id", text(plan))]))?;
        Ok(())
    }
    pub(super) fn release(&mut self, hold: &Hold, plan: &str) -> Result<()> {
        if self.holder(hold)?.as_deref() == Some(plan) {
            let (table, key) = hold.record();
            self.remove(table, &key)?;
        }
        Ok(())
    }
    pub(super) fn lock_physical_part(&mut self, item: AssetRef, plan: &str) -> Result<()> {
        self.require_no_pending_operations(item)?;
        let hold = Hold::Part(item);
        self.require_not_held(&hold, Some(plan))?;
        self.acquire(&hold, plan)
    }
    pub(super) fn release_resolved_physical_locks(
        &mut self,
        plan: &api::PhysicalPlan,
    ) -> Result<()> {
        let owner = plan.id.as_deref().ok_or(Error::Corrupt)?;
        let mut resolved = BTreeSet::new();
        let mut pending = BTreeSet::new();
        for step in &plan.steps {
            let terminal = matches!(
                api::PhysicalStepState::try_from(step.state),
                Ok(api::PhysicalStepState::Recorded | api::PhysicalStepState::NotPerformed)
            );
            let holds = if terminal {
                &mut resolved
            } else {
                &mut pending
            };
            match step.action.as_ref().ok_or(Error::Corrupt)? {
                api::physical_step::Action::Placement(p) => {
                    holds.extend(Placement::from(p).actual(&plan.materials)?.map(Hold::Part));
                }
                api::physical_step::Action::Replacement(r) => {
                    for item in [r.previous.as_ref(), r.replacement.as_ref()]
                        .into_iter()
                        .flatten()
                    {
                        holds.insert(Hold::Part(parse_target(Some(item))?));
                    }
                    for item in [r.position.as_ref(), r.source_position.as_ref()]
                        .into_iter()
                        .flatten()
                    {
                        holds.insert(Hold::Position(parse_target(Some(item))?));
                    }
                }
                api::physical_step::Action::Wiring(w) => {
                    holds.insert(Hold::CableEnd(cables::end_id(
                        parse_target(w.cable.as_ref())?,
                        &w.end_key,
                    )?));
                    holds.extend(wiring::targets(w)?.into_iter().map(Hold::Part));
                }
            }
        }
        // Keep unused BOM units for accepted future work, never after its cancellation.
        let future_work = plan.steps.iter().any(|s| {
            !matches!(
                api::PhysicalStepState::try_from(s.state),
                Ok(api::PhysicalStepState::Recorded | api::PhysicalStepState::NotPerformed)
            )
        }) && matches!(
            api::PhysicalPlanState::try_from(plan.state),
            Ok(api::PhysicalPlanState::Reserved | api::PhysicalPlanState::Partial)
        );
        for allocation in plan.materials.iter().flat_map(|m| &m.allocations) {
            let hold = Hold::Part(parse_target(allocation.item.as_ref())?);
            if future_work && !resolved.contains(&hold) {
                pending.insert(hold);
            } else {
                resolved.insert(hold);
            }
        }
        for hold in resolved.difference(&pending) {
            self.release(hold, owner)?;
        }
        Ok(())
    }
}
