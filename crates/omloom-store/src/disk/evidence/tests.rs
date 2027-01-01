use super::*;

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

fn claim(layer: Layer, source: &str, name: &str, value: Value, observed: i64) -> Result<Claim> {
    Claim::new(
        props([
            ("layer", text(layer.name())),
            ("source", text(source)),
            ("field", text(name)),
            (value::TEXT.name, value),
        ]),
        Some(props([
            ("observed_at", Value::Int(observed)),
            ("valid_until", Value::Int(observed + 1)),
        ])),
    )
}

fn evidence(claims: impl IntoIterator<Item = Claim>) -> Evidence {
    Evidence(
        claims
            .into_iter()
            .enumerate()
            .map(|(index, claim)| (index.to_string(), claim))
            .collect(),
    )
}

// A claim is never shown without the window it holds for: a reader would take a
// value of unknown age for a current one.
#[test]
fn a_claim_without_its_window_is_damage() {
    let row = props([
        ("layer", text("observed")),
        ("source", text("s")),
        ("field", text("name")),
        ("text", text("host")),
    ]);
    assert!(matches!(Claim::new(row, None), Err(Error::Corrupt)));
}

// Fields seen together are one observation; a field last seen earlier keeps its own
// window, and the other layer is not mixed in.
#[test]
fn claims_group_by_source_and_window_within_one_layer() -> TestResult {
    let known = evidence([
        claim(Layer::Observed, "s", "name", text("host"), 10)?,
        claim(Layer::Observed, "s", "model", text("m"), 10)?,
        claim(Layer::Observed, "s", "serial", text("1"), 5)?,
        claim(Layer::Observed, "t", "name", text("other"), 10)?,
        claim(Layer::Imported, "s", "name", text("imported"), 10)?,
    ]);
    let shown: Vec<_> = known
        .observations(Layer::Observed, |_| true)?
        .into_iter()
        .map(|observation| {
            let evidence = observation.evidence.expect("evidence");
            let names: Vec<_> = evidence
                .fields
                .into_iter()
                .map(|field| field.name)
                .collect();
            (evidence.source_id, evidence.observed_at_ms, names.join(","))
        })
        .collect();
    assert_eq!(
        shown,
        [
            ("s".to_owned(), 5, "serial".to_owned()),
            ("s".to_owned(), 10, "name,model".to_owned()),
            ("t".to_owned(), 10, "name".to_owned()),
        ]
    );
    Ok(())
}

// A value the caller may not read is left out before it is decoded, so its damage
// cannot be learned from a failing read.
#[test]
fn a_withheld_claim_is_not_decoded() -> TestResult {
    let known = evidence([
        claim(Layer::Observed, "s", "name", text("host"), 10)?,
        claim(Layer::Observed, "s", "secret", Value::Float(1.0), 10)?,
    ]);
    assert!(matches!(
        known.observations(Layer::Observed, |_| true),
        Err(Error::Corrupt)
    ));
    let shown = known.observations(Layer::Observed, |name| name != "secret")?;
    assert_eq!(shown.len(), 1);
    assert_eq!(
        shown[0].evidence.as_ref().ok_or("evidence")?.fields[0].name,
        "name"
    );
    Ok(())
}

// Object names come from the source and may contain the separator; two different
// objects must not meet under one key.
#[test]
fn object_keys_keep_kind_and_id_apart() {
    let object = |kind: &str, id: &str| wire::SourceObject {
        object_kind: kind.into(),
        object_id: id.into(),
        incarnation_evidence: None,
    };
    assert_ne!(
        object_key("c", &object("a/b", "c")),
        object_key("c", &object("a", "b/c"))
    );
}
