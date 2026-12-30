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

pub(super) struct End {
    pub(super) asset: String,
    pub(super) incarnation: String,
}

pub(super) struct Edge {
    from: End,
    to: End,
    pub(super) kind: i32,
}

impl Edge {
    const COLUMNS: &str = "r.asset AS asset, r.incarnation AS incarnation, r.to_asset AS to_asset, r.to_incarnation AS to_incarnation, r.kind AS kind";

    fn read(row: &Properties) -> Result<Self> {
        Ok(Self {
            from: End {
                asset: string(row, "asset")?,
                incarnation: string(row, "incarnation")?,
            },
            to: End {
                asset: string(row, "to_asset")?,
                incarnation: string(row, "to_incarnation")?,
            },
            kind: kind(row)?,
        })
    }

    pub(super) fn child_and_owner(&self, reverse: bool) -> (&End, &End) {
        if reverse {
            (&self.from, &self.to)
        } else {
            (&self.to, &self.from)
        }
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
            "a.asset AS asset, a.incarnation AS incarnation, a.kind AS kind, {readable} AS readable, {order} AS ordering"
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

    pub(super) fn target(&self) -> Result<AssetRef> {
        Ok(AssetRef {
            asset: self.asset.parse().map_err(|_| Error::Corrupt)?,
            incarnation: self.incarnation.parse().map_err(|_| Error::Corrupt)?,
        })
    }
}

/// Reading a resource in sequence costs about a fifth of finding it by its key, and a
/// resource holds at least two inventory rows. So scanning all resources pays off while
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
            "MATCH (a:OmRow {parent:'assets'})".to_owned()
        } else {
            let keys = wanted
                .keys()
                .map(|asset| text(format!("asset/{asset}")))
                .collect();
            let keys = parameter(&mut values, Value::Array(keys));
            format!("UNWIND {keys} AS wanted_key MATCH (a:OmRow {{key:wanted_key}})")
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
                "MATCH (r:OmRow {{parent:'relations'}}) RETURN {} LIMIT $limit",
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
        relations: &BTreeSet<i32>,
    ) -> Result<Vec<Edge>> {
        let end = if from { "asset" } else { "to_asset" };
        self.raw(
            &format!(
                "UNWIND $ends AS end_asset MATCH (r:OmRow {{{end}:end_asset}}) WHERE r.parent='relations' AND r.kind IN {:?} RETURN {}",
                Vec::from_iter(relations),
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
        relations: &BTreeSet<i32>,
        enough: u64,
    ) -> Result<u64> {
        let end = if from { "asset" } else { "to_asset" };
        let rows = self.raw(
            &format!(
                "UNWIND $ends AS end_asset MATCH (r:OmRow {{{end}:end_asset}}) WHERE r.parent='relations' AND r.kind IN {:?} WITH r.kind AS kind LIMIT $limit RETURN count(kind) AS total",
                Vec::from_iter(relations),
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
