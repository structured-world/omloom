//! Named cable-end definitions, independent of their replaceable attachments.
use super::*;
use crate::disk::table::{Column, Table, Type, table};

const CABLE_ID: Column = Column::new("cable_id", Type::Text).required().indexed();
/// The exact port the end is meant for, whatever it is plugged into now.
const INTENDED_PORT: Column = Column::new("intended_port", Type::Text).indexed();
const MAX_ENDS: usize = 64;

pub(super) static CABLE_END: Table = table!(
    "OmCableEnd",
    "end_id",
    |_| Ok(Class::Inventory),
    &[
        CABLE_ID,
        Column::new("end_key", Type::Text).required(),
        Column::new("name", Type::Text).required(),
        records::BASIS.required(),
        Column::new("connector", Type::Text),
        records::MATING,
        records::CHANNELS,
        Column::new("revision", Type::Int).required(),
        // "connected" or "loose". Absent is unknown, and then the last relation stays
        // named because it may still hold its port.
        Column::new("attachment", Type::Text),
        Column::new("binding", Type::Text),
        Column::new("binding_revision", Type::Int),
        INTENDED_PORT,
    ],
);

/// The identity of one end, which its history is kept under too.
pub(super) fn end_id(cable: AssetRef, end: &str) -> Result<String> {
    token(end)?;
    Ok(format!("{}/{end}", cable.asset))
}
fn token(value: &str) -> Result<()> {
    if value.is_empty()
        || value.len() > 64
        || !value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.:-".contains(&b))
    {
        return Err(Error::Invalid);
    }
    Ok(())
}
fn end(row: &Properties) -> Result<api::PhysicalCableEnd> {
    Ok(api::PhysicalCableEnd {
        key: string(row, "end_key")?,
        name: string(row, "name")?,
        basis: string(row, "basis")?,
        connector: row
            .get("connector")
            .map(|_| string(row, "connector"))
            .transpose()?,
        revision: number(row, "revision")?,
        attachment: None,
        intended_port: None,
        mating: connector::read(row)?,
        channels: read_channels(row)?,
    })
}
pub(super) fn normalize_channels(channels: &mut [u32]) -> Result<()> {
    if channels.len() > 64 {
        return Err(Error::Limit);
    }
    channels.sort_unstable();
    let mut previous = 0;
    for channel in channels {
        if *channel <= previous || *channel > 4096 {
            return Err(Error::Invalid);
        }
        previous = *channel;
    }
    Ok(())
}
pub(super) fn write_channels(row: &mut Properties, channels: &[u32]) {
    if channels.is_empty() {
        row.remove("channels");
    } else {
        let channels = channels.iter().map(|v| Value::Int(i64::from(*v)));
        row.insert("channels".into(), Value::Array(channels.collect()));
    }
}
pub(super) fn read_channels(row: &Properties) -> Result<Vec<u32>> {
    let values = match row.get("channels") {
        None => return Ok(Vec::new()),
        Some(Value::Array(values)) => values,
        Some(_) => return Err(Error::Corrupt),
    };
    if values.len() > 64 {
        return Err(Error::Corrupt);
    }
    let mut result = Vec::with_capacity(values.len());
    let mut previous = 0;
    for value in values {
        let Value::Int(value) = value else {
            return Err(Error::Corrupt);
        };
        let value = u32::try_from(*value).map_err(|_| Error::Corrupt)?;
        if value <= previous || value > 4096 {
            return Err(Error::Corrupt);
        }
        result.push(value);
        previous = value;
    }
    Ok(result)
}
impl Tx<'_> {
    fn ends_of(&self, cable: AssetRef) -> Result<Vec<Properties>> {
        let ends = self.find_by(&CABLE_END, &CABLE_ID, asset_key(cable))?;
        if ends.len() > MAX_ENDS {
            return Err(Error::Corrupt);
        }
        Ok(ends)
    }
    /// Whether some cable is meant for this port.
    pub(super) fn is_intended_port(&self, port: AssetRef) -> Result<bool> {
        Ok(!self
            .query(
                "MATCH (n:OmCableEnd {intended_port:$port}) RETURN {end_id:n.end_id} AS p LIMIT 1",
                params([("port", text(network::identity(port)))]),
            )?
            .is_empty())
    }
    pub(super) fn save_cable_end(
        &mut self,
        context: &Context,
        value: api::PhysicalCableEndEdit,
        working: &api::WorkingContext,
        now: u64,
    ) -> Result<api::PhysicalCableEnd> {
        let cable = parse_target(value.cable.as_ref())?;
        if self.physical_access(context, cable, working, true)? != wire::AssetKind::Cable {
            return Err(Error::Invalid);
        }
        let mut proposed = value.end.ok_or(Error::Invalid)?;
        normalize_channels(&mut proposed.channels)?;
        if proposed.attachment.is_some() || proposed.intended_port.is_some() {
            return Err(Error::Invalid);
        }
        let key = end_id(cable, &proposed.key)?;
        for (text, max) in [(&proposed.name, 128), (&proposed.basis, 512)] {
            if text.trim().is_empty() || text.len() > max || text.chars().any(char::is_control) {
                return Err(Error::Invalid);
            }
        }
        if proposed.connector.as_ref().is_some_and(|s| {
            s.trim().is_empty() || s.len() > 128 || s.chars().any(char::is_control)
        }) {
            return Err(Error::Invalid);
        }
        let prior = self.find(&CABLE_END, &key)?;
        if prior
            .as_ref()
            .map(|row| number(row, "revision"))
            .transpose()?
            != value.expected
        {
            return Err(Error::Conflict);
        }
        if let Some(row) = &prior {
            let previous = end(row)?;
            if previous.name == proposed.name
                && previous.basis == proposed.basis
                && previous.connector == proposed.connector
                && previous.mating == proposed.mating
                && previous.channels == proposed.channels
            {
                return Ok(previous);
            }
        }
        let others = if prior.is_none() || !proposed.channels.is_empty() {
            self.ends_of(cable)?
        } else {
            Vec::new()
        };
        if prior.is_none() && others.len() == MAX_ENDS {
            return Err(Error::Limit);
        }
        if !proposed.channels.is_empty() {
            // At most 64 real end definitions, not one inventory object per lane.
            // A physical channel has at most two ends even in a breakout assembly.
            let mut counts = BTreeMap::new();
            for row in others {
                if string(&row, "end_id")? == key {
                    continue;
                }
                for channel in read_channels(&row)? {
                    *counts.entry(channel).or_insert(0usize) += 1;
                }
            }
            if proposed
                .channels
                .iter()
                .any(|channel| counts.get(channel).is_some_and(|count| *count >= 2))
            {
                return Err(Error::Conflict);
            }
        }
        let revision = match prior.as_ref() {
            Some(row) => number(row, "revision")?
                .checked_add(1)
                .ok_or(Error::Limit)?,
            None => 1,
        };
        let mut row = prior.clone().unwrap_or_default();
        row.extend(props([
            (CABLE_ID.name, text(asset_key(cable))),
            ("end_key", text(&proposed.key)),
            ("name", text(&proposed.name)),
            ("basis", text(&proposed.basis)),
            ("revision", int(revision)?),
        ]));
        if let Some(connector) = &proposed.connector {
            row.insert("connector".into(), text(connector));
        } else {
            row.remove("connector");
        }
        connector::store(&mut row, proposed.mating.as_ref())?;
        write_channels(&mut row, &proposed.channels);
        self.save_against(&CABLE_END, &key, row, prior.as_ref())?;
        self.audit(&key, &context.actor, "cable-end", revision, now)?;
        Ok(api::PhysicalCableEnd {
            revision,
            ..proposed
        })
    }
    pub(in crate::disk::workspace) fn cable_ends(
        &self,
        context: &Context,
        value: api::PhysicalCableEnds,
        working: &api::WorkingContext,
    ) -> Result<(Vec<api::PhysicalCableEnd>, Option<String>)> {
        let cable = parse_target(value.cable.as_ref())?;
        if self.physical_access(context, cable, working, false)? != wire::AssetKind::Cable {
            return Err(Error::Invalid);
        }
        if let Some(after) = &value.after {
            token(after)?;
        }
        let rows = self.query(
            "MATCH (n:OmCableEnd {cable_id:$cable}) WHERE n.end_key>$after RETURN properties(n) AS p ORDER BY n.end_key LIMIT 26",
            params([
                ("cable", text(asset_key(cable))),
                ("after", text(value.after.unwrap_or_default())),
            ]),
        )?;
        let selected = &rows[..rows.len().min(25)];
        let mut ends = selected.iter().map(end).collect::<Result<Vec<_>>>()?;
        self.project_cable_attachments(context, cable, selected, &mut ends)?;
        let next = if rows.len() > 25 {
            Some(ends.last().ok_or(Error::Corrupt)?.key.clone())
        } else {
            None
        };
        Ok((ends, next))
    }
    pub(in crate::disk::workspace) fn remove_cable_ends(&mut self, cable: AssetRef) -> Result<()> {
        for row in self.ends_of(cable)? {
            self.remove_against(&CABLE_END, &string(&row, "end_id")?, &row)?;
        }
        Ok(())
    }
}

