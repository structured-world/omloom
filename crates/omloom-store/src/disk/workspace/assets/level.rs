//! What the reads of one hierarchy level share: its resources and the relations that
//! can place them are read as sets, because probing every resource separately grows
//! into seconds on a wide level.
use super::*;

/// The conditions every resource of a level meets by itself, before ownership.
pub(super) struct LevelRead<'a> {
    pub(super) context: &'a Context,
    /// Selects among the resources bound to `a`.
    pub(super) conditions: String,
    /// The value resources are sorted by.
    pub(super) order: &'a str,
    pub(super) values: &'a HashMap<String, Value>,
}

/// A resource that may belong to the level.
pub(super) struct Candidate {
    pub(super) asset: String,
    pub(super) kind: i32,
    pub(super) ordering: Value,
    /// Unreadable relations must not reveal that an owner exists.
    pub(super) readable: bool,
    /// Already found to own something the caller may see. Otherwise it is not known.
    pub(super) parent: bool,
}

/// A relation between two resources by their identity. A resource keeps its incarnation
/// for as long as anything is related to it.
pub(super) struct Edge {
    from: String,
    to: String,
    pub(super) kind: wire::RelationKind,
}

impl Edge {
    const COLUMNS: &str = "s.asset_id AS subject, o.asset_id AS object, type(r) AS edge";

    fn read(row: &Properties) -> Result<Self> {
        Ok(Self {
            from: string(row, "subject")?,
            to: string(row, "object")?,
            kind: link::kind_of(row, "edge")?,
        })
    }

    pub(super) fn child_and_owner(&self, reverse: bool) -> (&str, &str) {
        if reverse {
            (&self.from, &self.to)
        } else {
            (&self.to, &self.from)
        }
    }
}

/// Relations `r` from `s` to `o` of the resource `end_asset`, which is their subject or
/// their object. Both ends of these relations are always resources, and naming the type of
/// the other one would have every relation check it again.
fn relations_of_end(from: bool, relations: &BTreeSet<wire::RelationKind>) -> String {
    let edges = link::edges(&Vec::from_iter(relations.iter().copied()));
    if from {
        format!("MATCH (s:OmAsset {{asset_id:end_asset}})-[r:{edges}]->(o)")
    } else {
        format!("MATCH (o:OmAsset {{asset_id:end_asset}})<-[r:{edges}]-(s)")
    }
}

pub(super) fn kind(row: &Properties) -> Result<i32> {
    i32::try_from(number(row, "kind")?).map_err(|_| Error::Corrupt)
}

/// Leaves out a resource bound to `a` whose address means something only inside its
/// own host. One without an address stays.
pub(super) fn beyond_host_clause() -> String {
    [
        (wire::AssetKind::AddressReference, "a.address", ""),
        (wire::AssetKind::IpAddress, "a.cidr", "/128"),
    ]
    .map(|(kind, address, length)| {
        let ranges = [
            "127.",
            "169.254.",
            "fe8",
            "fe9",
            "fea",
            "feb",
            "::ffff:127.",
            "::ffff:169.254.",
        ]
        .iter()
        .map(|prefix| format!("{address} STARTS WITH '{prefix}'"));
        let single = ["::1", "::"]
            .iter()
            .map(|ip| format!("{address}='{ip}{length}'"));
        let unspecified = if length.is_empty() {
            "0.0.0.0"
        } else {
            "0.0.0.0/32"
        };
        let local: Vec<_> = ranges
            .chain(single)
            .chain([format!("{address}='{unspecified}'")])
            .collect();
        format!(
            "(a.kind<>{} OR {address} IS NULL OR NOT ({}))",
            kind as i32,
            local.join(" OR ")
        )
    })
    .join(" AND ")
}

impl Candidate {
    /// The columns of a resource bound to `a`, given the value it is sorted by and whether
    /// its relations may be read.
    pub(super) fn columns(order: &str, readable: &str) -> String {
        format!("a.asset_id AS asset, a.kind AS kind, {readable} AS readable, {order} AS ordering")
    }

    pub(super) fn read(mut row: Properties) -> Result<Self> {
        Ok(Self {
            asset: string(&row, "asset")?,
            kind: kind(&row)?,
            readable: row.get("readable") == Some(&Value::Bool(true)),
            parent: false,
            ordering: row.remove("ordering").ok_or(Error::Corrupt)?,
        })
    }
}

/// Reading a resource in sequence costs somewhat less than half of finding it by its key,
/// and a placed resource accounts for two inventory rows, itself and its relation. So
/// scanning all resources pays off while the inventory stays within this many rows for
/// each wanted one.
pub(super) const SCANNED_ROWS_PER_RESOURCE: u64 = 4;

