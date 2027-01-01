//! What one stored node type holds. Every record family declares its own table;
//! nothing here knows which families exist.
use super::{Error, Properties, Result};
use crate::Class;
use coordinode_core::{
    graph::types::Value,
    schema::definition::{ConstraintKind, LabelSchema, PropertyDef, PropertyType, SchemaMode},
};
use coordinode_embed::{Intent, LabelDeclaration, PackageConstraint};

/// The common type of every resource kind.
pub(in crate::disk) const ASSET: &str = "OmAsset";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::disk) enum Type {
    Text,
    Int,
    Flag,
    Bytes,
    Texts,
    Ints,
}

impl Type {
    fn property(self) -> PropertyType {
        match self {
            Self::Text => PropertyType::String,
            Self::Int => PropertyType::Int,
            Self::Flag => PropertyType::Bool,
            Self::Bytes => PropertyType::Binary,
            Self::Texts => PropertyType::Array(Box::new(PropertyType::String)),
            Self::Ints => PropertyType::Array(Box::new(PropertyType::Int)),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(in crate::disk) struct Column {
    pub(in crate::disk) name: &'static str,
    pub(in crate::disk) kind: Type,
    required: bool,
    indexed: bool,
    /// Charged at this width whatever the value holds, so a later owner of the
    /// record is never refused for a longer name.
    reserved: Option<u64>,
}

impl Column {
    pub(in crate::disk) const fn new(name: &'static str, kind: Type) -> Self {
        Self {
            name,
            kind,
            required: false,
            indexed: false,
            reserved: None,
        }
    }
    pub(in crate::disk) const fn required(mut self) -> Self {
        self.required = true;
        self
    }
    pub(in crate::disk) const fn indexed(mut self) -> Self {
        self.indexed = true;
        self
    }
    pub(in crate::disk) const fn reserving(mut self, bytes: u64) -> Self {
        self.reserved = Some(bytes);
        self
    }
    pub(in crate::disk) const fn is_indexed(&self) -> bool {
        self.indexed
    }
    pub(in crate::disk) fn definition(&self) -> PropertyDef {
        let definition = PropertyDef::new(self.name, self.kind.property());
        if self.required {
            definition.not_null()
        } else {
            definition
        }
    }
}

/// One strict node type. Its key is a property with a meaning of its own, unique
/// within the type.
#[derive(Debug)]
pub(in crate::disk) struct Table {
    pub(in crate::disk) label: &'static str,
    pub(in crate::disk) key: &'static str,
    /// The budget a record is admitted to. Most families have one; an operation
    /// moves from pending work to retained detail when it settles.
    pub(in crate::disk) class: fn(&Properties) -> Result<Class>,
    /// In groups, so that types holding the same facts declare them once.
    pub(in crate::disk) columns: &'static [&'static [Column]],
    pub(in crate::disk) statements: Statements,
}

/// Statements over one existing record, complete at compile time.
#[derive(Debug)]
pub(in crate::disk) struct Statements {
    pub(in crate::disk) find: &'static str,
    pub(in crate::disk) replace: &'static str,
    pub(in crate::disk) remove: &'static str,
}

/// Declares a [`Table`]: its type, its key, the class of its records, its columns in
/// one or more groups.
macro_rules! table {
    ($label:literal, $key:literal, $class:expr, $($columns:expr),+ $(,)?) => {
        $crate::disk::table::Table {
            label: $label,
            key: $key,
            class: $class,
            columns: &[$($columns),+],
            statements: $crate::disk::table::Statements {
                find: concat!(
                    "MATCH (n:",
                    $label,
                    " {",
                    $key,
                    ":$key}) RETURN properties(n) AS p"
                ),
                replace: concat!("MATCH (n:", $label, " {", $key, ":$key}) SET n = $p"),
                remove: concat!("MATCH (n:", $label, " {", $key, ":$key}) DELETE n"),
            },
        }
    };
}
pub(in crate::disk) use table;

impl Table {
    pub(in crate::disk) fn columns(&self) -> impl Iterator<Item = &'static Column> + use<> {
        self.columns.iter().copied().flatten()
    }

    pub(in crate::disk) fn declaration(&self) -> LabelDeclaration {
        let mut schema = LabelSchema::new_node_id(self.label);
        schema.set_mode(SchemaMode::Strict);
        schema.add_property(PropertyDef::new(self.key, PropertyType::String).not_null());
        for column in self.columns() {
            schema.add_property(column.definition());
        }
        LabelDeclaration {
            schema,
            intent: Intent::Ensure,
        }
    }

    /// Creates a record with the properties it has. The engine checks required
    /// properties at `CREATE` itself and takes no map parameter there, so they
    /// are spelled out and bound one by one, each under its own name.
    pub(in crate::disk) fn creation(&self, row: &Properties) -> String {
        let mut statement = format!("CREATE (:{} {{", self.label);
        let mut separator = "";
        for name in row.keys() {
            statement.extend([separator, name, ":$", name]);
            separator = ",";
        }
        statement.push_str("})");
        statement
    }

    pub(in crate::disk) fn unique(&self) -> PackageConstraint {
        unique(self.label, self.key)
    }

    /// The secondary indexes its readers filter by.
    pub(in crate::disk) fn indexes(&self) -> impl Iterator<Item = Index> + '_ {
        self.columns()
            .filter(|column| column.indexed)
            .map(|column| Index::new(self.label, column.name))
    }