pub(super) fn intended(row: &Properties) -> Result<Option<wire::AssetRef>> {
    records::read_reference(row, INTENDED_PORT.name)
}
/// The relation that holds the end in its port now.
pub(super) fn connection(row: &Properties) -> Result<Option<&str>> {
    if row.get("attachment") != Some(&text("connected")) {
        return Ok(None);
    }
    row.get("binding")
        .map(|id| id.as_str().ok_or(Error::Corrupt))
        .transpose()
}
pub(super) fn attached_port(binding: &wire::Relation, cable: AssetRef) -> Result<AssetRef> {
    let from = parse_target(binding.from.as_ref())?;
    let to = parse_target(binding.to.as_ref())?;
    if binding.kind != wire::RelationKind::ConnectedTo as i32 {
        return Err(Error::Corrupt);
    }
    if from == cable {
        Ok(to)
    } else if to == cable {
        Ok(from)
    } else {
        Err(Error::Corrupt)
    }
}
impl Tx<'_> {
    fn project_cable_attachments(
        &self,
        context: &Context,
        cable: AssetRef,
        rows: &[Properties],
        output: &mut [api::PhysicalCableEnd],
    ) -> Result<()> {
        if !context.field(cable, wire::AssetKind::Cable as i32, "relations", false) {
            return Ok(());
        }
        let mut ids = Vec::with_capacity(rows.len());
        for row in rows {
            ids.extend(connection(row)?.map(text));
        }
        let mut bindings = BTreeMap::new();
        let mut ports = BTreeSet::new();
        if !ids.is_empty() {
            // Wiring records every attachment from its cable.
            for link in self.links(
                &format!(
                    "MATCH (s:OmAsset {{asset_id:$cable}})-[r:CONNECTED_TO]->(o:OmAsset) WHERE r.relation_id IN $ids RETURN {FACTS} AS p LIMIT 25"
                ),
                params([("cable", text(asset_key(cable))), ("ids", Value::Array(ids))]),
            )? {
                let binding = link.wire();
                ports.insert(attached_port(&binding, cable)?);
                if bindings
                    .insert(binding.relation_id.clone(), binding)
                    .is_some()
                {
                    return Err(Error::Corrupt);
                }
            }
        }
        for row in rows {
            if let Some(port) = intended(row)? {
                ports.insert(parse_target(Some(&port))?);
            }
        }
        let mut visible = BTreeSet::new();
        if !ports.is_empty() {
            let keys = ports.iter().map(|p| text(asset_key(*p))).collect();
            for row in self.query("UNWIND $keys AS key MATCH (p:OmAsset {asset_id:key}) RETURN {asset_id:p.asset_id,incarnation:p.incarnation,kind:p.kind,adoption:p.adoption} AS p LIMIT 50",params([("keys",Value::Array(keys))]))? {
                let target=stored::resource(&row)?;
                if number(&row,"kind")?==wire::AssetKind::Port as u64&&number(&row,"adoption")?==wire::Adoption::Adopted as u64&&context.readable(target,wire::AssetKind::Port as i32)&&context.field(target,wire::AssetKind::Port as i32,"relations",false){visible.insert(target);}
            }
        }
        for (row, result) in rows.iter().zip(output) {
            if let Some(port) = intended(row)?
                && visible.contains(&parse_target(Some(&port))?)
            {
                result.intended_port = Some(port);
            }
            if row.get("attachment") == Some(&text("loose")) {
                if row.contains_key("binding") {
                    return Err(Error::Corrupt);
                }
                result.attachment = Some(api::physical_cable_end::Attachment::Loose(api::Empty {}));
                continue;
            }
            let Some(id) = connection(row)? else {
                continue;
            };
            let Some(binding) = bindings.get(id) else {
                continue;
            };
            let port = attached_port(binding, cable)?;
            if binding.revision == number(row, "binding_revision")? && visible.contains(&port) {
                result.attachment = Some(api::physical_cable_end::Attachment::Connected(
                    api::PhysicalCableAttachment {
                        port: Some(target_wire(port)),
                        binding_id: binding.relation_id.clone(),
                        binding_revision: binding.revision,
                    },
                ));
            }
        }
        Ok(())
    }
}

