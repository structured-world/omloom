//! Accepted relations as native relationships from their subject to their object.
//!
//! The engine keeps `relation_id` distinct only between one pair of resources, and
//! has no index over relationships. One address per relation supplies both: it is
//! unique across the installation and names the two ends. It repeats no fact of the
//! relation and is never followed to answer a question about the graph.
use super::{
    Error, Properties, Result, Tx, int, number, params, string,
    table::{Column, Table, Type, charge, table},
    text,
};
use crate::Class;
use coordinode_core::{graph::types::Value, schema::definition::EdgeTypeSchema};
use coordinode_embed::{EdgeTypeDeclaration, Intent};
use omloom_contracts::{
    ids::{AssetRef, RelationId},
    wire::{self, RelationKind as R},
};
use std::collections::HashMap;

#[cfg(test)]
mod tests;

pub(in crate::disk) const KINDS: [R; 16] = [
    R::InstalledIn,
    R::Contains,
    R::HasPort,
    R::Carries,
    R::ConnectedTo,
    R::AssignedTo,
    R::RunsOn,
    R::StoredOn,
    R::On,
    R::Uses,
    R::PoweredBy,
    R::Manages,
    R::MemberOf,
    R::DependsOn,
    R::ReleaseOf,
    R::InstalledRelease,
];

const COLUMNS: &[Column] = &[
    Column::new("relation_id", Type::Text).required(),
    Column::new("revision", Type::Int).required(),
    Column::new("authority", Type::Text).required(),
    // Who recorded an installation; other relations leave it to their audit.
    Column::new("actor", Type::Text),
];

pub(in crate::disk) static ADDRESS: Table = table!(
    "OmRelationAddress",
    "relation_id",
    |_| Ok(Class::Inventory),
    &[
        Column::new("kind", Type::Int).required(),
        Column::new("from_id", Type::Text).required(),
        Column::new("to_id", Type::Text).required(),
    ],
);

/// The relationship type of an accepted relation.
pub(in crate::disk) const fn edge(kind: R) -> Option<&'static str> {
    Some(match kind {
        R::Unspecified => return None,
        R::InstalledIn => "INSTALLED_IN",
        R::Contains => "CONTAINS",
        R::HasPort => "HAS_PORT",
        R::Carries => "CARRIES",
        R::ConnectedTo => "CONNECTED_TO",
        R::AssignedTo => "ASSIGNED_TO",
        R::RunsOn => "RUNS_ON",
        R::StoredOn => "STORED_ON",
        R::On => "ON",
        R::Uses => "USES",
        R::PoweredBy => "POWERED_BY",
        R::Manages => "MANAGES",
        R::MemberOf => "MEMBER_OF",
        R::DependsOn => "DEPENDS_ON",
        R::ReleaseOf => "RELEASE_OF",
        R::InstalledRelease => "INSTALLED_RELEASE",
    })
}

/// Relationship types as a pattern names them. They are quoted because the query
/// language reserves some of the words, `CONTAINS` and `ON` among them.
pub(in crate::disk) fn edges(kinds: &[R]) -> String {
    let mut pattern = String::new();
    for name in kinds.iter().copied().filter_map(edge) {
        pattern.push_str(if pattern.is_empty() { "`" } else { "|`" });
        pattern.push_str(name);
        pattern.push('`');
    }
    pattern
}

/// One relationship type as a pattern names it.
pub(in crate::disk) fn edge_pattern(kind: R) -> Result<String> {
    edge(kind).ok_or(Error::Invalid)?;
    Ok(edges(&[kind]))
}

pub(in crate::disk) fn declarations() -> Vec<EdgeTypeDeclaration> {
    KINDS
        .into_iter()
        .filter_map(edge)
        .map(|name| {
            let mut schema = EdgeTypeSchema::new(name);
            for column in COLUMNS {
                schema.add_property(column.definition());
            }
            schema
                .resolve_identity(Some("relation_id"))
                .expect("the discriminator is a declared required property");
            EdgeTypeDeclaration {
                schema,
                intent: Intent::Ensure,
            }
        })
        .collect()
}

