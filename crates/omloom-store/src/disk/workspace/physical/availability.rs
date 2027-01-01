//! Explicit disclosure profiles derive availability from current authoritative bindings.
use super::*;
use crate::disk::{
    stored::{ASSET_ID, INCARNATION},
    table::{Column, Table, Type, table},
};
use crate::requirements::{Decision, Reason, State};

const MAX_OFFERS: usize = 64;
/// The enclosure whose space is offered.
const ENCLOSURE: Column = ASSET_ID.indexed();

pub(super) static OFFER: Table = table!(
    "OmPhysicalOffer",
    "offer_id",
    |_| Ok(Class::Inventory),
    &[
        ENCLOSURE,
        INCARNATION,
        Column::new("publisher", Type::Text).required(),
        Column::new("recipient", Type::Text).required(),
        Column::new("name", Type::Text).required(),
        Column::new("revision", Type::Int).required(),
        Column::new("revoked", Type::Flag).required(),
        // Which limits the recipient learns about besides free space.
        Column::new("mass", Type::Flag).required(),
        Column::new("power", Type::Flag).required(),
        Column::new("cooling", Type::Flag).required(),
    ],
    records::VOLUME,
);

fn offer(row: &Properties) -> Result<api::PhysicalOffer> {
    let flag = |name: &str| match row.get(name) {
        Some(Value::Bool(value)) => Ok(*value),
        _ => Err(Error::Corrupt),
    };
    Ok(api::PhysicalOffer {
        id: Some(string(row, "offer_id")?),
        enclosure: Some(target_wire(stored::resource(row)?)),
        region: read_volume(row)?,
        recipient: string(row, "recipient")?,
        name: string(row, "name")?,
        revision: number(row, "revision")?,
        revoked: flag("revoked")?,
        mass: flag("mass")?,
        power: flag("power")?,
        cooling: flag("cooling")?,
    })
}
fn offer_id(id: &str) -> Result<&str> {
    id.parse::<AuthorityId>().map_err(|_| Error::Invalid)?;
    Ok(id)
}
impl Tx<'_> {
    fn offer_publisher(
        &self,
        context: &Context,
        enclosure: AssetRef,
        working: &api::WorkingContext,
        write: bool,
    ) -> Result<()> {
        self.selection(context, working, write)?
            .contains(enclosure, self)?;
        let row = self.visible_asset(context, enclosure)?;
        let kind = number(&row, "kind")? as i32;
        if !context.field(enclosure, kind, "physical_availability", write) {
            return Err(Error::Denied);
        }
        if !matches!(
            wire::AssetKind::try_from(kind),
            Ok(wire::AssetKind::Rack | wire::AssetKind::PhysicalPosition | wire::AssetKind::Device)
        ) {
            return Err(Error::Invalid);
        }
        Ok(())
    }
    pub(super) fn save_physical_offer(
        &mut self,
        context: &Context,
        value: api::PhysicalOfferEdit,
        working: &api::WorkingContext,
        now: u64,
    ) -> Result<api::PhysicalOffer> {
        let mut value = value.offer.ok_or(Error::Invalid)?;
        let enclosure = parse_target(value.enclosure.as_ref())?;
        self.offer_publisher(context, enclosure, working, true)?;
        for (value, max) in [(&value.name, 160), (&value.recipient, 128)] {
            if value.trim().is_empty() || value.len() > max || value.chars().any(char::is_control) {
                return Err(Error::Invalid);
            }
        }
        let region = volume(value.region.as_ref().ok_or(Error::Invalid)?)?;
        if !value.revoked {
            let root = self.asset(enclosure)?;
            if !context.field(enclosure, number(&root, "kind")? as i32, "physical", false) {
                return Err(Error::Denied);
            }
            let definition = self
                .physical_definition(enclosure)?
                .ok_or(Error::Incomplete)?;
            let envelope = definition
                .volume
                .as_ref()
                .map(volume)
                .transpose()?
                .ok_or(Error::Incomplete)?;
            if !envelope.contains(region) {
                return Err(Error::Invalid);
            }
        }
        let key = match &value.id {
            Some(id) => offer_id(id)?.to_owned(),
            None => AuthorityId::generate().to_string(),
        };
        let prior = self.find(&OFFER, &key)?;
        if let Some(prior) = &prior {
            if string(prior, "publisher")? != context.actor {
                return Err(Error::Denied);
            }
            if stored::resource(prior)? != enclosure || number(prior, "revision")? != value.revision
            {
                return Err(Error::Conflict);
            }
            if offer(prior)? == value {
                return Ok(value);
            }
        } else {
            if value.id.is_some() || value.revision != 0 {
                return Err(Error::Missing);
            }
            if self
                .find_by(&OFFER, &ENCLOSURE, asset_key(enclosure))?
                .len()
                >= MAX_OFFERS
            {
                return Err(Error::Limit);
            }
        }
        value.revision = number(&self.root, "revision")?
            .checked_add(1)
            .ok_or(Error::Limit)?;
        let mut row = stored::resource_props(enclosure);
        row.extend(props([
            ("publisher", text(&context.actor)),
            ("name", text(&value.name)),
            ("recipient", text(&value.recipient)),
            ("revoked", Value::Bool(value.revoked)),
            ("mass", Value::Bool(value.mass)),
            ("power", Value::Bool(value.power)),
            ("cooling", Value::Bool(value.cooling)),
            ("revision", int(value.revision)?),
        ]));
        write_volume(&mut row, value.region.as_ref().ok_or(Error::Invalid)?)?;
        self.save_against(&OFFER, &key, row, prior.as_ref())?;
        self.audit(&key, &context.actor, "physical-offer", value.revision, now)?;
        value.id = Some(key);
        Ok(value)
    }
    pub(super) fn physical_offers(
        &self,
        context: &Context,
        request: api::PhysicalOffers,
        working: &api::WorkingContext,
    ) -> Result<(Vec<api::PhysicalOffer>, Option<String>)> {
        let enclosure = parse_target(request.enclosure.as_ref())?;
        self.offer_publisher(context, enclosure, working, false)?;
        let after = request
            .after
            .as_deref()
            .map(offer_id)
            .transpose()?
            .unwrap_or_default();
        let rows = self.query(
            "MATCH (n:OmPhysicalOffer {asset_id:$enclosure}) WHERE n.publisher=$publisher AND n.offer_id>$after RETURN properties(n) AS p ORDER BY n.offer_id LIMIT 26",
            params([
                ("enclosure", text(asset_key(enclosure))),
                ("publisher", text(&context.actor)),
                ("after", text(after)),
            ]),
        )?;
        let offers = rows
            .iter()
            .take(25)
            .map(offer)
            .collect::<Result<Vec<_>>>()?;
        let next = if rows.len() > 25 {
            offers.last().and_then(|o| o.id.clone())
        } else {
            None
        };
        Ok((offers, next))
    }
    pub(super) fn offered_availability(
        &self,
        context: &Context,
        request: api::PhysicalOfferRead,
    ) -> Result<(api::PhysicalOffer, Decision)> {
        let row = self
            .find(&OFFER, offer_id(&request.id)?)?
            .ok_or(Error::Denied)?;
        let offer = offer(&row)?;
        let enclosure = stored::resource(&row)?;
        let root = self.asset(enclosure)?;
        if (offer.recipient != context.actor && string(&row, "publisher")? != context.actor)
            || !context.field(
                enclosure,
                number(&root, "kind")? as i32,
                "physical_availability",
                false,
            )
            || offer.revoked
        {
            return Err(Error::Denied);
        }
        if self.root.get("restored") == Some(&Value::Bool(true)) {
            return Ok((offer, Decision::unknown(Reason::Stale)));
        }
        let assessment = (|| -> Result<Decision> {
            let occupied = self.physical_use(
                enclosure,
                &api::PhysicalPlan::default(),
                &[0; crate::plans::MAX_STEPS],
                2048,
                true,
            )?;
            let definition = &occupied.definition;
            let region =
                clearance::allocation(volume(offer.region.as_ref().ok_or(Error::Corrupt)?)?)?;
            let state = crate::physical::placement(
                definition.volume.as_ref().map(volume).transpose()?,
                Some(region),
                &occupied.volumes,
            );
            if state.state != State::Satisfied {
                return Ok(state);
            }
            let knowledge = coverage::assess(definition.occupancy_coverage.as_deref(), region)?;
            if knowledge.state != State::Satisfied {
                return Ok(knowledge);
            }
            let selected = [offer.mass, offer.power, offer.cooling];
            if selected.iter().any(|&v| v) {
                let envelope = definition
                    .volume
                    .as_ref()
                    .map(volume)
                    .transpose()?
                    .ok_or(Error::Incomplete)?;
                let knowledge = coverage::assess(
                    definition.occupancy_coverage.as_deref(),
                    clearance::allocation(envelope)?,
                )?;
                if knowledge.state != State::Satisfied {
                    return Ok(knowledge);
                }
                let mut demand = self.physical_loads(&occupied.items, selected)?;
                for future in &occupied.future_loads {
                    equipment::add_loads(&mut demand, *future)?;
                }
                for ((selected, limit), demand) in selected
                    .into_iter()
                    .zip([
                        definition.max_mass_g,
                        definition.capacity_mw,
                        definition.cooling_capacity_mw,
                    ])
                    .zip(demand)
                {
                    if !selected {
                        continue;
                    }
                    let (Some(limit), Some(demand)) = (limit, demand) else {
                        return Ok(Decision::unknown(Reason::Missing));
                    };
                    if demand > limit {
                        return Ok(Decision::FAIL);
                    }
                }
            }
            Ok(Decision::PASS)
        })();
        let result = match assessment {
            Ok(result) => result,
            Err(Error::Incomplete | Error::Missing) => Decision::unknown(Reason::Missing),
            Err(Error::Limit) => Decision::unknown(Reason::Incomplete),
            Err(error) => return Err(error),
        };
        Ok((offer, result))
    }
    pub(in crate::disk::workspace) fn remove_physical_offers(
        &mut self,
        enclosure: AssetRef,
    ) -> Result<()> {
        for row in self.find_by(&OFFER, &ENCLOSURE, asset_key(enclosure))? {
            self.remove_against(&OFFER, &string(&row, "offer_id")?, &row)?;
        }
        Ok(())
    }
}
