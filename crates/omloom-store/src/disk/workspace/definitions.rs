use super::*;
use crate::disk::table::{Column, Table, Type, table};

/// A field an administrator added. Its identifier names the field on resources.
pub(in crate::disk) static DEFINITION: Table = table!(
    "OmFieldDefinition",
    "definition_id",
    |_| Ok(Class::Inventory),
    &[
        Column::new("name", Type::Text).required(),
        Column::new("description", Type::Text).required(),
        Column::new("value_type", Type::Int).required(),
        // In ascending order, so the same set is the same value.
        Column::new("kinds", Type::Ints).required(),
        Column::new("choices", Type::Texts).required(),
        Column::new("searchable", Type::Flag).required(),
        Column::new("retired", Type::Flag).required(),
        Column::new("revision", Type::Int).required(),
        // Moves when stored values change their meaning.
        Column::new("generation", Type::Int).required(),
    ],
);

pub(super) fn definition(p: &Properties) -> Result<api::Definition> {
    let kinds = match p.get("kinds") {
        Some(Value::Array(v)) => v
            .iter()
            .map(|v| {
                v.as_int()
                    .and_then(|n| i32::try_from(n).ok())
                    .ok_or(Error::Corrupt)
            })
            .collect::<Result<Vec<_>>>()?,
        _ => return Err(Error::Corrupt),
    };
    Ok(api::Definition {
        id: string(p, "definition_id")?,
        name: string(p, "name")?,
        description: string(p, "description")?,
        r#type: number(p, "value_type")? as i32,
        kinds,
        choices: read_strings(p, "choices")?,
        searchable: flag(p, "searchable")?,
        revision: number(p, "revision")?,
        retired: flag(p, "retired")?,
        generation: number(p, "generation")?,
    })
}
fn properties(d: &api::Definition) -> Result<Properties> {
    validate_definition(d)?;
    Ok(props([
        ("name", text(&d.name)),
        ("description", text(&d.description)),
        ("value_type", Value::Int(d.r#type.into())),
        ("revision", int(d.revision)?),
        ("generation", int(d.generation)?),
        (
            "kinds",
            Value::Array(d.kinds.iter().map(|n| Value::Int((*n).into())).collect()),
        ),
        ("choices", strings(&d.choices)),
        ("searchable", Value::Bool(d.searchable)),
        ("retired", Value::Bool(d.retired)),
    ]))
}
fn validate_definition(d: &api::Definition) -> Result<()> {
    if d.name.trim().is_empty() {
        return Err(Error::field("name", FieldReason::Required));
    }
    if d.name.len() > 100 {
        return Err(Error::field("name", FieldReason::TooLong { bytes: 100 }));
    }
    if d.description.len() > 1000 {
        return Err(Error::field(
            "description",
            FieldReason::TooLong { bytes: 1000 },
        ));
    }
    if d.kinds.is_empty() {
        return Err(Error::field("kinds", FieldReason::Required));
    }
    if d.kinds.len() > 32 || d.choices.len() > 64 {
        return Err(Error::Invalid);
    }
    let kind = api::FieldType::try_from(d.r#type)
        .map_err(|_| Error::field("type", FieldReason::UnknownChoice))?;
    match (kind, d.choices.is_empty()) {
        (api::FieldType::Choice, true) => {
            return Err(Error::field("choices", FieldReason::Required));
        }
        (api::FieldType::Choice, false) | (_, true) => {}
        (_, false) => return Err(Error::field("choices", FieldReason::NotApplicable)),
    }
    let mut seen = BTreeSet::new();
    for (index, choice) in d.choices.iter().enumerate() {
        let reason = if choice.is_empty() {
            FieldReason::Required
        } else if choice.len() > 160 {
            FieldReason::TooLong { bytes: 160 }
        } else if !seen.insert(choice) {
            FieldReason::Duplicate
        } else {
            continue;
        };
        return Err(Error::field(format!("choices[{index}]"), reason));
    }
    if d.kinds.iter().collect::<BTreeSet<_>>().len() != d.kinds.len() {
        return Err(Error::field("kinds", FieldReason::Duplicate));
    }
    for kind in &d.kinds {
        if wire::AssetKind::try_from(*kind)
            .ok()
            .filter(|k| *k != wire::AssetKind::Unspecified)
            .is_none()
        {
            return Err(Error::field("kinds", FieldReason::UnknownChoice));
        }
    }
    Ok(())
}
pub(super) fn date(s: &str) -> bool {
    if s.len() != 10
        || s.bytes().enumerate().any(|(index, byte)| {
            if index == 4 || index == 7 {
                byte != b'-'
            } else {
                !byte.is_ascii_digit()
            }
        })
    {
        return false;
    }
    let Ok(year) = s[..4].parse::<u32>() else {
        return false;
    };
    let Ok(month) = s[5..7].parse::<u32>() else {
        return false;
    };
    let Ok(day) = s[8..].parse::<u32>() else {
        return false;
    };
    let days = match month {
        4 | 6 | 9 | 11 => 30,
        2 if year % 400 == 0 || (year % 4 == 0 && year % 100 != 0) => 29,
        2 => 28,
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        _ => return false,
    };
    year > 0 && day > 0 && day <= days
}
pub(super) fn validate_value(d: &api::Definition, value: &wire::Field) -> Result<()> {
    use api::FieldType as T;
    let refused = |reason| Err(Error::field(&value.name, reason));
    let Some(submitted) = &value.value else {
        return refused(FieldReason::Required);
    };
    match (
        T::try_from(d.r#type).map_err(|_| Error::Invalid)?,
        submitted,
    ) {
        (_, field::Value::Clear(EXPLICIT_CLEAR))
        | (T::Integer, field::Value::Integer(_))
        | (T::Boolean, field::Value::Flag(_)) => Ok(()),
        (T::Text | T::Date | T::Choice, field::Value::Text(s)) if s.len() > 2048 => {
            refused(FieldReason::TooLong { bytes: 2048 })
        }
        (T::Text, field::Value::Text(_)) => Ok(()),
        (T::Date, field::Value::Text(s)) if date(s) => Ok(()),
        (T::Date, field::Value::Text(_)) => refused(FieldReason::InvalidDate),
        (T::Choice, field::Value::Text(s)) if d.choices.contains(s) => Ok(()),
        (T::Choice, field::Value::Text(_)) => refused(FieldReason::UnknownChoice),
        _ => refused(FieldReason::WrongType),
    }
}
/// The refusal when a field holds nothing, or a value of another type.
fn mistyped(value: &wire::Field) -> Error {
    Error::field(
        &value.name,
        if value.value.is_none() {
            FieldReason::Required
        } else {
            FieldReason::WrongType
        },
    )
}
fn convert(
    value: &wire::Field,
    next: &api::Definition,
    rules: &[api::Conversion],
    automatic: bool,
) -> Result<wire::Field> {
    if let Some(rule) = rules.iter().find(|rule| rule.from.as_ref() == Some(value)) {
        let replacement = rule.to.as_ref().ok_or(Error::Invalid)?;
        if replacement.name != value.name {
            return Err(Error::Invalid);
        }
        validate_value(next, replacement)?;
        return Ok(replacement.clone());
    }
    if validate_value(next, value).is_ok() {
        return Ok(value.clone());
    }
    if !automatic {
        return Err(Error::Invalid);
    }
    let converted = match (
        value.value.as_ref().ok_or(Error::Invalid)?,
        api::FieldType::try_from(next.r#type).map_err(|_| Error::Invalid)?,
    ) {
        (field::Value::Integer(n), api::FieldType::Text) => field::Value::Text(n.to_string()),
        (field::Value::Flag(b), api::FieldType::Text) => field::Value::Text(b.to_string()),
        (field::Value::Text(s), api::FieldType::Integer) => {
            field::Value::Integer(s.parse().map_err(|_| Error::Invalid)?)
        }
        (field::Value::Text(s), api::FieldType::Boolean) if s == "true" || s == "false" => {
            field::Value::Flag(s == "true")
        }
        (
            field::Value::Text(s),
            api::FieldType::Text | api::FieldType::Date | api::FieldType::Choice,
        ) => field::Value::Text(s.clone()),
        _ => return Err(Error::Invalid),
    };
    let output = wire::Field {
        name: value.name.clone(),
        value: Some(converted),
    };
    validate_value(next, &output)?;
    Ok(output)
}

impl Tx<'_> {
    pub(super) fn workspace_definitions(&self, context: &Context) -> Result<Vec<api::Definition>> {
        self.all(&DEFINITION, MAX_DEFINITIONS)?
            .iter()
            .map(definition)
            .filter(|r| match r {
                Err(_) => true,
                Ok(d) => {
                    context.schema_admin || context.grants.iter().any(|g| g.read.contains(&d.id))
                }
            })
            .collect()
    }
}
impl Store {
    pub(super) fn workspace_definitions(&self, context: &Context) -> Result<Vec<api::Definition>> {
        let tx = self.begin()?;
        let definitions = tx.workspace_definitions(context)?;
        tx.commit()?;
        Ok(definitions)
    }

    pub(super) fn workspace_definition(
        &self,
        context: &Context,
        mut d: api::Definition,
        now: u64,
    ) -> Result<api::Reply> {
        context.admin()?;
        validate_definition(&d)?;
        d.kinds.sort_unstable();
        let mut tx = self.begin()?;
        let old = if d.id.is_empty() {
            if d.revision != 0 {
                return Err(Error::Invalid);
            }
            d.id = AuthorityId::generate().to_string();
            None
        } else {
            d.id.parse::<AuthorityId>().map_err(|_| Error::Invalid)?;
            Some(tx.find(&DEFINITION, &d.id)?.ok_or(Error::Missing)?)
        };
        if let Some(row) = &old {
            let previous = definition(row)?;
            d.generation = previous.generation;
            if d.revision != previous.revision {
                return Err(Error::Conflict);
            }
            if previous.r#type != d.r#type
                || previous.kinds != d.kinds
                || previous.choices != d.choices
            {
                return Err(Error::Conflict);
            }
            if previous == d {
                return Ok(mutation(tx.commit()?, Vec::new()));
            }
        } else {
            d.generation = 1;
        }
        d.revision = d.revision.checked_add(1).ok_or(Error::Limit)?;
        tx.require_definition_capacity(&d)?;
        tx.save_against(&DEFINITION, &d.id, properties(&d)?, old.as_ref())?;
        tx.audit(
            &format!("definition/{}", d.id),
            &context.actor,
            "definition.accepted",
            d.revision,
            now,
        )?;
        tx.commit()?;
        Ok(reply(api::reply::Result::Definitions(api::Definitions {
            items: vec![d],
        })))
    }

    pub(super) fn workspace_migration(
        &self,
        context: &Context,
        migration: api::Migration,
        now: u64,
    ) -> Result<api::Reply> {
        context.admin()?;
        let mut next = migration.definition.ok_or(Error::Invalid)?;
        validate_definition(&next)?;
        next.kinds.sort_unstable();
        if migration.conversions.len() > 128 {
            return Err(Error::Limit);
        }
        let mut tx = self.begin()?;
        if number(&tx.root, "revision")? != migration.expected {
            return Err(Error::Conflict);
        }
        let old = tx.find(&DEFINITION, &next.id)?.ok_or(Error::Missing)?;
        let previous = definition(&old)?;
        next.generation = previous.generation;
        let meaning_changed = next.r#type != previous.r#type
            || next.kinds != previous.kinds
            || next.choices != previous.choices;
        if next.revision != previous.revision {
            return Err(Error::Conflict);
        }
        // One bounded atomic migration. Failure/crash leaves definition and values
        // together on their prior generation, requiring no application history.
        let values = tx.query("MATCH (n:OmRow {layer:'intent'}) WHERE n.field=$field RETURN properties(n) AS p LIMIT 10001", params([("field", text(&next.id))]))?;
        if values.len() > 10_000 {
            return Err(Error::Limit);
        }
        let mut staged = Vec::with_capacity(values.len());
        let mut bytes = 0usize;
        let mut preview = api::MigrationPreview {
            revision: migration.expected,
            affected: values.len() as u64,
            ..Default::default()
        };
        for row in &values {
            let parent = string(row, "parent")?;
            let asset = tx.get(&parent)?.ok_or(Error::Corrupt)?;
            let target = super::super::target(&asset)?;
            let kind = number(&asset, "kind")? as i32;
            if !context.field(target, kind, &next.id, false)
                || !context.field(target, kind, &next.id, true)
            {
                return Err(Error::Denied);
            }
            let value = super::super::inventory::read_field(row)?;
            let applicable = next.kinds.contains(&kind);
            let replacement = if !applicable && migration.remove_inapplicable {
                preview.removed += 1;
                None
            } else {
                let converted = if applicable {
                    convert(
                        &value,
                        &next,
                        &migration.conversions,
                        migration.convert_types,
                    )
                } else {
                    Err(Error::Invalid)
                };
                match converted {
                    Ok(value) => Some(value),
                    Err(Error::Invalid | Error::InvalidField(_)) => {
                        preview.invalid += 1;
                        if preview.issues.len() < 32 {
                            preview.issues.push(api::MigrationIssue {
                                target: Some(target_wire(target)),
                                value: Some(value),
                                diagnostic: if applicable {
                                    "Repair this value or supply an explicit valid conversion.".into()
                                } else {
                                    "This resource kind is excluded. Explicitly review removal or retain its applicability.".into()
                                },
                            });
                        }
                        None
                    }
                    Err(error) => return Err(error),
                }
            };
            bytes = bytes
                .checked_add(replacement.as_ref().map_or(0, Message::encoded_len) + 512)
                .ok_or(Error::Limit)?;
            if bytes > 8 * 1_048_576 {
                return Err(Error::Limit);
            }
            staged.push(replacement);
        }
        let affected = staged.len() as u64;
        if !migration.apply {
            tx.commit()?;
            return Ok(reply(api::reply::Result::MigrationPreview(preview)));
        }
        if preview.invalid != 0 {
            return Err(Error::Invalid);
        }
        if next == previous
            && values.iter().zip(&staged).all(|(row, value)| {
                value
                    .as_ref()
                    .is_some_and(|value| super::super::inventory::field_matches(value, row))
            })
        {
            return Ok(reply(api::reply::Result::Mutation(api::Mutation {
                revision: tx.commit()?,
                targets: Vec::new(),
                affected,
            })));
        }
        if migration.apply {
            if meaning_changed {
                next.generation = previous.generation.checked_add(1).ok_or(Error::Limit)?;
            }
            next.revision = next.revision.checked_add(1).ok_or(Error::Limit)?;
            tx.require_definition_capacity(&next)?;
            for (row, value) in values.iter().zip(&staged) {
                let changed = if let Some(value) = value {
                    let mut data = super::super::inventory::field_props(value)?;
                    data.extend(props([
                        ("layer", text("intent")),
                        ("authority", text(string(row, "authority")?)),
                    ]));
                    tx.put_against(
                        &string(row, "key")?,
                        &string(row, "parent")?,
                        Class::Inventory,
                        data,
                        Some(row),
                    )?
                } else {
                    tx.delete(&string(row, "key")?)?;
                    true
                };
                let parent = string(row, "parent")?;
                let asset = tx.get(&parent)?.ok_or(Error::Corrupt)?;
                if changed || meaning_changed {
                    tx.workspace_advance(
                        super::super::target(&asset)?,
                        &context.actor,
                        "definition.value-migrated",
                        now,
                    )?;
                }
            }
            tx.save_against(&DEFINITION, &next.id, properties(&next)?, Some(&old))?;
            tx.audit(
                &format!("definition/{}", next.id),
                &context.actor,
                "definition.migrated",
                next.revision,
                now,
            )?;
        }
        Ok(reply(api::reply::Result::Mutation(api::Mutation {
            revision: tx.commit()?,
            targets: Vec::new(),
            affected,
        })))
    }

    /// Reclaims only retired definitions with no current values. UUIDs are never
    /// accepted for creation, so removing an unused definition cannot reuse it.
    /// Pass the returned cursor to continue; absence starts a new bounded pass.
    pub fn workspace_cleanup_definitions(
        &self,
        limit: u16,
        after: Option<&str>,
    ) -> Result<Cleanup> {
        if limit == 0 || limit > 32 {
            return Err(Error::Invalid);
        }
        if let Some(cursor) = after {
            cursor.parse::<AuthorityId>().map_err(|_| Error::Invalid)?;
        }
        let mut tx = self.begin()?;
        let mut rows = tx.query("MATCH (n:OmFieldDefinition) WHERE n.retired=true AND ($after IS NULL OR n.definition_id>$after) RETURN properties(n) AS p ORDER BY n.definition_id LIMIT $limit", params([("after", after.map(text).unwrap_or(Value::Null)), ("limit", int(u64::from(limit)+1)?)]))?;
        let cursor = if rows.len() > usize::from(limit) {
            rows.truncate(usize::from(limit));
            Some(string(rows.last().ok_or(Error::Corrupt)?, "definition_id")?)
        } else {
            None
        };
        let mut removed = 0;
        let mut pinned = 0;
        for row in rows {
            let id = string(&row, "definition_id")?;
            let current = tx.query(
                "MATCH (n:OmRow) WHERE n.field=$field RETURN properties(n) AS p LIMIT 1",
                params([("field", text(&id))]),
            )?;
            if current.is_empty() {
                tx.remove_against(&DEFINITION, &id, &row)?;
                removed += 1;
            } else {
                pinned += 1;
            }
        }
        tx.commit()?;
        Ok(Cleanup {
            removed,
            pinned,
            cursor,
        })
    }
}

impl Tx<'_> {
    fn require_definition_capacity(&self, next: &api::Definition) -> Result<()> {
        let size = next.encoded_len();
        let mut bytes = 1 + prost::length_delimiter_len(size) + size;
        let mut count = 1;
        // Check the unfiltered schema in the mutation transaction, so every authorized
        // subset fits the transport without adding counters or work to metadata reads.
        let rows = self.all(&DEFINITION, MAX_DEFINITIONS)?;
        for row in &rows {
            if row.get("definition_id").and_then(Value::as_str) == Some(next.id.as_str()) {
                continue;
            }
            count += 1;
            let size = definition(row)?.encoded_len();
            bytes += 1 + prost::length_delimiter_len(size) + size;
            if count > MAX_DEFINITIONS || bytes > MAX_REPLY_BYTES {
                return Err(Error::Limit);
            }
        }
        // Definitions is field 5 of Reply; both message tags occupy one byte.
        if 1 + prost::length_delimiter_len(bytes) + bytes > MAX_REPLY_BYTES {
            return Err(Error::Limit);
        }
        Ok(())
    }
    pub(super) fn validate_field(&self, kind: i32, value: &wire::Field) -> Result<()> {
        if value.name.len() > 100 {
            return Err(Error::Invalid);
        }
        let refused = |reason| Err(Error::field(&value.name, reason));
        if omloom_contracts::equipment::FIELDS.contains(&value.name.as_str())
            && (matches!(
                wire::AssetKind::try_from(kind),
                Ok(wire::AssetKind::Device | wire::AssetKind::PhysicalComponent)
            ) || !software::fields(
                wire::AssetKind::try_from(kind).map_err(|_| Error::Invalid)?,
            )
            .contains(&value.name.as_str()))
        {
            if !matches!(
                wire::AssetKind::try_from(kind),
                Ok(wire::AssetKind::Device | wire::AssetKind::PhysicalComponent)
            ) {
                return refused(FieldReason::NotApplicable);
            }
            return match value.value.as_ref() {
                Some(field::Value::Equipment(v)) => {
                    omloom_contracts::equipment::validate_field(&value.name, v)
                        .or_else(|_| refused(FieldReason::InvalidClaim))
                }
                Some(field::Value::Text(s))
                    if !matches!(
                        value.name.as_str(),
                        "drive_bays" | "height" | "width" | "depth" | "weight" | "power_rating"
                    ) =>
                {
                    let max = if value.name == "model" { 512 } else { 160 };
                    responsibility::bounded_value(&value.name, s, max)
                }
                Some(field::Value::Integer(n)) if value.name == "drive_bays" => {
                    if *n >= 0 {
                        Ok(())
                    } else {
                        refused(FieldReason::Negative)
                    }
                }
                Some(field::Value::Clear(EXPLICIT_CLEAR)) => Ok(()),
                _ => Err(mistyped(value)),
            };
        }
        if software::known_field(&value.name) {
            return software::validate_field(kind, value);
        }
        match value.name.as_str() {
            "cpu_model" | "logical_cpus" | "visible_memory_bytes" => {
                if kind != wire::AssetKind::SoftwareInstallation as i32 {
                    return refused(FieldReason::NotApplicable);
                }
                match (value.name.as_str(), value.value.as_ref()) {
                    ("cpu_model", Some(field::Value::Text(v))) => {
                        responsibility::bounded_value(&value.name, v, 512)
                    }
                    ("logical_cpus" | "visible_memory_bytes", Some(field::Value::Integer(v))) => {
                        if *v > 0 {
                            Ok(())
                        } else {
                            refused(FieldReason::NotPositive)
                        }
                    }
                    (_, Some(field::Value::Clear(EXPLICIT_CLEAR))) => Ok(()),
                    _ => Err(mistyped(value)),
                }
            }
            "dns_name" if kind == wire::AssetKind::Domain as i32 => match value.value.as_ref() {
                Some(field::Value::Text(name)) => typed_values::dns_name(&value.name, name),
                Some(field::Value::Clear(EXPLICIT_CLEAR)) => Ok(()),
                _ => Err(mistyped(value)),
            },
            "vlan_tag" if kind != wire::AssetKind::AddressReference as i32 => {
                refused(FieldReason::NotApplicable)
            }
            "vlan_tag" => match value.value.as_ref() {
                Some(field::Value::Integer(1..=4094) | field::Value::Clear(EXPLICIT_CLEAR)) => {
                    Ok(())
                }
                Some(field::Value::Integer(_)) => refused(network::VLAN_RANGE),
                _ => Err(mistyped(value)),
            },
            "virtualization_role" => {
                // Existing on-disk device fields may be explicitly retired, never reassigned.
                if kind == wire::AssetKind::Device as i32
                    && matches!(value.value, Some(field::Value::Clear(EXPLICIT_CLEAR)))
                {
                    return Ok(());
                }
                if kind != wire::AssetKind::SoftwareInstallation as i32 {
                    return refused(FieldReason::NotApplicable);
                }
                match value.value.as_ref() {
                    Some(field::Value::Text(s))
                        if matches!(
                            api::VirtualizationRole::from_str_name(s),
                            Some(
                                api::VirtualizationRole::Hypervisor
                                    | api::VirtualizationRole::NotHypervisor
                            )
                        ) =>
                    {
                        Ok(())
                    }
                    Some(field::Value::Clear(EXPLICIT_CLEAR)) => Ok(()),
                    Some(field::Value::Text(_)) => refused(FieldReason::UnknownChoice),
                    _ => Err(mistyped(value)),
                }
            }
            "serial"
                if !matches!(
                    wire::AssetKind::try_from(kind),
                    Ok(wire::AssetKind::Device
                        | wire::AssetKind::Rack
                        | wire::AssetKind::Port
                        | wire::AssetKind::Cable)
                        | Ok(wire::AssetKind::PhysicalComponent)
                ) =>
            {
                refused(FieldReason::NotApplicable)
            }
            "name" | "serial" if kind == wire::AssetKind::AddressReference as i32 => {
                refused(FieldReason::NotApplicable)
            }
            "address" | "prefix_length" | "meaning" | "zone" | "binding" | "broadcast"
            | "prefix" | "create_prefix" | "prefix_name"
                if kind == wire::AssetKind::AddressReference as i32 =>
            {
                match (value.name.as_str(), value.value.as_ref()) {
                    ("address", Some(field::Value::Text(s))) => {
                        let mut address = api::Address {
                            address: Some(s.clone()),
                            ..Default::default()
                        };
                        addresses::knowledge::parse_input(&mut address)
                    }
                    ("broadcast", Some(field::Value::Text(s))) => {
                        if s.parse::<std::net::Ipv4Addr>().is_ok() {
                            Ok(())
                        } else {
                            refused(FieldReason::InvalidBroadcast)
                        }
                    }
                    ("prefix" | "binding", Some(field::Value::Text(s))) => {
                        if network::groups::reference(s).is_ok() {
                            Ok(())
                        } else {
                            refused(FieldReason::InvalidReference)
                        }
                    }
                    ("create_prefix", Some(field::Value::Flag(_))) => Ok(()),
                    ("prefix_name", Some(field::Value::Text(s))) => {
                        if s.is_empty() {
                            Ok(())
                        } else if s.len() > 160 {
                            refused(FieldReason::TooLong { bytes: 160 })
                        } else if s.chars().any(char::is_control) {
                            refused(FieldReason::ControlCharacters)
                        } else {
                            Ok(())
                        }
                    }
                    ("prefix_length", Some(field::Value::Integer(0..=128))) => Ok(()),
                    ("prefix_length", Some(field::Value::Integer(_))) => {
                        refused(FieldReason::OutOfRange {
                            least: 0,
                            most: 128,
                        })
                    }
                    ("meaning", Some(field::Value::Text(s))) => {
                        if api::AddressMeaning::from_str_name(s).is_some() {
                            Ok(())
                        } else {
                            refused(FieldReason::UnknownChoice)
                        }
                    }
                    ("zone", Some(field::Value::Text(s))) => {
                        if !s.is_empty() && s.len() <= 64 && !s.chars().any(char::is_control) {
                            Ok(())
                        } else {
                            refused(FieldReason::InvalidZone)
                        }
                    }
                    (
                        "prefix_length" | "zone" | "binding" | "broadcast" | "prefix",
                        Some(field::Value::Clear(EXPLICIT_CLEAR)),
                    ) => Ok(()),
                    _ => Err(mistyped(value)),
                }
            }
            "cidr" if kind == wire::AssetKind::Prefix as i32 => match &value.value {
                Some(field::Value::Text(s)) => {
                    if s.len() <= 64 && s.parse::<ipnet::IpNet>().is_ok() {
                        Ok(())
                    } else {
                        refused(FieldReason::InvalidCidr)
                    }
                }
                _ => Err(mistyped(value)),
            },
            "address_space" if kind == wire::AssetKind::Prefix as i32 => match &value.value {
                Some(field::Value::Text(s)) => {
                    if network::groups::reference(s).is_ok() {
                        Ok(())
                    } else {
                        refused(FieldReason::InvalidReference)
                    }
                }
                _ => Err(mistyped(value)),
            },
            "name" | "description" | "serial" => match value.value.as_ref() {
                Some(field::Value::Text(s)) => {
                    let named = value.name == "name";
                    let max = if named { 160 } else { 2048 };
                    if named && s.trim().is_empty() {
                        refused(FieldReason::Required)
                    } else if s.len() > max {
                        refused(FieldReason::TooLong { bytes: max })
                    } else {
                        Ok(())
                    }
                }
                Some(field::Value::Clear(EXPLICIT_CLEAR)) => {
                    if value.name != "name" || kind == wire::AssetKind::Prefix as i32 {
                        Ok(())
                    } else {
                        refused(FieldReason::Required)
                    }
                }
                _ => Err(mistyped(value)),
            },
            _ => {
                value
                    .name
                    .parse::<AuthorityId>()
                    .map_err(|_| Error::Invalid)?;
                let row = self
                    .find(&DEFINITION, &value.name)?
                    .ok_or(Error::Incomplete)?;
                let d = definition(&row)?;
                if d.retired || !d.kinds.contains(&kind) {
                    return Err(Error::Incomplete);
                }
                validate_value(&d, value)
            }
        }
    }
}