/// What a statement returns for a relation `r` from `s` to `o`.
pub(in crate::disk) const FACTS: &str = "{relation_id:r.relation_id, edge:type(r), revision:r.revision, authority:r.authority, actor:r.actor, asset_id:s.asset_id, incarnation:s.incarnation, to_id:o.asset_id, to_incarnation:o.incarnation}";

/// [`FACTS`] for a statement that names the two ends otherwise.
pub(in crate::disk) fn facts_between(from: &str, to: &str) -> String {
    format!(
        "{{relation_id:r.relation_id, edge:type(r), revision:r.revision, authority:r.authority, actor:r.actor, asset_id:{from}.asset_id, incarnation:{from}.incarnation, to_id:{to}.asset_id, to_incarnation:{to}.incarnation}}"
    )
}

/// The kind a returned `type(r)` names.
pub(in crate::disk) fn kind_of(row: &Properties, column: &str) -> Result<R> {
    let name = row
        .get(column)
        .and_then(Value::as_str)
        .ok_or(Error::Corrupt)?;
    KINDS
        .into_iter()
        .find(|kind| edge(*kind) == Some(name))
        .ok_or(Error::Corrupt)
}

/// Whether the object of a relation usually has fewer of them than its subject. The
/// engine reads every relation of the resource it starts from, so a statement that
/// knows both ends enters from this one.
pub(in crate::disk) const fn object_is_leaf(kind: R) -> bool {
    matches!(kind, R::Contains | R::HasPort | R::Carries | R::Manages)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::disk) struct Link {
    pub(in crate::disk) id: RelationId,
    pub(in crate::disk) kind: R,
    pub(in crate::disk) from: AssetRef,
    pub(in crate::disk) to: AssetRef,
    pub(in crate::disk) revision: u64,
    pub(in crate::disk) authority: String,
    pub(in crate::disk) actor: Option<String>,
}

fn end(row: &Properties, asset: &str, incarnation: &str) -> Result<AssetRef> {
    Ok(AssetRef {
        asset: string(row, asset)?.parse().map_err(|_| Error::Corrupt)?,
        incarnation: string(row, incarnation)?
            .parse()
            .map_err(|_| Error::Corrupt)?,
    })
}

impl Link {
    /// Reads one row returned as [`FACTS`].
    pub(in crate::disk) fn read(row: &Properties) -> Result<Self> {
        Ok(Self {
            id: RelationId::parse(&string(row, "relation_id")?).map_err(|_| Error::Corrupt)?,
            kind: kind_of(row, "edge")?,
            from: end(row, "asset_id", "incarnation")?,
            to: end(row, "to_id", "to_incarnation")?,
            revision: number(row, "revision")?,
            authority: string(row, "authority")?,
            actor: match row.get("actor") {
                None | Some(Value::Null) => None,
                Some(Value::String(actor)) => Some(actor.clone()),
                Some(_) => return Err(Error::Corrupt),
            },
        })
    }

    pub(in crate::disk) fn wire(&self) -> wire::Relation {
        let end = |target: AssetRef| {
            Some(wire::AssetRef {
                asset_id: target.asset.to_string(),
                incarnation: target.incarnation.to_string(),
            })
        };
        wire::Relation {
            relation_id: self.id.to_string(),
            from: end(self.from),
            to: end(self.to),
            kind: self.kind as i32,
            revision: self.revision,
            authority_id: self.authority.clone(),
        }
    }

    /// The row [`Link::read`] takes back, as a correction keeps it.
    fn facts(&self) -> Result<Properties> {
        let mut row = self.properties()?;
        row.extend(super::props([
            ("edge", text(edge(self.kind).ok_or(Error::Invalid)?)),
            ("asset_id", text(self.from.asset.to_string())),
            ("incarnation", text(self.from.incarnation.to_string())),
            ("to_id", text(self.to.asset.to_string())),
            ("to_incarnation", text(self.to.incarnation.to_string())),
        ]));
        Ok(row)
    }

