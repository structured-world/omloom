//! Turns the field a validator refused into its path in the submitted command.
use super::*;
use api::request::Command as C;

/// Where one command keeps its form values. Validators also examine values the
/// store derives or already holds; those have no place here and stay unlocated.
pub(super) struct FieldPaths {
    /// Path of the message that holds the values.
    parent: &'static str,
    /// Whether the message itself declares the named field.
    declares: fn(&str) -> bool,
    /// The repeated `Field` member and the names submitted in it, in order.
    /// The command is consumed by its handler, so the names are kept here.
    entries: Option<(&'static str, Vec<String>)>,
    /// Facts submitted only inside the address text, as in `192.0.2.1/24 brd 192.0.2.255`.
    /// Their mistakes belong to that text, not to the separate field left empty.
    in_address: [Option<&'static str>; 3],
}

fn facts_in_address(
    address: Option<&str>,
    separate: impl Fn(&str) -> bool,
) -> [Option<&'static str>; 3] {
    let address = address.unwrap_or_default();
    [
        ("prefix_length", address.contains('/')),
        ("zone", address.contains('%')),
        (
            "broadcast",
            address.split_ascii_whitespace().any(|word| word == "brd"),
        ),
    ]
    .map(|(name, written)| (written && !separate(name)).then_some(name))
}

impl FieldPaths {
    pub(super) fn of(command: &C) -> Option<Self> {
        let entries = |parent, member, fields: &[wire::Field]| {
            let names: Vec<String> = fields.iter().map(|field| field.name.clone()).collect();
            let address = fields.iter().find_map(|field| match &field.value {
                Some(field::Value::Text(value)) if field.name == "address" => Some(value.as_str()),
                _ => None,
            });
            Self {
                parent,
                declares: |_| false,
                in_address: facts_in_address(address, |name| names.iter().any(|n| n == name)),
                entries: Some((member, names)),
            }
        };
        let address = |parent, value: &api::Address| Self {
            declares: |name| {
                matches!(
                    name,
                    "address" | "prefix_length" | "meaning" | "zone" | "prefix_name" | "broadcast"
                ) || name.starts_with("allocation.")
            },
            in_address: facts_in_address(value.address.as_deref(), |name| match name {
                "prefix_length" => value.prefix_length.is_some(),
                "zone" => value.zone.is_some(),
                _ => value.broadcast.is_some(),
            }),
            ..entries(parent, "changes", &value.changes)
        };
        let declared = |parent, declares| Self {
            parent,
            declares,
            entries: None,
            in_address: [None; 3],
        };
        Some(match command {
            C::Write(value) => entries("write", "changes", &value.changes),
            C::Create(value) => Self {
                declares: |name| name.starts_with("addresses["),
                ..entries("create", "changes", &value.changes)
            },
            C::Bulk(value) => entries("bulk", "changes", &value.changes),
            C::Address(value) => address("address", value),
            C::PreviewAddress(value) => address("preview_address", value),
            C::PrepareContainerRecording(value) => {
                entries("prepare_container_recording", "fields", &value.fields)
            }
            C::RecordContainer(value) => entries("record_container", "fields", &value.fields),
            C::OwnerRequest(value) => Self {
                declares: |name| name == "change",
                ..entries("owner_request", "arguments", &value.arguments)
            },
            C::Network(_) => declared("network", |name| {
                matches!(
                    name,
                    "name" | "cidr" | "vlan_id" | "vrid" | "link" | "group_name"
                )
            }),
            C::Segment(_) => declared("segment", |name| name == "name"),
            C::PreviewSegment(_) => declared("preview_segment", |name| name == "name"),
            C::Definition(_) => declared("definition", |_| true),
            C::Migration(_) => declared("migration.definition", |_| true),
            C::SaveView(_) => declared("save_view.view", |name| name == "name"),
            C::Responsibility(_) => declared("responsibility", |name| name.starts_with("changes[")),
            C::ExternalAccount(_) => declared("external_account.metadata", |_| true),
            _ => return None,
        })
    }

    pub(super) fn locate(&self, name: &str) -> Option<String> {
        let name = if self.in_address.contains(&Some(name)) {
            "address"
        } else {
            name
        };
        let parent = self.parent;
        if (self.declares)(name) {
            return Some(format!("{parent}.{name}"));
        }
        let (member, names) = self.entries.as_ref()?;
        let index = names.iter().position(|entry| entry == name)?;
        Some(format!("{parent}.{member}[{index}].value"))
    }
}