/// Finding the relations of a candidate at both of its ends costs about three times as
/// much as reading one relation in sequence, so a scan pays off while it stays within this
/// many relations a candidate.
pub(super) const SCANNED_PER_CANDIDATE: u64 = 3;

impl Tx<'_> {
    /// The resources listed in `wanted` by their asset that meet the conditions.
    pub(super) fn candidates_among<T>(
        &self,
        read: &LevelRead<'_>,
        wanted: &HashMap<String, T>,
    ) -> Result<Vec<Candidate>> {
        if wanted.is_empty() {
            return Ok(Vec::new());
        }
        let inventory = usage(&self.root)?.rows[Class::Inventory as usize];
        let mut values = read.values.clone();
        let entry = if inventory <= wanted.len() as u64 * SCANNED_ROWS_PER_RESOURCE {
            ALL_RESOURCES.to_owned()
        } else {
            let keys = wanted.keys().map(text).collect();
            let keys = parameter(&mut values, Value::Array(keys));
            format!("UNWIND {keys} AS wanted_key MATCH (a:OmAsset {{asset_id:wanted_key}})")
        };
        self.candidates(read, &entry, values, |asset| wanted.contains_key(asset))
    }

    /// The resources `entry` binds to `a` that meet the conditions and are `wanted`.
    pub(super) fn candidates(
        &self,
        read: &LevelRead<'_>,
        entry: &str,
        mut values: HashMap<String, Value>,
        wanted: impl Fn(&str) -> bool,
    ) -> Result<Vec<Candidate>> {
        let readable = visible_clause(read.context, Some("relations"), &mut values);
        self.raw(
            &format!(
                "{entry} WITH a WHERE {} RETURN {}",
                read.conditions,
                Candidate::columns(read.order, &readable)
            ),
            values,
        )?
        .into_iter()
        .map(Candidate::read)
        .filter(|candidate| {
            candidate
                .as_ref()
                .map_or(true, |candidate| wanted(&candidate.asset))
        })
        .collect()
    }

    /// Every relation of the given kinds, or none when there are more than `limit`. Each
    /// kind is looked up at each resource, so a kind nobody asks for costs as much as one
    /// that is used.
    pub(super) fn scan_relations(
        &self,
        limit: u64,
        relations: &BTreeSet<wire::RelationKind>,
    ) -> Result<Option<Vec<Edge>>> {
        if relations.is_empty() {
            return Ok(Some(Vec::new()));
        }
        let rows = self.raw(
            &format!(
                "MATCH (s:OmAsset)-[r:{}]->(o) RETURN {} LIMIT $limit",
                link::edges(&Vec::from_iter(relations.iter().copied())),
                Edge::COLUMNS
            ),
            HashMap::from([("limit".into(), int(limit + 1)?)]),
        )?;
        if rows.len() as u64 > limit {
            return Ok(None);
        }
        rows.iter().map(Edge::read).collect::<Result<_>>().map(Some)
    }

    /// Relations of the given kinds that lead from the listed resources, or to them.
    pub(super) fn find_relations(
        &self,
        ends: Vec<Value>,
        from: bool,
        relations: &BTreeSet<wire::RelationKind>,
    ) -> Result<Vec<Edge>> {
        // A pattern without a type would match every relation.
        if relations.is_empty() {
            return Ok(Vec::new());
        }
        self.raw(
            &format!(
                "UNWIND $ends AS end_asset {} RETURN {}",
                relations_of_end(from, relations),
                Edge::COLUMNS
            ),
            HashMap::from([("ends".into(), Value::Array(ends))]),
        )?
        .iter()
        .map(Edge::read)
        .collect()
    }

    /// The same for one kind, without reading the relations themselves. Few resources with
    /// many relations each are followed for a third of what the far ends would cost.
    pub(super) fn follow_relations(
        &self,
        ends: Vec<Value>,
        from: bool,
        kind: wire::RelationKind,
    ) -> Result<Vec<Edge>> {
        let edge = link::edges(&[kind]);
        let (path, far) = if from {
            (format!("-[:{edge}]->"), "object")
        } else {
            (format!("<-[:{edge}]-"), "subject")
        };
        let near = if from { "subject" } else { "object" };
        self.raw(
            &format!(
                "UNWIND $ends AS end_asset MATCH (n:OmAsset {{asset_id:end_asset}}){path}(f) RETURN end_asset AS {near}, f.asset_id AS {far}"
            ),
            HashMap::from([("ends".into(), Value::Array(ends))]),
        )?
        .iter()
        .map(|row| {
            Ok(Edge {
                from: string(row, "subject")?,
                to: string(row, "object")?,
                kind,
            })
        })
        .collect()
    }
}