    fn properties(&self) -> Result<Properties> {
        let mut row = super::props([
            ("relation_id", text(self.id.to_string())),
            ("revision", int(self.revision)?),
            ("authority", text(&self.authority)),
        ]);
        if let Some(actor) = &self.actor {
            row.insert("actor".into(), text(actor));
        }
        Ok(row)
    }

    fn address(&self) -> Result<Properties> {
        Ok(super::props([
            ("relation_id", text(self.id.to_string())),
            ("kind", int(self.kind as u64)?),
            ("from_id", text(self.from.asset.to_string())),
            ("to_id", text(self.to.asset.to_string())),
        ]))
    }

    /// One relation is admitted as one record, whatever it is stored as.
    fn charge(&self) -> Result<u64> {
        let unreserved = |_: &str| None;
        charge(&self.properties()?, unreserved)?
            .checked_add(charge(&self.address()?, unreserved)?)
            .ok_or(Error::Limit)
    }
}

/// Matches one exact relation.
fn exact(kind: R) -> Result<String> {
    let edge = edge_pattern(kind)?;
    Ok(if object_is_leaf(kind) {
        format!(
            "MATCH (o:OmAsset {{asset_id:$to}})<-[r:{edge} {{relation_id:$id}}]-(s:OmAsset {{asset_id:$from}})"
        )
    } else {
        format!(
            "MATCH (s:OmAsset {{asset_id:$from}})-[r:{edge} {{relation_id:$id}}]->(o:OmAsset {{asset_id:$to}})"
        )
    })
}

