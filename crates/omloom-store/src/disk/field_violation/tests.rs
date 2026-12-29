use super::*;

// An unlocated name must never reach a caller: a form would mark the wrong field.
#[test]
fn an_unlocated_field_becomes_a_general_refusal() {
    let error = Error::field("name", FieldReason::Required);
    assert!(matches!(error.relocate(|_| None), Error::Invalid));
    let rejected = Error::Rejected(Box::new(Error::field("name", FieldReason::Required)));
    assert!(matches!(
        rejected.relocate(|_| None),
        Error::Rejected(cause) if matches!(*cause, Error::Invalid)
    ));
}

// The promise that nothing was committed must survive naming the field.
#[test]
fn locating_a_field_keeps_the_rejected_outcome() {
    let error = Error::Rejected(Box::new(Error::field("name", FieldReason::Required)));
    let Error::Rejected(cause) = error.within("parent") else {
        panic!("outcome");
    };
    let Error::InvalidField(violation) = *cause else {
        panic!("violation");
    };
    assert_eq!(violation.path, "parent.name");
    assert_eq!(violation.reason, FieldReason::Required);
}

#[test]
fn locating_leaves_other_errors_unchanged() {
    assert!(matches!(Error::Conflict.within("parent"), Error::Conflict));
    assert!(matches!(
        Error::Denied.relocate(|_| Some("shown".into())),
        Error::Denied
    ));
}
