use super::*;

fn keyed(count: usize) -> (Vec<Properties>, Vec<AssetId>) {
    let assets: Vec<_> = (0..count).map(|_| AssetId::generate()).collect();
    let rows = assets
        .iter()
        .map(|asset| Properties::from([("key".into(), text(format!("asset/{asset}")))]))
        .collect();
    (rows, assets)
}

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

// An uncounted read continues after the last row that was really sent, even when
// the database had nothing more to offer but the reply was full.
#[test]
fn uncounted_continuation_follows_the_last_emitted_row() -> Result<()> {
    for more in [false, true] {
        let (rows, assets) = keyed(3);
        let selected = Selection {
            rows,
            extent: Extent::Uncounted { more },
        };
        assert_eq!(selected.total(), None);
        for emitted in [1, 2] {
            assert_eq!(
                selected.advance(emitted)?.map(|next| next.to_string()),
                Some(assets[emitted - 1].to_string())
            );
        }
        assert_eq!(
            selected.advance(3)?.map(|next| next.to_string()),
            more.then(|| assets[2].to_string())
        );
    }
    let empty = Selection {
        rows: Vec::new(),
        extent: Extent::Uncounted { more: false },
    };
    assert!(empty.advance(0)?.is_none());
    Ok(())
}

// The reply reserves this many bytes for any position it may have to write.
#[test]
fn every_position_fits_its_reservation() {
    for position in [
        Position::Offset(u64::MAX),
        Position::Prefix([u64::MAX; 2]),
        Position::After(AssetId::generate()),
    ] {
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
