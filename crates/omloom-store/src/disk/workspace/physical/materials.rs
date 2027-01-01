//! Plan-local demand and sparse real allocations, never catalogue-derived assets.
use super::*;
use crate::disk::{
    stored::{ASSET_ID, INCARNATION},
    table::{Column, Table, Type, table},
    value,
};
use records::{BASIS, PLAN_ID, PROFILE, SETTLED, VOLUME, plan_class};

const MAX_LINES: usize = 64;
const MAX_ALLOCATIONS: usize = 64;
const MAX_CLAIM_BYTES: usize = 65_536;

/// One line of demand, keyed by the plan and its place there. Its physical profile
/// is a requirement, so it belongs to no resource.
pub(super) static MATERIAL: Table = table!(
    "OmPlanMaterial",
    "material_id",
    plan_class,
    &[
        PLAN_ID,
        Column::new("name", Type::Text).required(),
        Column::new("kind", Type::Int).required(),
        Column::new("quantity", Type::Int).required(),
        // A line whose parts already left with age is told apart from a broken one.
        Column::new("specification_count", Type::Int).required(),
        Column::new("allocation_count", Type::Int).required(),
        BASIS,
    ],
    PROFILE,
    VOLUME,
    SETTLED,
);
/// One equipment requirement of a line.
pub(super) static SPECIFICATION: Table = table!(
    "OmPlanMaterialSpecification",
    "specification_id",
    plan_class,
    &[PLAN_ID, MATERIAL_ID, value::FIELD, value::EQUIPMENT],
    SETTLED,
);
/// The real thing that stands for one required unit.
pub(super) static ALLOCATION: Table = table!(
    "OmPlanMaterialAllocation",
    "allocation_id",
    plan_class,
    &[
        PLAN_ID,
        MATERIAL_ID,
        Column::new("unit", Type::Int).required(),
        ASSET_ID,
        INCARNATION,
        BASIS.required(),
    ],
    SETTLED,
);
const MATERIAL_ID: Column = Column::new("material_id", Type::Text).required();
/// The records of a plan's demand with how many of each one plan may have.
static DEMAND: [(&Table, usize); 3] = [
    (&MATERIAL, MAX_LINES),
    (
        &SPECIFICATION,
        MAX_LINES * omloom_contracts::equipment::FIELDS.len(),
    ),
    (&ALLOCATION, MAX_ALLOCATIONS),
];

pub(super) fn material_id(plan: &str, line: u32) -> String {
    format!("{plan}/{line}")
}
pub(super) fn specification_id(material: &str, field: &str) -> String {
    format!("{material}/{field}")
}
pub(super) fn allocation_id(material: &str, unit: u32) -> String {
    format!("{material}/{unit}")
}

