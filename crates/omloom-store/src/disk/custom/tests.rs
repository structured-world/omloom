use super::*;
use crate::disk::{props, stored::resource_props};
use omloom_contracts::{ids::IncarnationId, wire::field};

fn custom(definition: &str, value: &field::Value) -> Result<Properties> {
    let mut row = value::claim(value)?;
    row.extend(props([
        (DEFINITION_ID.name, text(definition)),
        ("authority", text("authority")),
    ]));
    Ok(row)
}

fn names(fields: &[wire::IntendedField]) -> Vec<&str> {
    fields
        .iter()
        .filter_map(|accepted| accepted.field.as_ref())
        .map(|field| field.name.as_str())
        .collect()
}

// A caller that may not see a value must not learn from an error that it is damaged,
// and the built-in and defined values it does see come in one order.
#[test]
fn a_value_nobody_asked_for_is_never_decoded() -> Result<()> {
    let target = AssetRef {
        asset: AssetId::generate(),
        incarnation: IncarnationId::generate(),
    };
    let mut row = resource_props(target);
    row.insert("kind".into(), Value::Int(wire::AssetKind::Device as i64));
    for (name, accepted) in [("serial", "S-1"), ("name", "Edge")] {
        let value = resource::of_row(&row)?.value(name).ok_or(Error::Missing)?;
        value.store(&mut row, &field::Value::Text(accepted.into()), "authority")?;
    }
    let sound = custom("m-defined", &field::Value::Integer(7))?;
    let mut damaged = custom("b-defined", &field::Value::Flag(true))?;
    damaged.insert(value::INTEGER.name.into(), Value::Int(1));
    let values = [sound, damaged];
    assert!(matches!(
        accepted(&row, &values, |_| true),
        Err(Error::Corrupt)
    ));
    let seen = accepted(&row, &values, |name| name != "b-defined")?;
    assert_eq!(names(&seen), ["m-defined", "name", "serial"]);
    let seen = accepted(&row, &values, |name| name == "serial")?;
    assert_eq!(names(&seen), ["serial"]);
    assert!(accepted(&row, &values, |_| false)?.is_empty());

    let mut nameless = custom("c-defined", &field::Value::Clear(0))?;
    nameless.remove(DEFINITION_ID.name);
    assert!(matches!(
        accepted(&row, &[nameless], |_| false),
        Err(Error::Corrupt)
    ));
    Ok(())
}
