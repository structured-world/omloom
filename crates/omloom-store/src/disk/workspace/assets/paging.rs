use super::*;
use core::{cmp::Ordering, fmt, str::FromStr};

#[cfg(test)]
mod tests;

/// The longest rendered position: two offsets of 20 digits each.
pub(super) const MAX_POSITION_BYTES: usize = 41;

/// Where a counted page starts.
#[derive(Clone, Copy)]
pub(super) enum Position {
    Offset(u64),
    Prefix([u64; 2]),
}

impl FromStr for Position {
    type Err = Error;

    fn from_str(value: &str) -> Result<Self> {
        let (position, rank) = if let Some((members, allocations)) = value.split_once(',') {
            let members: u64 = members.parse().map_err(|_| Error::Invalid)?;
            let allocations: u64 = allocations.parse().map_err(|_| Error::Invalid)?;
            let rank = members.checked_add(allocations).ok_or(Error::Limit)?;
            (Self::Prefix([members, allocations]), rank)
        } else {
            let offset = value.parse().map_err(|_| Error::Invalid)?;
            (Self::Offset(offset), offset)
        };
        if rank > 100_000 {
            return Err(Error::Limit);
        }
        Ok(position)
    }
}

impl fmt::Display for Position {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Offset(offset) => write!(formatter, "{offset}"),
            Self::Prefix([members, allocations]) => write!(formatter, "{members},{allocations}"),
        }
    }
}

/// How far a selection reaches beyond the rows it returned.
enum Extent {
    Counted {
        total: u64,
        offset: u64,
    },
    CountedPrefix {
        total: u64,
        offsets: [u64; 2],
        origins: Vec<u8>,
    },
    Uncounted {
        more: bool,
    },
}

pub(super) struct Selection {
    pub(super) rows: Vec<Properties>,
    extent: Extent,
}

impl Selection {
    /// The exact size of the selection, unknown for an uncounted read.
    pub(super) fn total(&self) -> Option<u64> {
        match self.extent {
            Extent::Counted { total, .. } | Extent::CountedPrefix { total, .. } => Some(total),
            Extent::Uncounted { .. } => None,
        }
    }

    /// Whether an uncounted read continues when only the first `emitted` rows were sent.
    pub(super) fn more(&self, emitted: usize) -> bool {
        matches!(self.extent, Extent::Uncounted { more } if more || emitted < self.rows.len())
    }

    /// Where the next counted page starts when only the first `emitted` rows were sent,
    /// absent when nothing follows them.
    pub(super) fn advance(&self, emitted: usize) -> Result<Option<Position>> {
        debug_assert!(emitted <= self.rows.len());
        Ok(match &self.extent {
            Extent::Counted { total, offset } => {
                let offset = offset.checked_add(emitted as u64).ok_or(Error::Limit)?;
                (offset < *total).then_some(Position::Offset(offset))
            }
            Extent::CountedPrefix {
                total,
                offsets,
                origins,
            } => {
                debug_assert_eq!(origins.len(), self.rows.len());
                let mut offsets = *offsets;
                for origin in &origins[..emitted] {
                    offsets[usize::from(*origin)] += 1;
                }
                let rank = offsets[0].checked_add(offsets[1]).ok_or(Error::Limit)?;
                (rank < *total).then_some(Position::Prefix(offsets))
            }
            Extent::Uncounted { .. } => None,
        })
    }
}

/// A resource as the caller has seen it at the end of a page.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Shown {
    pub(super) target: AssetRef,
    pub(super) revision: u64,
}

impl TryFrom<api::ShownResource> for Shown {
    type Error = Error;

    fn try_from(shown: api::ShownResource) -> Result<Self> {
        Ok(Self {
            target: parse_target(shown.target.as_ref())?,
            revision: shown.revision,
        })
    }
}

/// The order value of the last shown resource, read again rather than trusted
/// from the caller.
pub(super) struct Boundary {
    key: String,
    ordering: Value,
}

