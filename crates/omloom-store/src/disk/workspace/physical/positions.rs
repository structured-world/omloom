use super::*;
use crate::disk::{
    stored::INCARNATION,
    table::{Column, Table, Type, table},
};

/// What an enclosure says about one of its positions. The position itself is a resource.
pub(in crate::disk) static POSITION: Table = table!(
    "OmStructuralPosition",
    "asset_id",
    |_| Ok(Class::Inventory),
    &[
        INCARNATION,
        OWNER,
        PLACE,
        // The class of part it takes.
        Column::new("component_kind", Type::Int).required(),
        Column::new("revision", Type::Int).required(),
        // Somebody looked and found nothing there. Absent means nobody said so.
        Column::new("reported_empty", Type::Flag),
    ],
);
/// The exact enclosure.
const OWNER: Column = Column::new("owner", Type::Text).required().indexed();
/// The enclosure and the structural key in it, which together name one position.
const PLACE: Column = Column::new("place", Type::Text).required().indexed();

fn place(owner: AssetRef, structural: &str) -> Result<String> {
    if structural.is_empty()
        || structural.len() > 128
        || !structural
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_./:-".contains(&b))
    {
        return Err(Error::Invalid);
    }
    Ok(format!("{}/{structural}", network::identity(owner)))
}
fn position(row: &Properties, owner: AssetRef) -> Result<api::PhysicalPosition> {
    let kind = i32::try_from(number(row, "component_kind")?).map_err(|_| Error::Corrupt)?;
    api::PhysicalComponentKind::try_from(kind).map_err(|_| Error::Corrupt)?;
    Ok(api::PhysicalPosition {
        target: Some(target_wire(stored::resource(row)?)),
        owner: Some(target_wire(owner)),
        structural_key: string(row, PLACE.name)?
            .strip_prefix(&network::identity(owner))
            .and_then(|rest| rest.strip_prefix('/'))
            .ok_or(Error::Corrupt)?
            .into(),
        component_kind: kind,
        revision: number(row, "revision")?,
    })
}
impl Tx<'_> {
    pub(super) fn structural_position(&self, target: AssetRef) -> Result<Option<Properties>> {
        let Some(row) = self.find(&POSITION, &asset_key(target))? else {
            return Ok(None);
        };
        Ok((stored::resource(&row)? == target).then_some(row))
    }
    /// Records whether somebody found the position empty.
    pub(super) fn report_position(&mut self, old: &Properties, empty: bool) -> Result<()> {
        let mut row = old.clone();
        if empty {
            row.insert("reported_empty".into(), Value::Bool(true));
        } else {
            row.remove("reported_empty");
        }
        row.insert(
            "revision".into(),
            int(number(&self.root, "revision")?
                .checked_add(1)
                .ok_or(Error::Limit)?)?,
        );
        self.save_against(&POSITION, &string(old, "asset_id")?, row, Some(old))?;
        Ok(())
    }
    /// The enclosure of a position, as it was declared with it.
    pub(in crate::disk) fn position_owner(&self, target: AssetRef) -> Result<Option<AssetRef>> {
        self.structural_position(target)?
            .map(|row| network::groups::reference(&string(&row, OWNER.name)?))
            .transpose()
    }
    pub(super) fn save_physical_position(
        &mut self,
        context: &Context,
        value: api::PhysicalPositionEdit,
        working: &api::WorkingContext,
        now: u64,
    ) -> Result<api::PhysicalPosition> {
        let owner = parse_target(value.owner.as_ref())?;
        self.physical_access(context, owner, working, true)?;
        api::PhysicalComponentKind::try_from(value.component_kind).map_err(|_| Error::Invalid)?;
        let place = place(owner, &value.structural_key)?;
        let mut stored = self.find_by(&POSITION, &PLACE, &place)?;
        if stored.len() > 1 {
            return Err(Error::Corrupt);
        }
        let prior = stored.pop();
        let existing = prior.as_ref().map(stored::resource).transpose()?;
        if prior
            .as_ref()
            .map(|row| number(row, "revision"))
            .transpose()?
            != value.expected
        {
            return Err(Error::Conflict);
        }
        if let Some(target) = existing {
            self.physical_access(context, target, working, true)?;
            if let Some(prior) = &prior {
                let root = self.asset(target)?;
                if root.get("name").and_then(Value::as_str) == Some(value.name.as_str())
                    && number(prior, "component_kind")? == value.component_kind as u64
                {
                    return position(prior, owner);
                }
            }
        }
        let parent = self.creation_parent(
            context,
            working,
            Some(&target_wire(owner)),
            wire::AssetKind::PhysicalPosition,
        )?;
        let target = self.workspace_write(
            context,
            api::Write {
                target: existing.map(target_wire),
                expected: existing
                    .map(|target| self.asset(target).and_then(|row| number(&row, "revision")))
                    .transpose()?,
                kind: wire::AssetKind::PhysicalPosition as i32,
                changes: vec![wire::Field {
                    name: "name".into(),
                    value: Some(field::Value::Text(value.name)),
                }],
                ..Default::default()
            },
            now,
        )?;
        let revision = number(&self.root, "revision")?
            .checked_add(1)
            .ok_or(Error::Limit)?;
        let mut row = prior
            .clone()
            .unwrap_or_else(|| stored::resource_props(target));
        row.extend(props([
            (OWNER.name, text(network::identity(owner))),
            (PLACE.name, text(place)),
            ("component_kind", int(value.component_kind as u64)?),
            ("revision", int(revision)?),
        ]));
        self.save_against(&POSITION, &asset_key(target), row.clone(), prior.as_ref())?;
        if existing.is_none() {
            self.attach_created(
                context,
                target,
                wire::AssetKind::PhysicalPosition,
                parent,
                now,
            )?;
        }
        self.audit(
            &network::identity(target),
            &context.actor,
            "physical-position",
            revision,
            now,
        )?;
        position(&row, owner)
    }
    pub(super) fn physical_positions(
        &self,
        context: &Context,
        value: api::PhysicalPositionQuery,
        working: &api::WorkingContext,
    ) -> Result<(Vec<api::PhysicalPosition>, Option<String>)> {
        let owner = parse_target(value.owner.as_ref())?;
        self.physical_access(context, owner, working, false)?;
        let limit = if value.limit == 0 { 25 } else { value.limit };
        if limit > 25 {
            return Err(Error::Limit);
        }
        let after = value.after.as_deref().unwrap_or("");
        if after.len() > 256 {
            return Err(Error::Invalid);
        }
        let mut values = HashMap::from([
            ("owner".into(), text(network::identity(owner))),
            ("after".into(), text(after)),
            ("limit".into(), int(u64::from(limit) + 1)?),
        ]);
        let visible = assets::visible_clause_for(context, Some("physical"), &mut values, "a");
        let rows=self.query(&format!("MATCH (p:OmStructuralPosition {{owner:$owner}}) MATCH (a:OmAsset {{asset_id:p.asset_id}}) WHERE a.incarnation=p.incarnation AND p.asset_id>$after AND {visible} RETURN properties(p) AS p ORDER BY p.asset_id LIMIT $limit"),Some(values))?;
        let mut output = Vec::with_capacity(rows.len().min(limit as usize));
        for row in rows.iter().take(limit as usize) {
            output.push(position(row, owner)?);
        }
        let next = if rows.len() > limit as usize {
            Some(string(&rows[limit as usize - 1], "asset_id")?)
        } else {
            None
        };
        Ok((output, next))
    }
    pub(super) fn physical_labels(
        &self,
        context: &Context,
        view: &mut api::PhysicalView,
    ) -> Result<()> {
        let mut targets = BTreeSet::new();
        for position in &view.positions {
            targets.insert(parse_target(position.target.as_ref())?);
            targets.insert(parse_target(position.owner.as_ref())?);
        }
        let materials = view
            .plan
            .as_ref()
            .map(|p| p.materials.as_slice())
            .unwrap_or(&[]);
        for placement in view.plan.iter().flat_map(placements).chain(
            view.occupancy
                .iter()
                .filter_map(|o| o.placement.as_ref())
                .map(Placement::from),
        ) {
            if let Some(item) = placement.actual(materials)? {
                targets.insert(item);
            }
            targets.insert(parse_target(placement.enclosure.as_ref())?);
        }
        for replacement in view.plan.iter().flat_map(replacement_steps) {
            for pair in &replacement.endpoints {
                for port in [pair.previous.as_ref(), pair.replacement.as_ref()]
                    .into_iter()
                    .flatten()
                {
                    targets.insert(parse_target(Some(port))?);
                }
            }
            for item in [
                replacement.position.as_ref(),
                replacement.source_position.as_ref(),
                replacement.previous.as_ref(),
                replacement.replacement.as_ref(),
            ]
            .into_iter()
            .flatten()
            {
                targets.insert(parse_target(Some(item))?);
            }
        }
        for step in view.plan.iter().flat_map(|p| &p.steps) {
            if let Some(api::physical_step::Action::Wiring(w)) = &step.action {
                targets.extend(wiring::targets(w)?);
            }
        }
        for allocation in view
            .plan
            .iter()
            .flat_map(|p| &p.materials)
            .flat_map(|m| &m.allocations)
        {
            targets.insert(parse_target(allocation.item.as_ref())?);
        }
        for end in &view.cable_ends {
            for port in [
                end.intended_port.as_ref(),
                match &end.attachment {
                    Some(api::physical_cable_end::Attachment::Connected(binding)) => {
                        binding.port.as_ref()
                    }
                    _ => None,
                },
            ]
            .into_iter()
            .flatten()
            {
                targets.insert(parse_target(Some(port))?);
            }
        }
        if targets.is_empty() {
            return Ok(());
        }
        for item in &view.items {
            targets.remove(&parse_target(item.target.as_ref())?);
        }
        if targets.is_empty() {
            return Ok(());
        }
        if view.items.len() + targets.len() > 256 {
            return Err(Error::Limit);
        }
        let mut values = HashMap::from([(
            "keys".into(),
            Value::Array(targets.iter().map(|t| text(asset_key(*t))).collect()),
        )]);
        let visible = assets::visible_clause_for(context, None, &mut values, "a");
        let rows=self.query(&format!("UNWIND $keys AS key MATCH (a:OmAsset {{asset_id:key}}) WHERE {visible} RETURN properties(a) AS p LIMIT 256"),Some(values))?;
        for row in rows {
            let target = stored::resource(&row)?;
            if !targets.contains(&target) {
                continue;
            }
            let kind = i32::try_from(number(&row, "kind")?).map_err(|_| Error::Corrupt)?;
            let fields = if context.field(target, kind, "name", false) {
                row.get("name")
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
                revision: number(&row, "revision")?,
                fields,
            });
        }
        if view.plan.is_some() {
            let mut keys = Vec::with_capacity(view.items.len());
            let mut owners = BTreeMap::new();
            for (index, item) in view.items.iter().enumerate() {
                let target = parse_target(item.target.as_ref())?;
                if context.field(target, item.kind, "serial", false) {
                    let key = asset_key(target);
                    keys.push(text(&key));
                    owners.insert(key, index);
                }
            }
            if !keys.is_empty() {
                let rows=self.query("UNWIND $keys AS key MATCH (a:OmAsset {asset_id:key}) RETURN properties(a) AS p LIMIT 256",params([("keys",Value::Array(keys))]))?;
                for row in rows {
                    if let Some(&index) = owners.get(&asset_key(stored::resource(&row)?)) {
                        let serial = resource::accepted_value(&row, "serial")?;
                        view.items[index]
                            .fields
                            .extend(serial.and_then(|accepted| accepted.field));
                    }
                }
            }
        }
        Ok(())
    }
}
