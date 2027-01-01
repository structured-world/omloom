use super::*;

// Syntax and explicit types cannot be replaced with length-only checks or registration policy.
#[test]
fn typed_locators_validate_syntax_without_normalizing_identity() {
    use api::LocatorKind as K;
    for (kind, valid, invalid) in [
        (K::Email, "User+tag@example.test", "not an email"),
        (K::Email, "\"a b\"@localhost", "Alice <user@example.com>"),
        (K::Phone, "+442079460018", "02079460018"),
        (K::Phone, "+12025550123", "+123"),
        (
            K::Web,
            "https://example.test/support",
            "javascript:alert(1)",
        ),
        (
            K::Web,
            "http://localhost/support",
            "https://user:password@example.test/",
        ),
        (K::Domain, "münchen.de", "bad domain.com"),
        (K::Domain, "internal.test", "a..test"),
        (K::Domain, "co.uk", "example.com.."),
        (K::Domain, "example.com.", "192.0.2.1"),
    ] {
        assert!(
            locator("contact", kind as i32, valid).is_ok(),
            "{kind:?}: {valid}"
        );
        let reason = match kind {
            K::Email => FieldReason::InvalidEmail,
            K::Phone => FieldReason::InvalidPhone,
            K::Web => FieldReason::InvalidWebAddress,
            _ => FieldReason::InvalidDnsName,
        };
        let Err(Error::InvalidField(violation)) = locator("contact", kind as i32, invalid) else {
            panic!("{kind:?}: {invalid}");
        };
        assert_eq!(violation.path, "contact");
        assert_eq!(violation.reason, reason, "{invalid}");
    }
    assert!(locator("contact", K::Unspecified as i32, "Ask the account owner").is_ok());
    assert!(matches!(
        locator("contact", 999, "anything"),
        Err(Error::Invalid)
    ));
}

// A route recorded without a kind stays free text; it is never classified by its
// contents.
#[test]
fn a_route_without_a_kind_reads_as_unspecified() -> Result<()> {
    let route = props([("contact", text("owner@example.test"))]);
    assert_eq!(
        read_kind(&route, "contact_kind")?,
        api::LocatorKind::Unspecified as i32
    );
    Ok(())
}
