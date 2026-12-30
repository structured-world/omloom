use super::*;
use core::{cmp::Ordering, fmt, str::FromStr};

#[cfg(test)]
mod tests;

/// The longest rendered position: an identity, or two offsets of 20 digits each.
pub(super) const MAX_POSITION_BYTES: usize = 41;

#[derive(Clone, Copy)]
pub(super) enum Position {
    Offset(u64),
    Prefix([u64; 2]),
    /// The last resource already shown by an uncounted read.
    After(AssetId),
}

/// Positions of counted pages. An uncounted read accepts only an identity.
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
            Self::After(asset) => write!(formatter, "{asset}"),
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

    /// Where the next page starts when only the first `emitted` rows were sent,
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
            Extent::Uncounted { more } => match self.rows[..emitted].last() {
                Some(last) if *more || emitted < self.rows.len() => Some(Position::After(
                    row_key(last)?
                        .strip_prefix("asset/")
                        .and_then(|asset| asset.parse().ok())
                        .ok_or(Error::Corrupt)?,
                )),
                _ => None,
            },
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
    /// would disclose its name.
    pub(super) fn read(
        tx: &Tx<'_>,
        context: &Context,
        asset: AssetId,
        order: &str,
        values: &HashMap<String, Value>,
    ) -> Result<Self> {
        let key = format!("asset/{asset}");
        let mut values = values.clone();
        let boundary = parameter(&mut values, text(&key));
        let visible = visible_clause(context, None, &mut values);
        let mut rows = tx.raw(
            &format!(
                "MATCH (a:OmRow {{key:{boundary}}}) WHERE a.parent='assets' AND a.adoption={} AND {visible} RETURN {order} AS ordering",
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
            let tied = format!("({order} IS NULL AND a.key>{key})");
            return if descending {
                format!("({tied} OR {order} IS NOT NULL)")
            } else {
                tied
            };
        }
        let ordering = parameter(values, self.ordering);
        let tied = format!("({order}={ordering} AND a.key>{key})");
        if descending {
            format!("({order}<{ordering} OR {tied})")
        } else {
            format!("({order}>{ordering} OR {tied} OR {order} IS NULL)")
        }
    }
}

fn row_key(row: &Properties) -> Result<&str> {
    row.get("key").and_then(Value::as_str).ok_or(Error::Corrupt)
}

fn compare(left: &Properties, right: &Properties, descending: bool) -> Result<Ordering> {
    let left_order = left.get("ordering").ok_or(Error::Corrupt)?;
    let right_order = right.get("ordering").ok_or(Error::Corrupt)?;
    // Match the database's string/integer ordering and NULL placement, including DESC.
    let order = match (left_order, right_order) {
        (Value::Null, Value::Null) => Ordering::Equal,
        (Value::Null, _) => Ordering::Greater,
        (_, Value::Null) => Ordering::Less,
        (Value::String(left), Value::String(right)) => left.cmp(right),
        (Value::Int(left), Value::Int(right)) => left.cmp(right),
        _ => return Err(Error::Corrupt),
    };
    let order = if descending { order.reverse() } else { order };
    if order != Ordering::Equal {
        return Ok(order);
    }
    Ok(row_key(left)?.cmp(row_key(right)?))
}

/// Merges sorted sources into at most `limit` rows, naming the source of each row.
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
        let source = match (left.peek(), right.peek()) {
            (Some(left), Some(right)) => {
                if compare(left, right, descending)? == Ordering::Greater {
                    1
                } else {
                    0
                }
            }
            (Some(_), None) => 0,
            (None, Some(_)) => 1,
            (None, None) => break,
        };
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
    tx.raw(&format!("{base} RETURN DISTINCT a.key AS key, {order} AS ordering ORDER BY ordering {direction}, key ASC SKIP $offset LIMIT $limit"), values)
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
) -> Result<Selection> {
    let probe = u64::from(limit) + 1;
    let mut rows = match bases {
        [base] => read_page(tx, base, order, descending, 0, probe, values)?,
        [left, right] => {
            // Prefix sources have disjoint asset kinds, so no row repeats between them.
            let left = read_page(tx, left, order, descending, 0, probe, values.clone())?;
            let right = read_page(tx, right, order, descending, 0, probe, values)?;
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
            &format!("{base} RETURN count(DISTINCT a.key) AS total"),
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
