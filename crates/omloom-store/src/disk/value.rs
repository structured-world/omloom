//! One named value a record claims, in the property of its own type. A record
//! with none of them is an explicit clear: the claim exists and says "no value".
use super::{Error, Properties, Result, props, string, table::Column, table::Type, text};
use coordinode_core::graph::types::Value;
use omloom_contracts::wire::{self, field};
use prost::Message;

pub(in crate::disk) const FIELD: Column = Column::new("field", Type::Text).required();
pub(in crate::disk) const TEXT: Column = Column::new("text", Type::Text);
pub(in crate::disk) const INTEGER: Column = Column::new("integer", Type::Int);
pub(in crate::disk) const FLAG: Column = Column::new("flag", Type::Flag);
/// An equipment reference with its basis, encoded whole.
pub(in crate::disk) const EQUIPMENT: Column = Column::new("equipment", Type::Bytes);

fn stored(value: &field::Value) -> Result<Option<(&'static str, Value)>> {
    Ok(Some(match value {
        field::Value::Text(value) => (TEXT.name, text(value)),
        field::Value::Integer(value) => (INTEGER.name, Value::Int(*value)),
        field::Value::Flag(value) => (FLAG.name, Value::Bool(*value)),
        field::Value::Equipment(value) => (
            EQUIPMENT.name,
            Value::Binary(omloom_contracts::equipment::encode(value).map_err(|_| Error::Invalid)?),
        ),
        field::Value::Clear(_) => return Ok(None),
    }))
}

fn claimed(row: &Properties) -> impl Iterator<Item = (&'static str, &Value)> {
    [TEXT, INTEGER, FLAG, EQUIPMENT]
        .into_iter()
        .filter_map(|column| Some((column.name, row.get(column.name)?)))
        .filter(|(_, value)| **value != Value::Null)
}

/// The value alone, for a record that names its field in a property of its own.
pub(in crate::disk) fn claim(value: &field::Value) -> Result<Properties> {
    Ok(stored(value)?
        .into_iter()
        .map(|(name, value)| (name.into(), value))
        .collect())
}

pub(in crate::disk) fn properties(field: &wire::Field) -> Result<Properties> {
    let mut row = claim(field.value.as_ref().ok_or(Error::Invalid)?)?;
    row.extend(props([(FIELD.name, text(&field.name))]));
    Ok(row)
}

pub(in crate::disk) fn read(row: &Properties) -> Result<wire::Field> {
    read_as(string(row, FIELD.name)?, row)
}

/// The claimed value as the value of the field called `name`.
pub(in crate::disk) fn read_as(name: String, row: &Properties) -> Result<wire::Field> {
    let mut claimed = claimed(row);
    let value = match claimed.next() {
        None => field::Value::Clear(0),
        Some((_, Value::String(value))) => field::Value::Text(value.clone()),
        Some((_, Value::Int(value))) => field::Value::Integer(*value),
        Some((_, Value::Bool(value))) => field::Value::Flag(*value),
        Some((_, Value::Binary(bytes))) => {
            omloom_contracts::equipment::check_encoded(bytes).map_err(|_| Error::Corrupt)?;
            let value =
                wire::EquipmentClaim::decode(bytes.as_slice()).map_err(|_| Error::Corrupt)?;
            omloom_contracts::equipment::validate_field(&name, &value)
                .map_err(|_| Error::Corrupt)?;
            field::Value::Equipment(value)
        }
        Some(_) => return Err(Error::Corrupt),
    };
    if claimed.next().is_some() {
        return Err(Error::Corrupt);
    }
    Ok(wire::Field {
        name,
        value: Some(value),
    })
}

/// Holds for the records bound to `alias` that claim exactly this value.
pub(in crate::disk) fn condition(
    alias: &str,
    field: &wire::Field,
    parameter: impl FnOnce(Value) -> String,
) -> Result<String> {
    Ok(match stored(field.value.as_ref().ok_or(Error::Invalid)?)? {
        Some((column, value)) => format!("{alias}.{column}={}", parameter(value)),
        None => [TEXT, INTEGER, FLAG]
            .map(|column| format!("{alias}.{} IS NULL", column.name))
            .join(" AND "),
    })
}

/// Whether the record already claims exactly this value.
pub(in crate::disk) fn matches(field: &wire::Field, row: &Properties) -> Result<bool> {
    let mut claimed = claimed(row);
    let value = claimed.next();
    if claimed.next().is_some() {
        return Err(Error::Corrupt);
    }
    Ok(match (field.value.as_ref().ok_or(Error::Invalid)?, value) {
        (field::Value::Text(new), Some((_, Value::String(old)))) => new == old,
        (field::Value::Integer(new), Some((_, Value::Int(old)))) => new == old,
        (field::Value::Flag(new), Some((_, Value::Bool(old)))) => new == old,
        (field::Value::Clear(_), None) => true,
        (new @ field::Value::Equipment(_), Some((_, old @ Value::Binary(_)))) => {
            stored(new)?.is_some_and(|(_, new)| new == *old)
        }
        _ => false,
    })
}

#[cfg(test)]
mod tests;
