//! Accepted values of fields an administrator defined. The built-in ones are
//! properties of the resource itself; these follow their definition, which can
//! change type or retire while the resource stays as it is.
use super::{
    Error, Properties, Result, Tx, number, params, resource,
    stored::{self, ASSET_ID},
    string,
    table::{Column, Table, Type, table},
    text, value,
};
use crate::Class;
use coordinode_core::graph::types::Value;
use omloom_contracts::{
    ids::{AssetId, AssetRef, AuthorityId},
    wire,
};
use std::collections::{BTreeMap, BTreeSet};

#[cfg(test)]
mod tests;

const DEFINITION_ID: Column = Column::new("definition_id", Type::Text)
    .required()
    .indexed();

pub(in crate::disk) static CUSTOM_VALUE: Table = table!(
    "OmCustomValue",
    "value_id",
    |_| Ok(Class::Inventory),
    &[
        ASSET_ID.indexed(),
        DEFINITION_ID,
        Column::new("authority", Type::Text).required(),
        value::TEXT,
        value::INTEGER,
        value::FLAG,
    ],
);

fn value_id(asset: AssetId, definition: &str) -> String {
    format!("{asset}/{definition}")
}

pub(in crate::disk) fn read(row: &Properties) -> Result<wire::IntendedField> {
    Ok(wire::IntendedField {
        field: Some(value::read_as(string(row, DEFINITION_ID.name)?, row)?),
        authority_id: string(row, "authority")?,
    })
}

/// The resource the value was accepted for.
pub(in crate::disk) fn owner(row: &Properties) -> Result<AssetId> {
    string(row, ASSET_ID.name)?
        .parse()
        .map_err(|_| Error::Corrupt)
}