impl Tx<'_> {
    // A generic binding edit cannot silently move an identified cable end.
    pub(in crate::disk) fn invalidate_cable_attachment(
        &mut self,
        relation: &wire::Relation,
        skip: Option<&str>,
        retained_revision: Option<u64>,
    ) -> Result<()> {
        if relation.kind != wire::RelationKind::ConnectedTo as i32 {
            return Ok(());
        }
        let from = parse_target(relation.from.as_ref())?;
        let to = parse_target(relation.to.as_ref())?;
        let cable = if number(&self.asset(from)?, "kind")? == wire::AssetKind::Cable as u64 {
            from
        } else if number(&self.asset(to)?, "kind")? == wire::AssetKind::Cable as u64 {
            to
        } else {
            return Err(Error::Corrupt);
        };
        let rows = self.query(
            "MATCH (n:OmCableEnd {cable_id:$cable}) WHERE n.binding=$binding RETURN properties(n) AS p LIMIT 2",
            params([
                ("cable", text(asset_key(cable))),
                ("binding", text(&relation.relation_id)),
            ]),
        )?;
        if rows.len() > 1 {
            return Err(Error::Corrupt);
        }
        for row in rows {
            let key = string(&row, "end_id")?;
            if skip == Some(key.as_str()) {
                continue;
            }
            let revision = number(&row, "revision")?
                .checked_add(1)
                .ok_or(Error::Limit)?;
            self.amend(
                &CABLE_END,
                &key,
                &row,
                props([
                    (
                        "binding_revision",
                        int(retained_revision.ok_or(Error::Conflict)?)?,
                    ),
                    ("revision", int(revision)?),
                ]),
            )?;
        }
        Ok(())
    }
}
