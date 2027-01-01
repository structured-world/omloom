//! InstalledIn owns current placement. Only independently reported geometry is stored beside it.
use super::*;
use materials::{
    ALLOCATION, MATERIAL, SPECIFICATION, allocation_id, material_id, specification_id,
};
use records::ENCLOSURE_ID;

pub(super) struct PhysicalUse {
    pub definition: api::PhysicalDefinition,
    pub volumes: Vec<crate::physical::Region>,
    pub conditional_removals: Vec<(usize, Option<crate::physical::Region>)>,
    pub items: BTreeSet<AssetRef>,
    pub future_loads: Vec<[Option<u64>; 3]>,
    pub inspected: usize,
}
impl Tx<'_> {
    pub(in crate::disk) fn require_no_physical_reservations(&self, target: AssetRef) -> Result<()> {
        for hold in [Hold::Part(target), Hold::Position(target)] {
            self.require_not_held(&hold, None)?;
        }
        if !self.reservations_in(target, 1)?.is_empty() || self.is_intended_port(target)? {
            return Err(Error::Conflict);
        }
        Ok(())
    }
    /// The steps that hold space in an enclosure.
    fn reservations_in(&self, enclosure: AssetRef, limit: usize) -> Result<Vec<String>> {
        self.query(
            &format!(
                "MATCH (n:{} {{{}:$enclosure}}) RETURN {{step_id:n.step_id}} AS p LIMIT $limit",
                RESERVATION.label, ENCLOSURE_ID.name
            ),
            params([
                ("enclosure", text(asset_key(enclosure))),
                ("limit", int(limit as u64)?),
            ]),
        )?
        .iter()
        .map(|row| string(row, RESERVATION.key))
        .collect()
    }
    pub(in crate::disk) fn remove_physical_pose(&mut self, binding: &str) -> Result<()> {
        self.remove(&POSE, binding)
    }
    pub(in crate::disk) fn clear_position_empty_report(&mut self, target: AssetRef) -> Result<()> {
        match self.structural_position(target)? {
            Some(row) if row.contains_key("reported_empty") => self.report_position(&row, false),
            _ => Ok(()),
        }
    }
    pub(super) fn physical_use(
        &self,
        enclosure: AssetRef,
        plan: &api::PhysicalPlan,
        ancestors: &[u64; crate::plans::MAX_STEPS],
        remaining: usize,
        geometry: bool,
    ) -> Result<PhysicalUse> {
        debug_assert!(remaining <= 2048);
        let definition = self
            .physical_definition(enclosure)?
            .ok_or(Error::Incomplete)?;
        let current = self.links_at(
            enclosure,
            true,
            wire::RelationKind::InstalledIn,
            u64::try_from(remaining + 1).map_err(|_| Error::Limit)?,
        )?;
        if current.len() > remaining {
            return Err(Error::Limit);
        }
        let pending = self.reservations_in(enclosure, remaining - current.len() + 1)?;
        let inspected = current.len() + pending.len();
        if inspected > remaining {
            return Err(Error::Limit);
        }
        let mut removed = BTreeMap::new();
        for (index, step) in plan.steps.iter().enumerate() {
            if let Some(api::physical_step::Action::Replacement(r)) = &step.action
                && let Some(binding) = r.previous_binding.as_deref()
                && removed.insert(binding, index).is_some()
            {
                return Err(Error::Invalid);
            }
        }
        let mut bindings = Vec::with_capacity(current.len());
        for link in current {
            let id = link.id.to_string();
            let removal = removed.get(id.as_str()).copied();
            if let Some(removal) = removal {
                let mut always_before = true;
                for (index, p) in allocation_steps(plan) {
                    if parse_target(p.enclosure.as_ref())? == enclosure
                        && index != removal
                        && ancestors[index] & (1u64 << removal) == 0
                    {
                        always_before = false;
                        break;
                    }
                }
                if always_before {
                    continue;
                }
            }
            bindings.push((id, link.from, removal));
        }
        let poses = if geometry {
            self.find_all(&POSE, bindings.iter().map(|(id, _, _)| id.clone()))?
        } else {
            BTreeMap::new()
        };
        let steps = self.find_all(&STEP, pending.iter().cloned())?;
        let geometric_capacity = if geometry {
            bindings.len() + pending.len()
        } else {
            0
        };
        let mut output = PhysicalUse {
            definition,
            volumes: Vec::with_capacity(geometric_capacity),
            conditional_removals: Vec::with_capacity(removed.len().min(bindings.len())),
            items: BTreeSet::new(),
            future_loads: Vec::new(),
            inspected,
        };
        let mut bodies = Vec::with_capacity(geometric_capacity);
        let mut removals = Vec::with_capacity(geometric_capacity);
        for (id, item, removal) in bindings {
            output.items.insert(item);
            if !geometry {
                if let Some(removal) = removal {
                    output.conditional_removals.push((removal, None));
                }
                continue;
            }
            let Some(pose) = poses.get(&id) else {
                if let Some(removal) = removal {
                    output.conditional_removals.push((removal, None));
                    continue;
                }
                return Err(Error::Incomplete);
            };
            bodies.push((item, volume(&read_volume(pose)?.ok_or(Error::Corrupt)?)?));
            removals.push(removal);
        }
        let needed = [
            output.definition.max_mass_g.is_some(),
            output.definition.capacity_mw.is_some(),
            output.definition.cooling_capacity_mw.is_some(),
        ];
        let mut future = Vec::new();
        for reservation in &pending {
            let row = steps.get(reservation).ok_or(Error::Corrupt)?;
            let step = read_step(row)?;
            if step.state != api::PhysicalStepState::Reserved as i32 {
                return Err(Error::Corrupt);
            }
            let placement = step_allocation(&step).ok_or(Error::Corrupt)?;
            if parse_target(placement.enclosure.as_ref())? != enclosure {
                return Err(Error::Corrupt);
            }
            if let Some(unit) = placement.material {
                if placement.item.is_some() {
                    return Err(Error::Corrupt);
                }
                future.push((
                    material_id(&string(row, records::PLAN_ID.name)?, unit.material),
                    unit.unit,
                    volume(placement.volume.as_ref().ok_or(Error::Corrupt)?)?,
                ));
                continue;
            }
            let item = parse_target(placement.item.as_ref())?;
            output.items.insert(item);
            if !geometry {
                continue;
            }
            // A capacity-only reservation cannot certify geometric availability.
            let body = placement.volume.as_ref().ok_or(Error::Incomplete)?;
            bodies.push((item, volume(body)?));
            removals.push(None);
        }
        if !future.is_empty() {
            let weight_of = |key: &str| specification_id(key, "weight");
            let profiles =
                self.find_all(&MATERIAL, future.iter().map(|(key, _, _)| key.clone()))?;
            let allocations = self.find_all(
                &ALLOCATION,
                future
                    .iter()
                    .map(|(key, unit, _)| allocation_id(key, *unit)),
            )?;
            let weights = if needed[0] {
                self.find_all(
                    &SPECIFICATION,
                    future.iter().map(|(key, _, _)| weight_of(key)),
                )?
            } else {
                BTreeMap::new()
            };
            for (key, unit, body) in future {
                let profile = profiles.get(&key).ok_or(Error::Corrupt)?;
                if u64::from(unit) >= number(profile, "quantity")? {
                    return Err(Error::Corrupt);
                }
                if geometry {
                    output
                        .volumes
                        .push(clearance::region(body, clearance::read(profile)?.as_ref())?);
                }
                if let Some(allocation) = allocations.get(&allocation_id(&key, unit)) {
                    let item = stored::resource(allocation)?;
                    output.items.insert(item);
                    if geometry {
                        bodies.push((item, body));
                        removals.push(None);
                    }
                    continue;
                }
                if needed.iter().any(|v| *v) {
                    let weight = weights.get(&weight_of(&key)).map(value::read).transpose()?;
                    output.future_loads.push(equipment::item_loads(
                        Some(profile),
                        weight.as_ref(),
                        needed,
                    )?);
                }
            }
        }
        if !geometry {
            return Ok(output);
        }
        for (region, removal) in self
            .current_regions(&bodies, &output.items)?
            .into_iter()
            .zip(removals)
        {
            if let Some(removal) = removal {
                output.conditional_removals.push((removal, Some(region)));
            } else {
                output.volumes.push(region);
            }
        }
        Ok(output)
    }
    /// Tells whether anything new was said about where the thing stands.
    pub(super) fn store_physical_pose(
        &mut self,
        binding: &wire::Relation,
        value: &api::PhysicalVolume,
        actor: &str,
    ) -> Result<bool> {
        let mut row = props([("actor", text(actor))]);
        write_volume(&mut row, value)?;
        let prior = self.find(&POSE, &binding.relation_id)?;
        if let Some(prior) = &prior
            && row.iter().all(|(key, value)| prior.get(key) == Some(value))
        {
            return Ok(false);
        }
        row.insert(
            "revision".into(),
            int(number(&self.root, "revision")?
                .checked_add(1)
                .ok_or(Error::Limit)?)?,
        );
        self.save_against(&POSE, &binding.relation_id, row, prior.as_ref())
    }
    /// Where a page of occupants continues. The cursor names the last occupant shown,
    /// because the reader may be denied the relation the page is ordered by.
    fn occupant_binding(
        &self,
        context: &Context,
        enclosure: AssetRef,
        occupant: &str,
    ) -> Result<String> {
        let row = self
            .resource(occupant.parse().map_err(|_| Error::Invalid)?)?
            .ok_or(Error::Expired)?;
        let occupant = stored::resource(&row)?;
        let kind = i32::try_from(number(&row, "kind")?).map_err(|_| Error::Corrupt)?;
        if !context.readable(occupant, kind) || !context.field(occupant, kind, "physical", false) {
            return Err(Error::Expired);
        }
        let binding = self
            .link_between(occupant, enclosure, wire::RelationKind::InstalledIn)?
            .ok_or(Error::Expired)?;
        Ok(binding.id.to_string())
    }
    pub(super) fn read_physical_current(
        &self,
        context: &Context,
        enclosure: AssetRef,
        working: &api::WorkingContext,
        after: Option<&str>,
        view: &mut api::PhysicalView,
    ) -> Result<()> {
        // The caller already admits this explicit enclosure through physical_access,
        // including direct-child scope checks; occupants remain independently filtered below.
        let fingerprint =
            assets::detail_page_fingerprint(context, working, enclosure, "physical-occupants");
        let after = match after {
            Some(cursor) => {
                let occupant = assets::page_position(
                    cursor,
                    view.revision,
                    &fingerprint,
                    context.authority_revision,
                )?;
                self.occupant_binding(context, enclosure, occupant)?
            }
            None => String::new(),
        };
        let mut values = HashMap::new();
        let visible = assets::visible_clause_for(context, Some("physical"), &mut values, "a");
        let occupants = format!(
            "a.adoption={} AND {visible}",
            wire::Adoption::Adopted as i32
        );
        let mut rows = self.adjacent(
            enclosure,
            &[wire::RelationKind::InstalledIn],
            [None, Some(occupants)],
            "properties(a)",
            &values,
            (&after, 26),
        )?;
        if rows.len() > 25 {
            rows.truncate(25);
            view.next = rows.last().map(|(last, _)| {
                format!(
                    "{}:{fingerprint}:{}:{}",
                    view.revision, context.authority_revision, last.from.asset
                )
            });
        }
        let poses = self.find_all(&POSE, rows.iter().map(|(link, _)| link.id.to_string()))?;
        let enclosure_kind =
            i32::try_from(number(&self.asset(enclosure)?, "kind")?).map_err(|_| Error::Corrupt)?;
        for (link, item) in rows {
            let target = link.from;
            let kind = i32::try_from(number(&item, "kind")?).map_err(|_| Error::Corrupt)?;
            let pose = poses.get(&link.id.to_string());
            let fields = if context.field(target, kind, "name", false) {
                item.get("name")
                    .and_then(Value::as_str)
                    .map(|value| wire::Field {
                        name: "name".into(),
                        value: Some(field::Value::Text(value.into())),
                    })
                    .into_iter()
                    .collect()
            } else {
                Vec::new()
            };
            view.items.push(api::Item {
                target: Some(target_wire(target)),
                kind,
                revision: number(&item, "revision")?,
                fields,
            });
            let binding = if context.field(target, kind, "relations", false)
                && context.field(enclosure, enclosure_kind, "relations", false)
            {
                Some(link.wire())
            } else {
                None
            };
            view.occupancy.push(api::PhysicalOccupancy {
                placement: Some(api::PhysicalPlacement {
                    material: None,
                    item: Some(target_wire(target)),
                    enclosure: Some(target_wire(enclosure)),
                    volume: pose.map(read_volume).transpose()?.flatten(),
                }),
                reported_by: link.actor,
                revision: if binding.is_some() { link.revision } else { 0 },
                binding,
                pose_revision: pose.map(|row| number(row, "revision")).transpose()?,
                pose_reported_by: pose.map(|row| string(row, "actor")).transpose()?,
            });
        }
        Ok(())
    }
}