impl Tx<'_> {
    /// Puts another value of the same field in place of a stored one, under the
    /// authority that accepted it, or withdraws it.
    pub(in crate::disk) fn replace_custom_value(
        &mut self,
        old: &Properties,
        next: Option<&wire::Field>,
    ) -> Result<bool> {
        let id = string(old, CUSTOM_VALUE.key)?;
        let Some(next) = next else {
            self.remove_against(&CUSTOM_VALUE, &id, old)?;
            return Ok(true);
        };
        let mut data = value::claim(next.value.as_ref().ok_or(Error::Invalid)?)?;
        for name in [ASSET_ID.name, DEFINITION_ID.name, "authority"] {
            data.insert(name.into(), text(string(old, name)?));
        }
        self.save_against(&CUSTOM_VALUE, &id, data, Some(old))
    }

    fn custom_value(&self, asset: AssetId, definition: &str) -> Result<Option<Properties>> {
        self.find(&CUSTOM_VALUE, &value_id(asset, definition))
    }

    pub(in crate::disk) fn custom_values(&self, asset: AssetId) -> Result<Vec<Properties>> {
        self.find_by(&CUSTOM_VALUE, &ASSET_ID.indexed(), asset.to_string())
    }

    /// Resources holding a value of one definition, at most `limit` and one more.
    pub(in crate::disk) fn values_of_definition(
        &self,
        definition: &str,
        limit: usize,
    ) -> Result<Vec<Properties>> {
        self.query(
            &format!(
                "MATCH (n:OmCustomValue {{definition_id:$definition}}) RETURN properties(n) AS p LIMIT {}",
                limit + 1
            ),
            params([("definition", text(definition))]),
        )
    }

    /// The values accepted for a resource the caller asks for, in the order of `accepted`.
    pub(in crate::disk) fn accepted_fields(
        &self,
        target: AssetRef,
        row: &Properties,
        include: impl Fn(&str) -> bool,
    ) -> Result<Vec<wire::IntendedField>> {
        accepted(row, &self.custom_values(target.asset)?, include)
    }

    /// Accepted values of chosen fields, each asked for by resource and field name.
    /// `rows` holds the resources by their identity.
    pub(in crate::disk) fn accepted_selected(
        &self,
        rows: &BTreeMap<String, Properties>,
        wanted: BTreeSet<(String, String)>,
    ) -> Result<BTreeMap<(String, String), wire::IntendedField>> {
        let mut accepted = BTreeMap::new();
        let mut defined = BTreeMap::new();
        for (asset, name) in wanted {
            let row = rows.get(&asset).ok_or(Error::Missing)?;
            match resource::of_row(row)?.value(&name) {
                Some(value) => {
                    if let Some(value) = value.read(row)? {
                        accepted.insert((asset, name), value);
                    }
                }
                None => {
                    defined.insert(format!("{asset}/{name}"), (asset, name));
                }
            }
        }
        if !defined.is_empty() {
            for row in self.query(
                "UNWIND $ids AS id MATCH (n:OmCustomValue {value_id:id}) RETURN properties(n) AS p",
                params([("ids", Value::Array(defined.keys().map(text).collect()))]),
            )? {
                let id = string(&row, CUSTOM_VALUE.key)?;
                let wanted = defined.remove(&id).ok_or(Error::Corrupt)?;
                accepted.insert(wanted, read(&row)?);
            }
        }
        Ok(accepted)
    }

    /// Accepted values of the chosen fields for each of the resources, in the order of
    /// both lists. `readable` answers for a resource, its kind and a field; a value it
    /// refuses is never decoded.
    pub(in crate::disk) fn accepted_columns(
        &self,
        rows: &[Properties],
        columns: &[String],
        readable: impl Fn(AssetRef, i32, &str) -> bool,
    ) -> Result<Vec<Vec<wire::Field>>> {
        let defined: Vec<_> = columns
            .iter()
            .filter(|name| name.parse::<AuthorityId>().is_ok())
            .collect();
        let mut custom = BTreeMap::new();
        if !defined.is_empty() && !rows.is_empty() {
            let mut ids = Vec::with_capacity(rows.len() * defined.len());
            for row in rows {
                let asset = owner(row)?;
                ids.extend(defined.iter().map(|name| text(value_id(asset, name))));
            }
            let values = self.query(
                "UNWIND $ids AS id MATCH (n:OmCustomValue {value_id:id}) RETURN properties(n) AS p",
                params([("ids", Value::Array(ids))]),
            )?;
            for value in values {
                custom.insert(string(&value, CUSTOM_VALUE.key)?, value);
            }
        }
        rows.iter()
            .map(|row| {
                let resource = resource::of_row(row)?;
                let target = stored::resource(row)?;
                let kind = i32::try_from(number(row, "kind")?).map_err(|_| Error::Corrupt)?;
                let mut fields = Vec::with_capacity(columns.len());
                for name in columns {
                    if !readable(target, kind, name) {
                        continue;
                    }
                    let accepted = match resource.value(name) {
                        Some(value) => value.read(row)?,
                        None => custom
                            .remove(&value_id(target.asset, name))
                            .as_ref()
                            .map(read)
                            .transpose()?,
                    };
                    fields.extend(accepted.and_then(|accepted| accepted.field));
                }
                Ok(fields)
            })
            .collect()
    }

    /// The accepted value of one field, whether built in or defined later.
    pub(in crate::disk) fn accepted_field(
        &self,
        target: AssetRef,
        row: &Properties,
        name: &str,
    ) -> Result<Option<wire::IntendedField>> {
        match resource::of_row(row)?.value(name) {
            Some(value) => value.read(row),
            None => self
                .custom_value(target.asset, name)?
                .as_ref()
                .map(read)
                .transpose(),
        }
    }

    /// Accepts a value. A built-in one is put into `row`, which the caller
    /// stores; any other belongs to a definition and is stored here. `false`
    /// means the same value was already accepted under the same authority.
    pub(in crate::disk) fn accept_field(
        &mut self,
        target: AssetRef,
        row: &mut Properties,
        field: &wire::Field,
        authority: &str,
    ) -> Result<bool> {
        let accepted = field.value.as_ref().ok_or(Error::Invalid)?;
        if let Some(value) = resource::of_row(row)?.value(&field.name) {
            return value.store(row, accepted, authority);
        }
        field
            .name
            .parse::<AuthorityId>()
            .map_err(|_| Error::Invalid)?;
        let mut data = value::claim(accepted)?;
        data.insert(ASSET_ID.name.into(), text(target.asset.to_string()));
        data.insert(DEFINITION_ID.name.into(), text(&field.name));
        data.insert("authority".into(), text(authority));
        self.save(&CUSTOM_VALUE, &value_id(target.asset, &field.name), data)
    }

    /// Withdraws every accepted value the resource has under a name not kept.
    pub(in crate::disk) fn withdraw_fields(
        &mut self,
        target: AssetRef,
        row: &mut Properties,
        keep: impl Fn(&str) -> bool,
    ) -> Result<bool> {
        let mut changed = false;
        for value in resource::of_row(row)?.values() {
            if row.contains_key(value.authority) && !keep(value.name) {
                value.withdraw(row);
                changed = true;
            }
        }
        for value in self.custom_values(target.asset)? {
            if !keep(&string(&value, DEFINITION_ID.name)?) {
                let id = string(&value, CUSTOM_VALUE.key)?;
                self.remove_against(&CUSTOM_VALUE, &id, &value)?;
                changed = true;
            }
        }
        Ok(changed)
    }
}

/// Accepted values of a stored resource: the built-in ones in the order its kind declares
/// them, which starts with the name, then `custom`, its values of defined fields, by
/// definition. One the caller does not ask for is never decoded.
pub(in crate::disk) fn accepted(
    row: &Properties,
    custom: &[Properties],
    include: impl Fn(&str) -> bool,
) -> Result<Vec<wire::IntendedField>> {
    fn name(field: &wire::IntendedField) -> Option<&str> {
        field.field.as_ref().map(|field| field.name.as_str())
    }
    let mut fields = resource::accepted_values(row, &include)?;
    let built_in = fields.len();
    for value in custom {
        let definition = value.get(DEFINITION_ID.name).and_then(Value::as_str);
        if include(definition.ok_or(Error::Corrupt)?) {
            fields.push(read(value)?);
        }
    }
    fields[built_in..].sort_by(|a, b| name(a).cmp(&name(b)));
    Ok(fields)
}