    /// Admission charge of one record. It is a function of the stored values,
    /// so the record carries no accounting of its own.
    pub(in crate::disk) fn charge(&self, row: &Properties) -> Result<u64> {
        charge(row, |name| {
            self.columns()
                .find(|column| column.name == name)
                .and_then(|column| column.reserved)
        })
    }
}

pub(in crate::disk) fn unique(label: &str, property: &str) -> PackageConstraint {
    PackageConstraint {
        name: Some(format!("{label}_{property}").to_lowercase()),
        label: label.into(),
        properties: vec![property.into()],
        kind: ConstraintKind::Unique,
        scope: None,
        on_duplicate_rename: None,
    }
}

/// A secondary index over one property; the engine answers only equality with it.
#[derive(Debug)]
pub(in crate::disk) struct Index {
    pub(in crate::disk) name: String,
    label: &'static str,
    property: &'static str,
}

impl Index {
    pub(in crate::disk) fn new(label: &'static str, property: &'static str) -> Self {
        Self {
            name: format!("{label}_{property}").to_lowercase(),
            label,
            property,
        }
    }
    pub(in crate::disk) fn statement(&self) -> String {
        format!(
            "CREATE INDEX {} ON :{}({})",
            self.name, self.label, self.property
        )
    }
    /// Finds nothing and makes the engine use the index once.
    pub(in crate::disk) fn probe(&self) -> String {
        format!(
            "MATCH (n:{} {{{}:$value}}) RETURN n.{} AS value LIMIT 1",
            self.label, self.property, self.property
        )
    }
}

/// Upper estimate of the engine's own bytes around a record and around a value.
const RECORD: u64 = 128;
const PROPERTY: u64 = 64;
const SCALAR: u64 = 16;

pub(in crate::disk) fn charge(
    row: &Properties,
    reserved: impl Fn(&str) -> Option<u64>,
) -> Result<u64> {
    let mut size = RECORD;
    for (name, value) in row {
        let value = match value {
            Value::Null => continue,
            _ if let Some(width) = reserved(name) => width,
            Value::String(value) => value.len() as u64,
            Value::Binary(value) => value.len() as u64,
            Value::Array(values) => values.iter().fold(0, |sum, value| {
                sum + value.as_str().map_or(SCALAR, |value| value.len() as u64)
            }),
            _ => SCALAR,
        };
        size = size
            .checked_add(name.len() as u64 + PROPERTY + value)
            .ok_or(Error::Limit)?;
    }
    Ok(size)
}
