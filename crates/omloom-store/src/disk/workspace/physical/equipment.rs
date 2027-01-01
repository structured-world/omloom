//! Physical consumers read the canonical accepted equipment claims, without copying them.
use super::*;

fn upper(field: Option<&wire::Field>, scale: u32) -> Result<Option<u64>> {
    let Some(field::Value::Equipment(claim)) = field.and_then(|field| field.value.as_ref()) else {
        return Ok(None);
    };
    let Some(wire::equipment_claim::Assertion::Quantity(quantity)) = &claim.assertion else {
        return Ok(None);
    };
    quantity_upper(quantity, scale)
}
fn accepted(root: &Properties, name: &str) -> Result<Option<wire::Field>> {
    Ok(resource::accepted_value(root, name)?.and_then(|accepted| accepted.field))
}
fn quantity_upper(quantity: &wire::QuantityRange, scale: u32) -> Result<Option<u64>> {
    let Some(value) = quantity.upper else {
        return Ok(None);
    };
    let value = u64::try_from(value).map_err(|_| Error::Corrupt)?;
    let value = if quantity.scale <= scale {
        value
            .checked_mul(10_u64.pow(scale - quantity.scale))
            .ok_or(Error::Limit)?
    } else {
        let divisor = 10_u64.pow(quantity.scale - scale);
        value / divisor + u64::from(value % divisor != 0)
    };
    Ok(Some(value))
}
pub(super) fn declared_envelope(
    material: &api::PhysicalMaterial,
) -> Result<Option<api::PhysicalVolume>> {
    let mut axes = [None; 3];
    for (index, name) in ["width", "height", "depth"].iter().enumerate() {
        let Some(field) = material.specifications.iter().find(|f| f.name == *name) else {
            continue;
        };
        if let Some(field::Value::Equipment(claim)) = &field.value
            && let Some(wire::equipment_claim::Assertion::Quantity(q)) = &claim.assertion
        {
            axes[index] = quantity_upper(q, 3)?;
        }
    }
    envelope(axes)
}
fn envelope(axes: [Option<u64>; 3]) -> Result<Option<api::PhysicalVolume>> {
    let [Some(x), Some(y), Some(z)] = axes else {
        return Ok(None);
    };
    if x == 0 || y == 0 || z == 0 {
        return Ok(None);
    }
    let axis = |length_um| {
        Some(api::PhysicalExtent {
            start_um: 0,
            length_um,
        })
    };
    Ok(Some(api::PhysicalVolume {
        x: axis(x),
        y: axis(y),
        z: axis(z),
    }))
}
pub(super) fn declared_loads(
    material: &api::PhysicalMaterial,
    needed: [bool; 3],
) -> Result<[Option<u64>; 3]> {
    let weight = if needed[0] {
        match material
            .specifications
            .iter()
            .find(|f| f.name == "weight")
            .and_then(|f| f.value.as_ref())
        {
            Some(field::Value::Equipment(c)) => match &c.assertion {
                Some(wire::equipment_claim::Assertion::Quantity(q)) => quantity_upper(q, 0)?,
                _ => None,
            },
            _ => None,
        }
    } else {
        None
    };
    Ok([
        weight,
        if needed[1] {
            material.physical.as_ref().and_then(|p| p.demand_mw)
        } else {
            None
        },
        if needed[2] {
            material.physical.as_ref().and_then(|p| p.cooling_mw)
        } else {
            None
        },
    ])
}
pub(super) fn item_loads(
    profile: Option<&Properties>,
    weight: Option<&wire::Field>,
    needed: [bool; 3],
) -> Result<[Option<u64>; 3]> {
    let quantity = |name| {
        profile
            .filter(|p| p.contains_key(name))
            .map(|p| number(p, name))
            .transpose()
    };
    Ok([
        if needed[0] { upper(weight, 0)? } else { None },
        if needed[1] {
            quantity("demand_mw")?
        } else {
            None
        },
        if needed[2] {
            quantity("cooling_mw")?
        } else {
            None
        },
    ])
}
pub(super) fn add_loads(total: &mut [Option<u64>; 3], values: [Option<u64>; 3]) -> Result<()> {
    for (sum, value) in total.iter_mut().zip(values) {
        *sum = match (*sum, value) {
            (Some(a), Some(b)) => Some(a.checked_add(b).ok_or(Error::Limit)?),
            _ => None,
        };
    }
    Ok(())
}
impl Tx<'_> {
    pub(super) fn equipment_envelope(
        &self,
        context: &Context,
        item: AssetRef,
    ) -> Result<Option<api::PhysicalVolume>> {
        let root = self.visible_asset(context, item)?;
        let kind = i32::try_from(number(&root, "kind")?).map_err(|_| Error::Corrupt)?;
        for name in ["width", "height", "depth"] {
            if !context.field(item, kind, name, false) {
                return Err(Error::Denied);
            }
        }
        let mut axes = [None; 3];
        for (axis, name) in axes.iter_mut().zip(["width", "height", "depth"]) {
            *axis = upper(accepted(&root, name)?.as_ref(), 3)?;
        }
        envelope(axes)
    }
    /// Accepted weight of each of the resources that has one.
    pub(super) fn accepted_weights(
        &self,
        items: &BTreeSet<AssetRef>,
    ) -> Result<BTreeMap<AssetRef, wire::Field>> {
        let keys = items.iter().map(|item| text(asset_key(*item))).collect();
        let mut weights = BTreeMap::new();
        for row in self.query(
            "UNWIND $keys AS key MATCH (a:OmAsset {asset_id:key}) RETURN properties(a) AS p LIMIT 2048",
            params([("keys", Value::Array(keys))]),
        )? {
            if let Some(weight) = accepted(&row, "weight")? {
                weights.insert(stored::resource(&row)?, weight);
            }
        }
        Ok(weights)
    }
    pub(super) fn physical_loads(
        &self,
        items: &BTreeSet<AssetRef>,
        needed: [bool; 3],
    ) -> Result<[Option<u64>; 3]> {
        if items.len() > 2048 {
            return Err(Error::Limit);
        }
        let mut profiles = BTreeMap::new();
        if (needed[1] || needed[2]) && !items.is_empty() {
            let keys = items
                .iter()
                .map(|item| text(format!("physical/{}", network::identity(*item))))
                .collect();
            for row in self.query(
                "UNWIND $keys AS key MATCH (p:OmRow {key:key}) RETURN properties(p) AS p LIMIT 2048",
                params([("keys", Value::Array(keys))]),
            )? {
                profiles.insert(target(&row)?, row);
            }
        }
        let weights = if needed[0] && !items.is_empty() {
            self.accepted_weights(items)?
        } else {
            BTreeMap::new()
        };
        let mut total = needed.map(|needed| if needed { Some(0_u64) } else { None });
        for item in items {
            add_loads(
                &mut total,
                item_loads(profiles.get(item), weights.get(item), needed)?,
            )?;
        }
        Ok(total)
    }
    pub(super) fn physical_equipment_projection(
        &self,
        context: &Context,
        item: AssetRef,
        view: &mut api::PhysicalView,
    ) -> Result<()> {
        let root = self.visible_asset(context, item)?;
        let kind = i32::try_from(number(&root, "kind")?).map_err(|_| Error::Corrupt)?;
        if !matches!(
            wire::AssetKind::try_from(kind),
            Ok(wire::AssetKind::Device | wire::AssetKind::PhysicalComponent)
        ) {
            return Ok(());
        }
        let mut fields = Vec::with_capacity(5);
        for name in ["width", "height", "depth", "weight"] {
            if context.field(item, kind, name, false) {
                fields.extend(accepted(&root, name)?);
            }
        }
        if context.field(item, kind, "name", false)
            && let Some(name) = root.get("name").and_then(Value::as_str)
        {
            fields.push(wire::Field {
                name: "name".into(),
                value: Some(field::Value::Text(name.into())),
            });
        }
        view.items.push(api::Item {
            target: Some(target_wire(item)),
            kind,
            revision: number(&root, "revision")?,
            fields,
        });
        Ok(())
    }
}