fn ends(link: &Link) -> [(&'static str, Value); 3] {
    [
        ("id", text(link.id.to_string())),
        ("from", text(link.from.asset.to_string())),
        ("to", text(link.to.asset.to_string())),
    ]
}

impl Tx<'_> {
    pub(in crate::disk) fn link(&self, id: RelationId) -> Result<Option<Link>> {
        let Some(address) = self.find(&ADDRESS, &id.to_string())? else {
            return Ok(None);
        };
        let kind = i32::try_from(number(&address, "kind")?)
            .ok()
            .and_then(|kind| R::try_from(kind).ok())
            .ok_or(Error::Corrupt)?;
        let rows = self.query(
            &format!("{} RETURN {FACTS} AS p", exact(kind)?),
            params([
                ("id", text(id.to_string())),
                ("from", text(string(&address, "from_id")?)),
                ("to", text(string(&address, "to_id")?)),
            ]),
        )?;
        // The address and its relation are written together; one without the
        // other is damage, not a missing relation.
        Link::read(rows.first().ok_or(Error::Corrupt)?).map(Some)
    }

    /// Relations of a statement that returns [`FACTS`].
    pub(in crate::disk) fn links(
        &self,
        statement: &str,
        values: Option<HashMap<String, Value>>,
    ) -> Result<Vec<Link>> {
        self.query(statement, values)?
            .iter()
            .map(Link::read)
            .collect()
    }

    /// At most `limit` relations of one kind that lead from a resource, or to it.
    pub(in crate::disk) fn links_at(
        &self,
        target: AssetRef,
        incoming: bool,
        kind: R,
        limit: u64,
    ) -> Result<Vec<Link>> {
        let edge = edge_pattern(kind)?;
        let pattern = if incoming {
            format!("(o:OmAsset {{asset_id:$asset}})<-[r:{edge}]-(s:OmAsset)")
        } else {
            format!("(s:OmAsset {{asset_id:$asset}})-[r:{edge}]->(o:OmAsset)")
        };
        self.links(
            &format!("MATCH {pattern} RETURN {FACTS} AS p LIMIT $limit"),
            params([
                ("asset", text(target.asset.to_string())),
                ("limit", int(limit)?),
            ]),
        )
    }

    /// Every relation of a resource in either direction, or `Limit` above `most`.
    pub(in crate::disk) fn links_of(&self, target: AssetRef, most: usize) -> Result<Vec<Link>> {
        let edges = edges(&KINDS);
        let mut found = Vec::new();
        for pattern in [
            format!("(s:OmAsset {{asset_id:$asset}})-[r:{edges}]->(o:OmAsset)"),
            // The first pattern returns a relation of a resource to itself.
            format!(
                "(o:OmAsset {{asset_id:$asset}})<-[r:{edges}]-(s:OmAsset) WHERE s.asset_id<>$asset"
            ),
        ] {
            let links = self.links(
                &format!("MATCH {pattern} RETURN {FACTS} AS p LIMIT $limit"),
                params([
                    ("asset", text(target.asset.to_string())),
                    ("limit", int(most as u64 + 1)?),
                ]),
            )?;
            found.extend(links);
            if found.len() > most {
                return Err(Error::Limit);
            }
        }
        Ok(found)
    }

    pub(in crate::disk) fn is_linked(&self, target: AssetRef) -> Result<bool> {
        Ok(!self
            .query(
                &format!(
                    "MATCH (a:OmAsset {{asset_id:$asset}})-[r:{}]-(b:OmAsset) RETURN {{}} AS p LIMIT 1",
                    edges(&KINDS)
                ),
                params([("asset", text(target.asset.to_string()))]),
            )?
            .is_empty())
    }

    /// One relation of this kind between two resources.
    pub(in crate::disk) fn link_between(
        &self,
        from: AssetRef,
        to: AssetRef,
        kind: R,
    ) -> Result<Option<Link>> {
        let edge = edge_pattern(kind)?;
        let pattern = if object_is_leaf(kind) {
            format!("(o:OmAsset {{asset_id:$to}})<-[r:{edge}]-(s:OmAsset) WHERE s.asset_id=$from")
        } else {
            format!("(s:OmAsset {{asset_id:$from}})-[r:{edge}]->(o:OmAsset) WHERE o.asset_id=$to")
        };
        Ok(self
            .links(
                &format!("MATCH {pattern} RETURN {FACTS} AS p LIMIT 1"),
                params([
                    ("from", text(from.asset.to_string())),
                    ("to", text(to.asset.to_string())),
                ]),
            )?
            .pop())
    }

    /// A page of the relations of `near` ordered by their identity, each with what `far`
    /// returns for the resource `a` at its other end. `conditions` admit the relations
    /// that lead from `near` and to it, or leave that direction out.
    pub(in crate::disk) fn adjacent(
        &self,
        near: AssetRef,
        kinds: &[R],
        conditions: [Option<String>; 2],
        far: &str,
        values: &HashMap<String, Value>,
        page: (&str, usize),
    ) -> Result<Vec<(Link, Properties)>> {
        let (after, limit) = page;
        let edges = edges(kinds);
        if edges.is_empty() {
            return Ok(Vec::new());
        }
        let mut found = Vec::new();
        for (incoming, condition) in [false, true].into_iter().zip(conditions) {
            let Some(condition) = condition else { continue };
            let (left, right, facts) = if incoming {
                ("<-", "-", facts_between("a", "p"))
            } else {
                ("-", "->", facts_between("p", "a"))
            };
            let mut values = values.clone();
            values.insert("near".into(), text(near.asset.to_string()));
            values.insert("after_relation".into(), text(after));
            values.insert("page_limit".into(), int(limit as u64)?);
            for mut row in self.execute(
                &format!(
                    "MATCH (p:OmAsset {{asset_id:$near}}){left}[r:{edges}]{right}(a:OmAsset) WHERE r.relation_id>$after_relation AND a.asset_id<>p.asset_id AND {condition} RETURN {facts} AS relation, {far} AS far, r.relation_id AS ordering ORDER BY ordering LIMIT $page_limit"
                ),
                Some(values),
            )? {
                let (Some(Value::Map(relation)), Some(Value::Map(far))) =
                    (row.remove("relation"), row.remove("far"))
                else {
                    return Err(Error::Corrupt);
                };
                found.push((Link::read(&relation)?, far));
            }
        }
        found.sort_unstable_by_key(|(link, _)| link.id);
        found.truncate(limit);
        Ok(found)
    }

    /// Stores one relation in place of `old`, the same relation as last read in
    /// this transaction.
    pub(in crate::disk) fn put_link(&mut self, link: &Link, old: Option<&Link>) -> Result<bool> {
        self.require_unfenced()?;
        if old == Some(link) {
            return Ok(false);
        }
        if old.is_some_and(|old| old.id != link.id) {
            return Err(Error::Corrupt);
        }
        self.account(
            old.map(Link::charge)
                .transpose()?
                .map(|bytes| (Class::Inventory, bytes)),
            Some((Class::Inventory, link.charge()?)),
        )?;
        self.remember_link(link, old)?;
        let mut values = Vec::from(ends(link));
        values.push(("revision", int(link.revision)?));
        values.push(("authority", text(&link.authority)));
        if let Some(actor) = &link.actor {
            values.push(("actor", text(actor)));
        }
        let changed_in_place = old.is_some_and(|old| {
            old.kind == link.kind
                && old.from.asset == link.from.asset
                && old.to.asset == link.to.asset
                && (link.actor.is_some() || old.actor.is_none())
        });
        if changed_in_place {
            // The engine refuses a whole map, because it holds the identity.
            let actor = if link.actor.is_some() {
                ", r.actor=$actor"
            } else {
                ""
            };
            self.write(
                &format!(
                    "{} SET r.revision=$revision, r.authority=$authority{actor}",
                    exact(link.kind)?
                ),
                params(values),
            )?;
            return Ok(true);
        }
        if let Some(old) = old {
            self.write(&format!("{} DELETE r", exact(old.kind)?), params(ends(old)))?;
        }
        let address = link.address()?;
        if old.is_some() {
            self.write(
                ADDRESS.statements.replace,
                params([
                    ("key", text(link.id.to_string())),
                    ("p", Value::Map(address)),
                ]),
            )?;
        } else {
            self.write(
                &ADDRESS.creation(&address),
                Some(address.into_iter().collect()),
            )?;
        }
        let actor = if link.actor.is_some() {
            ", actor:$actor"
        } else {
            ""
        };
        self.write(
            &format!(
                "MATCH (s:OmAsset {{asset_id:$from}}), (o:OmAsset {{asset_id:$to}}) CREATE (s)-[:{} {{relation_id:$id, revision:$revision, authority:$authority{actor}}}]->(o)",
                edge_pattern(link.kind)?
            ),
            params(values),
        )?;
        Ok(true)
    }

    /// A correction keeps the whole relation, so an undo can place it between
    /// resources that exist again.
    fn remember_link(&mut self, link: &Link, old: Option<&Link>) -> Result<()> {
        if let Some(capture) = &mut self.inverse {
            let facts = old.map(Link::facts).transpose()?;
            let bytes = match &facts {
                Some(facts) => charge(facts, |_| None)?,
                None => 0,
            };
            capture.remember(
                &ADDRESS,
                &link.id.to_string(),
                facts.as_ref(),
                (Class::Inventory, bytes),
            )?;
        }
        Ok(())
    }

    pub(in crate::disk) fn delete_link(&mut self, link: &Link) -> Result<()> {
        self.require_unfenced()?;
        self.account(Some((Class::Inventory, link.charge()?)), None)?;
        self.remember_link(link, Some(link))?;
        self.write(
            &format!("{} DELETE r", exact(link.kind)?),
            params(ends(link)),
        )?;
        self.write(
            ADDRESS.statements.remove,
            params([("key", text(link.id.to_string()))]),
        )
    }
}