/// Checked demand, ready to be stored under the plan it belongs to.
pub(super) struct Prepared {
    lines: Vec<PreparedLine>,
}
struct PreparedLine {
    row: Properties,
    specifications: Vec<(String, Properties)>,
    allocations: Vec<(u32, Properties)>,
}
fn label(value: &str, limit: usize) -> Result<()> {
    if value.trim().is_empty() || value.len() > limit || value.chars().any(char::is_control) {
        return Err(Error::Invalid);
    }
    Ok(())
}
fn material_kind(raw: i32) -> Result<wire::AssetKind> {
    let kind = wire::AssetKind::try_from(raw).map_err(|_| Error::Invalid)?;
    if !matches!(
        kind,
        wire::AssetKind::Device
            | wire::AssetKind::PhysicalComponent
            | wire::AssetKind::Rack
            | wire::AssetKind::Cable
    ) {
        return Err(Error::Invalid);
    }
    Ok(kind)
}
pub(super) fn normalize(plan: &mut api::PhysicalPlan) -> Result<()> {
    if plan.materials.len() > MAX_LINES {
        return Err(Error::Limit);
    }
    let mut allocations = 0;
    for material in &plan.materials {
        if material.allocations.len() > MAX_ALLOCATIONS - allocations {
            return Err(Error::Limit);
        }
        allocations += material.allocations.len();
    }
    for material in &mut plan.materials {
        if material.specifications.len() > omloom_contracts::equipment::FIELDS.len()
            || material.allocations.len() > MAX_ALLOCATIONS
        {
            return Err(Error::Limit);
        }
        for field in &mut material.specifications {
            if let Some(wire::field::Value::Equipment(value)) = &mut field.value {
                omloom_contracts::equipment::canonicalize(value).map_err(|_| Error::Invalid)?;
            }
        }
        material
            .specifications
            .sort_unstable_by(|a, b| a.name.cmp(&b.name));
        material.allocations.sort_unstable_by_key(|a| a.unit);
    }
    Ok(())
}
impl Tx<'_> {
    pub(super) fn material_access(
        &self,
        context: &Context,
        materials: &[api::PhysicalMaterial],
        working: &api::WorkingContext,
        write: bool,
    ) -> Result<()> {
        if materials.len() > MAX_LINES {
            return Err(Error::Limit);
        }
        let mut count = 0;
        let mut references = BTreeMap::new();
        for material in materials {
            label(&material.name, 160)?;
            if material.quantity == 0 {
                return Err(Error::Invalid);
            }
            if material.allocations.len() > MAX_ALLOCATIONS - count {
                return Err(Error::Limit);
            }
            count += material.allocations.len();
            let kind = material_kind(material.kind)?;
            let mut units = BTreeSet::new();
            for allocation in &material.allocations {
                if allocation.unit >= material.quantity || !units.insert(allocation.unit) {
                    return Err(Error::Invalid);
                }
                label(&allocation.basis, 512)?;
                let target = parse_target(allocation.item.as_ref())?;
                if references.insert(target, kind).is_some() {
                    return Err(Error::Invalid);
                }
            }
        }
        let selection = self.selection(context, working, write)?;
        if !references.is_empty() {
            let keys = references.keys().map(|r| text(asset_key(*r))).collect();
            let metadata=self.query("UNWIND $keys AS key MATCH (n:OmAsset {asset_id:key}) RETURN {asset_id:n.asset_id,incarnation:n.incarnation,kind:n.kind,adoption:n.adoption} AS p LIMIT 64",params([("keys",Value::Array(keys))]))?;
            let by_target = metadata
                .into_iter()
                .map(|row| Ok((stored::resource(&row)?, row)))
                .collect::<Result<BTreeMap<_, _>>>()?;
            for (target, expected) in references {
                selection.contains(target, self)?;
                if Self::physical_metadata_access(
                    context,
                    target,
                    by_target.get(&target).ok_or(Error::Conflict)?,
                    write,
                )? != expected
                {
                    return Err(Error::Invalid);
                }
            }
        }
        Ok(())
    }
    pub(super) fn receive_material(
        &mut self,
        context: &Context,
        receipt: api::PhysicalMaterialReceipt,
        working: &api::WorkingContext,
        now: u64,
    ) -> Result<api::PhysicalPlan> {
        let key = receipt.plan.ok_or(Error::Invalid)?;
        if key.revision == 0 {
            return Err(Error::Invalid);
        }
        let mut plan = self.load_physical_plan(context, &key, working, true)?;
        if !matches!(
            api::PhysicalPlanState::try_from(plan.state),
            Ok(api::PhysicalPlanState::Draft
                | api::PhysicalPlanState::Reserved
                | api::PhysicalPlanState::Partial)
        ) {
            return Err(Error::UnsafeTransition);
        }
        let value = receipt.allocation.ok_or(Error::Invalid)?;
        let incoming = parse_target(value.item.as_ref())?;
        let allocation_count: usize = plan.materials.iter().map(|m| m.allocations.len()).sum();
        let material = plan
            .materials
            .get_mut(receipt.material as usize)
            .ok_or(Error::Invalid)?;
        let previous = if let Some(allocation) = material
            .allocations
            .iter_mut()
            .find(|a| a.unit == value.unit)
        {
            if *allocation == value {
                return Ok(plan);
            }
            Some(core::mem::replace(allocation, value))
        } else {
            if allocation_count >= MAX_ALLOCATIONS {
                return Err(Error::Limit);
            }
            material.allocations.push(value);
            None
        };
        if let Some(previous) = &previous
            && parse_target(previous.item.as_ref())? != incoming
        {
            let item = previous.item.as_ref();
            let old = parse_target(item)?;
            for step in &plan.steps {
                let used = match step.action.as_ref().ok_or(Error::Corrupt)? {
                    api::physical_step::Action::Placement(p) => {
                        p.item.as_ref() == item
                            || p.material.as_ref().is_some_and(|u| {
                                u.material == receipt.material && u.unit == previous.unit
                            })
                    }
                    api::physical_step::Action::Replacement(r) => {
                        r.previous.as_ref() == item || r.replacement.as_ref() == item
                    }
                    api::physical_step::Action::Wiring(w) => wiring::targets(w)?.contains(&old),
                };
                if used {
                    return Err(Error::UnsafeTransition);
                }
            }
        }
        normalize(&mut plan)?;
        let prepared = self.prepare_materials(context, &plan, working, true)?;
        if plan.state != api::PhysicalPlanState::Draft as i32 {
            self.lock_physical_part(incoming, &key.id)?;
            if let Some(previous) = previous
                && parse_target(previous.item.as_ref())? != incoming
            {
                let old = Hold::Part(parse_target(previous.item.as_ref())?);
                if self.holder(&old)?.ok_or(Error::Corrupt)? != key.id {
                    return Err(Error::Conflict);
                }
                self.release(&old, &key.id)?;
            }
        }
        self.save_materials(&key.id, prepared, plan.materials.len())?;
        let state = api::PhysicalPlanState::try_from(plan.state).map_err(|_| Error::Corrupt)?;
        self.physical_state(context, &mut plan, state, now)?;
        Ok(plan)
    }
    pub(super) fn prepare_materials(
        &self,
        context: &Context,
        plan: &api::PhysicalPlan,
        working: &api::WorkingContext,
        write: bool,
    ) -> Result<Prepared> {
        if plan.materials.len() > MAX_LINES {
            return Err(Error::Limit);
        }
        if plan.materials.is_empty() {
            return Ok(Prepared { lines: Vec::new() });
        }
        let mut claims = 0;
        for material in &plan.materials {
            let kind = material_kind(material.kind)?;
            if material.specifications.len() > omloom_contracts::equipment::FIELDS.len() {
                return Err(Error::Limit);
            }
            let mut fields = BTreeSet::new();
            for field in &material.specifications {
                if !matches!(
                    kind,
                    wire::AssetKind::Device | wire::AssetKind::PhysicalComponent
                ) || !fields.insert(&field.name)
                {
                    return Err(Error::Invalid);
                }
                let Some(wire::field::Value::Equipment(value)) = &field.value else {
                    return Err(Error::Invalid);
                };
                omloom_contracts::equipment::validate_field(&field.name, value)
                    .map_err(|_| Error::Invalid)?;
                let size = field.encoded_len();
                if size > MAX_CLAIM_BYTES - claims {
                    return Err(Error::Limit);
                }
                claims += size;
            }
            if let Some(profile) = &material.physical {
                if profile.target.is_some()
                    || profile.occupancy_coverage.is_some()
                    || profile.power_sources_complete
                {
                    return Err(Error::Invalid);
                }
                definition_kind(kind, profile)?;
                let size = profile.encoded_len();
                if size > MAX_CLAIM_BYTES - claims {
                    return Err(Error::Limit);
                }
                claims += size;
            }
        }
        self.material_access(context, &plan.materials, working, write)?;
        let mut lines = Vec::with_capacity(plan.materials.len());
        for material in &plan.materials {
            let mut row = material
                .physical
                .as_deref()
                .map(definition_facts)
                .transpose()?
                .unwrap_or_default();
            row.extend(props([
                ("name", text(&material.name)),
                ("quantity", int(u64::from(material.quantity))?),
                (
                    "kind",
                    int(u64::try_from(material.kind).map_err(|_| Error::Invalid)?)?,
                ),
                (
                    "specification_count",
                    int(material.specifications.len() as u64)?,
                ),
                ("allocation_count", int(material.allocations.len() as u64)?),
            ]));
            let specifications = material
                .specifications
                .iter()
                .map(|field| Ok((field.name.clone(), value::properties(field)?)))
                .collect::<Result<_>>()?;
            let allocations = material
                .allocations
                .iter()
                .map(|allocation| {
                    let mut row = stored::resource_props(parse_target(allocation.item.as_ref())?);
                    row.extend(props([
                        ("unit", int(u64::from(allocation.unit))?),
                        ("basis", text(&allocation.basis)),
                    ]));
                    Ok((allocation.unit, row))
                })
                .collect::<Result<_>>()?;
            lines.push(PreparedLine {
                row,
                specifications,
                allocations,
            });
        }
        Ok(Prepared { lines })
    }

    /// The stored demand of a plan: lines, specifications and allocations.
    fn demand(&self, plan: &str) -> Result<[Vec<Properties>; 3]> {
        let mut demand = [const { Vec::new() }; 3];
        for (rows, (table, limit)) in demand.iter_mut().zip(DEMAND) {
            *rows = self.find_by(table, &PLAN_ID, plan)?;
            if rows.len() > limit {
                return Err(Error::Corrupt);
            }
        }
        Ok(demand)
    }
    pub(super) fn save_materials(
        &mut self,
        plan: &str,
        prepared: Prepared,
        previous_count: usize,
    ) -> Result<()> {
        if prepared.lines.is_empty() && previous_count == 0 {
            return Ok(());
        }
        let mut next = [const { Vec::new() }; 3];
        for (line, prepared) in (0..).zip(prepared.lines) {
            let material = material_id(plan, line);
            for (field, mut row) in prepared.specifications {
                row.insert(MATERIAL_ID.name.into(), text(&material));
                next[1].push((specification_id(&material, &field), row));
            }
            for (unit, mut row) in prepared.allocations {
                row.insert(MATERIAL_ID.name.into(), text(&material));
                next[2].push((allocation_id(&material, unit), row));
            }
            next[0].push((material, prepared.row));
        }
        let stored = if previous_count == 0 {
            [const { Vec::new() }; 3]
        } else {
            self.demand(plan)?
        };
        for (((table, _), next), stored) in DEMAND.into_iter().zip(next).zip(stored) {
            let mut stored = stored
                .into_iter()
                .map(|row| Ok((string(&row, table.key)?, row)))
                .collect::<Result<BTreeMap<_, _>>>()?;
            for (key, mut row) in next {
                row.insert(PLAN_ID.name.into(), text(plan));
                self.save_against(table, &key, row, stored.remove(&key).as_ref())?;
            }
            for (key, row) in stored {
                self.remove_against(table, &key, &row)?;
            }
        }
        Ok(())
    }
    pub(super) fn load_materials(
        &self,
        plan: &str,
        count: usize,
        retired: bool,
    ) -> Result<Vec<api::PhysicalMaterial>> {
        if count > MAX_LINES {
            return Err(Error::Corrupt);
        }
        if count == 0 {
            return Ok(Vec::new());
        }
        let missing = || {
            if retired {
                Error::Expired
            } else {
                Error::Corrupt
            }
        };
        let [lines, specifications, allocations] = self.demand(plan)?;
        if lines.len() != count {
            return Err(missing());
        }
        let by_key = lines
            .iter()
            .map(|row| Ok((string(row, MATERIAL.key)?, row)))
            .collect::<Result<BTreeMap<_, _>>>()?;
        let mut fields = BTreeMap::<String, Vec<wire::Field>>::new();
        for row in &specifications {
            let field = value::read(row)?;
            if !matches!(field.value, Some(wire::field::Value::Equipment(_))) {
                return Err(Error::Corrupt);
            }
            fields
                .entry(string(row, MATERIAL_ID.name)?)
                .or_default()
                .push(field);
        }
        let mut units = BTreeMap::<String, Vec<api::PhysicalMaterialAllocation>>::new();
        for row in &allocations {
            units
                .entry(string(row, MATERIAL_ID.name)?)
                .or_default()
                .push(api::PhysicalMaterialAllocation {
                    unit: u32::try_from(number(row, "unit")?).map_err(|_| Error::Corrupt)?,
                    item: Some(target_wire(stored::resource(row)?)),
                    basis: string(row, "basis")?,
                });
        }
        let mut result = Vec::with_capacity(count);
        for line in (0..).take(count) {
            let key = material_id(plan, line);
            let row = by_key.get(&key).ok_or_else(missing)?;
            let mut material = api::PhysicalMaterial {
                name: string(row, "name")?,
                quantity: u32::try_from(number(row, "quantity")?).map_err(|_| Error::Corrupt)?,
                kind: i32::try_from(number(row, "kind")?).map_err(|_| Error::Corrupt)?,
                physical: if row.contains_key("basis") {
                    Some(Box::new(definition_facts_read(row)?))
                } else {
                    None
                },
                specifications: fields.remove(&key).unwrap_or_default(),
                allocations: units.remove(&key).unwrap_or_default(),
            };
            material
                .specifications
                .sort_unstable_by(|a, b| a.name.cmp(&b.name));
            material.allocations.sort_unstable_by_key(|a| a.unit);
            if material.specifications.len() as u64 != number(row, "specification_count")?
                || material.allocations.len() as u64 != number(row, "allocation_count")?
            {
                return Err(missing());
            }
            result.push(material);
        }
        Ok(result)
    }
    pub(super) fn retire_materials(&mut self, plan: &str, now: u64) -> Result<()> {
        let demand = self.demand(plan)?;
        for ((table, _), rows) in DEMAND.into_iter().zip(demand) {
            for old in rows {
                self.settle(table, &string(&old, table.key)?, &old, now)?;
            }
        }
        Ok(())
    }
}
