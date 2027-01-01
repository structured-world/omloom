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
    pub(super) omit_host_local: bool,
}

/// A resource that may belong to the level.
pub(super) struct Candidate {
    pub(super) asset: String,
    pub(super) incarnation: String,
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
/// their object.
fn relations_of_end(from: bool, relations: &BTreeSet<wire::RelationKind>) -> String {
    let edges = link::edges(&Vec::from_iter(relations.iter().copied()));
    if from {
        format!("MATCH (s:OmAsset {{asset_id:end_asset}})-[r:{edges}]->(o:OmAsset)")
    } else {
        format!("MATCH (o:OmAsset {{asset_id:end_asset}})<-[r:{edges}]-(s:OmAsset)")
    }
}

pub(super) fn kind(row: &Properties) -> Result<i32> {
    i32::try_from(number(row, "kind")?).map_err(|_| Error::Corrupt)
}

/// Whether the network row bound to `row` holds an address that means something only
/// inside its own host.
pub(super) fn host_local_clause(row: &str) -> String {
    let address = format!(
        "(CASE WHEN {row}.address IS NOT NULL THEN {row}.address WHEN {row}.cidr IS NOT NULL THEN {row}.cidr ELSE '' END)"
    );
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
    let single = ["::1", "::1/128", "0.0.0.0", "0.0.0.0/32", "::", "::/128"]
        .iter()
        .map(|value| format!("{address}='{value}'"));
    ranges.chain(single).collect::<Vec<_>>().join(" OR ")
}

impl Candidate {
    /// The columns of a resource bound to `a`, given the value it is sorted by and whether
    /// its relations may be read.
    pub(super) fn columns(order: &str, readable: &str) -> String {
        format!(
            "a.asset_id AS asset, a.incarnation AS incarnation, a.kind AS kind, {readable} AS readable, {order} AS ordering"
        )
    }

    pub(super) fn read(mut row: Properties) -> Result<Self> {
        Ok(Self {
            asset: string(&row, "asset")?,
            incarnation: string(&row, "incarnation")?,
            kind: kind(&row)?,
            readable: row.get("readable") == Some(&Value::Bool(true)),
            parent: false,
            ordering: row.remove("ordering").ok_or(Error::Corrupt)?,
        })
    }
}

/// Reading a resource in sequence costs about a fifth of finding it by its key, and a
/// placed resource accounts for two inventory rows, itself and its relation. So scanning all resources pays off while
/// the inventory stays within this many rows for each wanted one.
pub(super) const SCANNED_ROWS_PER_RESOURCE: u64 = 10;

/// Reading a relation in sequence costs several times less than finding one by its
/// endpoint, so a scan pays off while it stays within this many relations a candidate.
pub(super) const SCANNED_PER_CANDIDATE: u64 = 4;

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
        let mut candidates = self
            .raw(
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
            .collect::<Result<Vec<_>>>()?;
        if read.omit_host_local {
            self.drop_host_local(&mut candidates)?;
        }
        Ok(candidates)
    }

    /// Every relation, or none when there are more than `limit`.
    pub(super) fn scan_relations(&self, limit: u64) -> Result<Option<Vec<Edge>>> {
        let rows = self.raw(
            &format!(
                "MATCH (s:OmAsset)-[r:{}]->(o:OmAsset) RETURN {} LIMIT $limit",
                link::edges(&link::KINDS),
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

    /// How many relations `find_relations` would return, counting no further than `enough`.
    pub(super) fn count_relations(
        &self,
        ends: Vec<Value>,
        from: bool,
        relations: &BTreeSet<wire::RelationKind>,
        enough: u64,
    ) -> Result<u64> {
        if relations.is_empty() {
            return Ok(0);
        }
        let rows = self.raw(
            &format!(
                "UNWIND $ends AS end_asset {} WITH type(r) AS edge LIMIT $limit RETURN count(edge) AS total",
                relations_of_end(from, relations),
            ),
            HashMap::from([
                ("ends".into(), Value::Array(ends)),
                ("limit".into(), int(enough)?),
            ]),
        )?;
        number(rows.first().ok_or(Error::Corrupt)?, "total")
    }

    /// Only addresses have a network row to read; other kinds are never host-local.
    pub(super) fn drop_host_local(&self, candidates: &mut Vec<Candidate>) -> Result<()> {
        let addresses = [
            wire::AssetKind::IpAddress as i32,
            wire::AssetKind::AddressReference as i32,
        ];
        let keys: Vec<_> = candidates
            .iter()
            .filter(|candidate| addresses.contains(&candidate.kind))
            .map(|candidate| {
                text(format!(
                    "network/{}/{}",
                    candidate.asset, candidate.incarnation
                ))
            })
            .collect();
        if keys.is_empty() {
            return Ok(());
        }
        let local = self
            .raw(
                &format!(
                    "UNWIND $keys AS network_key MATCH (n:OmRow {{key:network_key}}) WHERE {} RETURN n.asset AS asset",
                    host_local_clause("n")
                ),
                HashMap::from([("keys".into(), Value::Array(keys))]),
            )?
            .iter()
            .map(|row| string(row, "asset"))
            .collect::<Result<BTreeSet<_>>>()?;
        candidates.retain(|candidate| !local.contains(&candidate.asset));
        Ok(())
    }
}