impl Boundary {
    /// A resource the caller may not see gives no boundary: its place in the order
    /// would disclose its name. Neither does a changed one: renamed, it may have moved
    /// past rows that were never shown.
    pub(super) fn read(
        tx: &Tx<'_>,
        context: &Context,
        shown: Shown,
        order: &str,
        values: &HashMap<String, Value>,
    ) -> Result<Self> {
        let key = asset_key(shown.target);
        let mut values = values.clone();
        let boundary = parameter(&mut values, text(&key));
        let incarnation = parameter(&mut values, text(shown.target.incarnation.to_string()));
        let revision = parameter(&mut values, int(shown.revision)?);
        let visible = visible_clause(context, None, &mut values);
        let mut rows = tx.raw(
            &format!(
                "MATCH (a:OmAsset {{asset_id:{boundary}}}) WHERE a.incarnation={incarnation} AND a.revision={revision} AND a.adoption={} AND {visible} RETURN {order} AS ordering",
                wire::Adoption::Adopted as i32
            ),
            values,
        )?;
        let ordering = rows
            .pop()
            .and_then(|mut row| row.remove("ordering"))
            .ok_or(Error::Expired)?;
        Ok(Self { key, ordering })
    }

    /// Restricts candidates to those sorted after the boundary. Missing order values
    /// sort last ascending and first descending, as the database places them.
    pub(super) fn clause(
        self,
        order: &str,
        descending: bool,
        values: &mut HashMap<String, Value>,
    ) -> String {
        let key = parameter(values, text(self.key));
        if self.ordering == Value::Null {
            let tied = format!("({order} IS NULL AND a.asset_id>{key})");
            return if descending {
                format!("({tied} OR {order} IS NOT NULL)")
            } else {
                tied
            };
        }
        let ordering = parameter(values, self.ordering);
        let tied = format!("({order}={ordering} AND a.asset_id>{key})");
        if descending {
            format!("({order}<{ordering} OR {tied})")
        } else {
            format!("({order}>{ordering} OR {tied} OR {order} IS NULL)")
        }
    }
}

/// A sort value in the database's order: missing values sort last ascending and first
/// descending.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Place<'a> {
    Text(&'a str),
    Int(i64),
    Missing,
}

impl<'a> TryFrom<&'a Value> for Place<'a> {
    type Error = Error;

    fn try_from(value: &'a Value) -> Result<Self> {
        match value {
            Value::String(value) => Ok(Self::Text(value)),
            Value::Int(value) => Ok(Self::Int(*value)),
            Value::Null => Ok(Self::Missing),
            _ => Err(Error::Corrupt),
        }
    }
}

/// Orders resources by value, and equal ones by identity in either direction.
fn compare(left: (Place<'_>, &str), right: (Place<'_>, &str), descending: bool) -> Ordering {
    let order = left.0.cmp(&right.0);
    let order = if descending { order.reverse() } else { order };
    order.then_with(|| left.1.cmp(right.1))
}

fn row_place(row: &Properties) -> Result<(Place<'_>, &str)> {
    Ok((
        row.get("ordering").ok_or(Error::Corrupt)?.try_into()?,
        row.get("key")
            .and_then(Value::as_str)
            .ok_or(Error::Corrupt)?,
    ))
}

