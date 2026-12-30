use super::*;

// Continuation must not consume selected rows omitted by the reply byte budget.
#[test]
fn prefix_continuation_advances_only_emitted_rows() -> Result<()> {
    let selected = Selection {
        rows: vec![Properties::new(); 3],
        extent: Extent::CountedPrefix {
            total: 21,
            offsets: [7, 11],
            origins: vec![1, 0, 1],
        },
    };
    let next = |emitted| -> Result<Option<String>> {
        Ok(selected.advance(emitted)?.map(|next| next.to_string()))
    };
    assert_eq!(next(0)?.as_deref(), Some("7,11"));
    assert_eq!(next(1)?.as_deref(), Some("7,12"));
    assert_eq!(next(2)?.as_deref(), Some("8,12"));
    assert_eq!(next(3)?, None, "the last counted row ends the selection");
    Ok(())
}

// A full reply leaves rows behind even when the database had nothing more to offer;
// calling that the end would hide them.
#[test]
fn an_uncounted_page_reports_rows_it_could_not_send() {
    for more in [false, true] {
        let selected = Selection {
            rows: vec![Properties::new(); 3],
            extent: Extent::Uncounted { more },
        };
        assert_eq!(selected.total(), None);
        assert!(selected.more(1) && selected.more(2));
        assert_eq!(selected.more(3), more);
    }
    let empty = Selection {
        rows: Vec::new(),
        extent: Extent::Uncounted { more: false },
    };
    assert!(!empty.more(0));
}

// A level read whole is ordered here instead of in the database, so its order must be the
// database's: missing values last ascending and first descending, equal ones by identity.
#[test]
fn a_level_is_paged_in_the_order_of_the_database() -> Result<()> {
    let candidate = |asset: &str, ordering| level::Candidate {
        asset: asset.into(),
        incarnation: "life".into(),
        kind: wire::AssetKind::Device as i32,
        ordering,
        readable: true,
        parent: false,
    };
    let level = [
        candidate("d", Value::Null),
        candidate("c", text("edge")),
        candidate("a", text("spine")),
        candidate("b", text("edge")),
    ];
    let keys = |selected: &Selection| {
        selected
            .rows
            .iter()
            .map(|row| string(row, "key"))
            .collect::<Result<Vec<_>>>()
    };
    let following = select_whole(&level, false, 3, Position::Offset(0))?;
    assert_eq!(keys(&following)?, ["asset/b", "asset/c", "asset/a"]);
    assert!(
        matches!(following.advance(3)?, Some(Position::Offset(3))),
        "the missing value still follows"
    );
    assert_eq!(following.total(), Some(4));
    let descending = select_whole(&level, true, 4, Position::Offset(0))?;
    assert_eq!(
        keys(&descending)?,
        ["asset/d", "asset/a", "asset/b", "asset/c"]
    );
    assert!(descending.advance(4)?.is_none());

    let counted = select_whole(&level, false, 2, Position::Offset(1))?;
    assert_eq!(keys(&counted)?, ["asset/c", "asset/a"]);
    assert_eq!(counted.total(), Some(4));
    assert!(matches!(counted.advance(2)?, Some(Position::Offset(3))));
    let past = select_whole(&level, false, 2, Position::Offset(9))?;
    assert!(past.rows.is_empty() && past.advance(0)?.is_none());

    assert!(matches!(
        select_whole(&level, false, 2, Position::Prefix([0, 1])),
        Err(Error::Expired)
    ));
    assert!(matches!(
        select_whole(
            &[candidate("a", Value::Bool(true))],
            false,
            2,
            Position::Offset(0)
        ),
        Err(Error::Corrupt)
    ));
    Ok(())
}

// The reply reserves this many bytes for any position it may have to write.
#[test]
fn every_position_fits_its_reservation() {
    for position in [Position::Offset(u64::MAX), Position::Prefix([u64::MAX; 2])] {
        assert!(position.to_string().len() <= MAX_POSITION_BYTES);
    }
}

// Both source positions share the existing pagination ceiling and reject malformed input.
#[test]
fn positions_reject_invalid_or_unbounded_offsets() -> Result<()> {
    assert!(matches!("1,2".parse()?, Position::Prefix([1, 2])));
    assert!(matches!("100000".parse()?, Position::Offset(100_000)));
    for invalid in [
        "",
        "-1",
        "1,2,3",
        "1,100000",
        "18446744073709551615,1",
        "0197a5c0-0000-7000-8000-000000000000",
    ] {
        assert!(invalid.parse::<Position>().is_err(), "{invalid}");
    }
    Ok(())
}
