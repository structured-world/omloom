use super::*;

fn field(value: field::Value) -> wire::Field {
    wire::Field {
        name: "name".into(),
        value: Some(value),
    }
}

// Every kind of value must come back as what it was: a clear is not an empty
// text, a zero or a false.
#[test]
fn values_keep_their_type_and_a_clear_stays_distinct() -> Result<()> {
    let values = [
        field::Value::Text(String::new()),
        field::Value::Text("0".into()),
        field::Value::Integer(0),
        field::Value::Flag(false),
        field::Value::Clear(0),
    ];
    for (stored_at, stored) in values.iter().enumerate() {
        let row = properties(&field(stored.clone()))?;
        assert_eq!(read(&row)?, field(stored.clone()));
        for (asked_at, asked) in values.iter().enumerate() {
            assert_eq!(
                matches(&field(asked.clone()), &row)?,
                stored_at == asked_at,
                "{asked:?} against {stored:?}"
            );
        }
    }
    Ok(())
}

// The engine returns absent optional properties as null in some projections.
#[test]
fn null_properties_mean_absent() -> Result<()> {
    let mut row = properties(&field(field::Value::Integer(7)))?;
    row.insert("text".into(), Value::Null);
    assert_eq!(read(&row)?, field(field::Value::Integer(7)));
    assert!(matches(&field(field::Value::Integer(7)), &row)?);
    Ok(())
}

// Two values at once cannot be told apart: neither is chosen silently.
#[test]
fn a_record_with_two_values_is_corrupt() -> Result<()> {
    let mut row = properties(&field(field::Value::Integer(7)))?;
    row.insert("text".into(), text("seven"));
    assert!(matches!(read(&row), Err(Error::Corrupt)));
    assert!(matches!(
        matches(&field(field::Value::Integer(7)), &row),
        Err(Error::Corrupt)
    ));
    Ok(())
}

// A request without a value is a caller's mistake, and damaged equipment bytes
// are the store's.
#[test]
fn missing_and_damaged_values_are_refused() {
    let missing = wire::Field {
        name: "name".into(),
        value: None,
    };
    assert!(matches!(properties(&missing), Err(Error::Invalid)));
    let damaged = props([
        ("field", text("model")),
        ("equipment", Value::Binary(vec![0xff, 0xff])),
    ]);
    assert!(matches!(read(&damaged), Err(Error::Corrupt)));
}