/// Cuts a counted page out of a selection read whole.
pub(super) fn select_whole(
    whole: &[level::Candidate],
    descending: bool,
    limit: u32,
    position: Position,
) -> Result<Selection> {
    let Position::Offset(offset) = position else {
        return Err(Error::Expired);
    };
    let mut places = whole
        .iter()
        .map(|candidate| Ok(((&candidate.ordering).try_into()?, candidate.asset.as_str())))
        .collect::<Result<Vec<(Place<'_>, &str)>>>()?;
    places.sort_unstable_by(|left, right| compare(*left, *right, descending));
    let start = usize::try_from(offset).map_err(|_| Error::Limit)?;
    let rows: Vec<_> = places
        .iter()
        .skip(start)
        .take(limit as usize)
        .map(|(_, asset)| props([("key", text(*asset))]))
        .collect();
    let extent = Extent::Counted {
        total: places.len() as u64,
        offset,
    };
    Ok(Selection { rows, extent })
}

/// Merges sorted sources into at most `limit` rows, naming the source of each row. A row
/// of both, such as a child of two chosen owners, appears once.
fn merge(
    left: Vec<Properties>,
    right: Vec<Properties>,
    descending: bool,
    limit: usize,
) -> Result<(Vec<Properties>, Vec<u8>)> {
    let capacity = limit.min(left.len() + right.len());
    let mut left = left.into_iter().peekable();
    let mut right = right.into_iter().peekable();
    let mut rows = Vec::with_capacity(capacity);
    let mut origins = Vec::with_capacity(capacity);
    while rows.len() < limit {
        let mut right_repeats = false;
        let source = match (left.peek(), right.peek()) {
            (Some(left), Some(right)) => {
                match compare(row_place(left)?, row_place(right)?, descending) {
                    Ordering::Less => 0,
                    Ordering::Greater => 1,
                    Ordering::Equal => {
                        right_repeats = true;
                        0
                    }
                }
            }
            (Some(_), None) => 0,
            (None, Some(_)) => 1,
            (None, None) => break,
        };
        if right_repeats {
            right.next();
        }
        let row = if source == 0 {
            left.next()
        } else {
            right.next()
        };
        rows.push(row.expect("the selected source has a current row"));
        origins.push(source);
    }
    Ok((rows, origins))
}

fn read_page(
    tx: &Tx<'_>,
    base: &str,
    order: &str,
    descending: bool,
    offset: u64,
    limit: u64,
    mut values: HashMap<String, Value>,
) -> Result<Vec<Properties>> {
    let direction = if descending { "DESC" } else { "ASC" };
    values.insert("offset".into(), int(offset)?);
    values.insert("limit".into(), int(limit)?);
    tx.raw(&format!("{base} RETURN DISTINCT a.asset_id AS key, {order} AS ordering ORDER BY ordering {direction}, key ASC SKIP $offset LIMIT $limit"), values)
}

/// The first portion a level is looked for in. Many resources around it may belong
/// elsewhere, so a portion of the page's own size would often come out empty.
const FIRST_PORTION: u64 = 256;
/// The most rows held at once, when the first portion had too few of the level. Every
/// portion sorts the selection again, so the ones after the first are large.
const NEXT_PORTION: u64 = 16_384;

/// Which ordered resources belong to the level being read.
pub(super) enum Level {
    /// Those without an owner in this view, whose children may be of these kinds.
    Top(api::View, Vec<wire::AssetKind>),
    /// The direct children of these owners.
    Below(owned::Owners),
}

impl Level {
    fn placing_relations(&self) -> BTreeSet<wire::RelationKind> {
        match self {
            Self::Top(_, child_kinds) => {
                placing_relations(&ownership_groups(None, &[], child_kinds))
            }
            Self::Below(owners) => placing_relations(&owners.groups),
        }
    }
}

/// What is settled for a portion of ordered rows at once rather than for every row of
/// the selection inside its statement.
pub(super) struct Portions<'a> {
    pub(super) context: &'a Context,
    /// Absent when the statement itself selects the level, or when there is none.
    pub(super) level: Option<Level>,
    /// Keys of the selected rows already found to own something.
    pub(super) parents: BTreeSet<String>,
}

/// Reads the first `wanted` rows, of the level when there is one to settle, and then
/// notes which of them own something. All portions belong to one snapshot, so an offset
/// neither repeats nor skips a row.
fn read_first(
    tx: &Tx<'_>,
    base: &str,
    order: &str,
    descending: bool,
    wanted: u64,
    mut values: HashMap<String, Value>,
    portions: &mut Portions<'_>,
) -> Result<Vec<Properties>> {
    let Some(level) = &portions.level else {
        return read_page(tx, base, order, descending, 0, wanted, values);
    };
    let context = portions.context;
    let direction = if descending { "DESC" } else { "ASC" };
    let readable = visible_clause(context, Some("relations"), &mut values);
    // A resource that matches a text twice comes twice without DISTINCT, and only one of
    // the two would be settled.
    let statement = format!(
        "{base} RETURN DISTINCT {} ORDER BY ordering {direction}, asset ASC SKIP $offset LIMIT $limit",
        level::Candidate::columns(order, &readable)
    );
    let mut kept = Vec::new();
    let mut offset = 0;
    let mut relations = None;
    let mut portion = wanted.max(FIRST_PORTION);
    loop {
        values.insert("offset".into(), int(offset)?);
        values.insert("limit".into(), int(portion)?);
        let mut rows = tx
            .raw(&statement, values.clone())?
            .into_iter()
            .map(level::Candidate::read)
            .collect::<Result<Vec<_>>>()?;
        let ended = (rows.len() as u64) < portion;
        // A large portion is settled faster by the placing relations of the whole inventory,
        // as long as there are not many more of them than of its rows.
        if offset > 0 && relations.is_none() {
            relations = tx.scan_relations(
                rows.len() as u64 * level::SCANNED_PER_CANDIDATE,
                &level.placing_relations(),
            )?;
        }
        match level {
            Level::Top(view, child_kinds) => {
                tx.drop_owned(context, &mut rows, relations.as_deref(), *view, child_kinds)?;
            }
            Level::Below(owners) => {
                tx.keep_owned(owners, &mut rows, relations.as_deref())?;
            }
        }
        let missing = wanted as usize - kept.len();
        for row in rows.into_iter().take(missing) {
            if row.parent {
                portions.parents.insert(row.asset.clone());
            }
            kept.push(props([
                ("key", text(row.asset)),
                ("ordering", row.ordering),
            ]));
        }
        if ended || kept.len() as u64 == wanted {
            return Ok(kept);
        }
        offset += portion;
        portion = NEXT_PORTION;
    }
}

/// Reads the next rows of bases already restricted to follow the last shown one.
/// One extra row tells whether anything follows, so nothing is counted.
pub(super) fn select_following(
    tx: &Tx<'_>,
    bases: &[String],
    values: HashMap<String, Value>,
    order: &str,
    descending: bool,
    limit: u32,
    portions: &mut Portions<'_>,
) -> Result<Selection> {
    let probe = u64::from(limit) + 1;
    let mut read = |base, values| read_first(tx, base, order, descending, probe, values, portions);
    let mut rows = match bases {
        [base] => read(base, values)?,
        [left, right] => {
            let left = read(left, values.clone())?;
            let right = read(right, values)?;
            merge(left, right, descending, probe as usize)?.0
        }
        _ => return Err(Error::Corrupt),
    };
    let more = rows.len() > limit as usize;
    rows.truncate(limit as usize);
    Ok(Selection {
        rows,
        extent: Extent::Uncounted { more },
    })
}

pub(super) fn select(
    tx: &Tx<'_>,
    bases: &[String],
    values: HashMap<String, Value>,
    order: &str,
    descending: bool,
    limit: u32,
    position: Position,
) -> Result<Selection> {
    let offsets = match (bases.len(), position) {
        (1, Position::Offset(offset)) => [offset, 0],
        (2, Position::Offset(0)) => [0, 0],
        (2, Position::Prefix(offsets)) => offsets,
        (1 | 2, _) => return Err(Error::Expired),
        _ => return Err(Error::Corrupt),
    };
    let mut totals = [0u64; 2];
    for (index, base) in bases.iter().enumerate() {
        let count = tx.raw(
            &format!("{base} RETURN count(DISTINCT a.asset_id) AS total"),
            values.clone(),
        )?;
        totals[index] = count
            .first()
            .and_then(|row| row.get("total"))
            .and_then(Value::as_int)
            .and_then(|value| u64::try_from(value).ok())
            .ok_or(Error::Corrupt)?;
    }
    // Prefix cohorts have disjoint asset kinds; each count retains its own DISTINCT.
    let total = totals[0].checked_add(totals[1]).ok_or(Error::Limit)?;
    let limit = u64::from(limit);
    let page = |index: usize, values| {
        if offsets[index] < totals[index] {
            read_page(
                tx,
                &bases[index],
                order,
                descending,
                offsets[index],
                limit,
                values,
            )
        } else {
            Ok(Vec::new())
        }
    };
    if bases.len() == 1 {
        return Ok(Selection {
            rows: page(0, values)?,
            extent: Extent::Counted {
                total,
                offset: offsets[0],
            },
        });
    }
    let left = page(0, values.clone())?;
    let right = page(1, values)?;
    let (rows, origins) = merge(left, right, descending, limit as usize)?;
    Ok(Selection {
        rows,
        extent: Extent::CountedPrefix {
            total,
            offsets,
            origins,
        },
    })
}
