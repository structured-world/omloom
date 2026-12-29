use super::*;
use omloom_store::FieldReason;

fn refused_serial() -> Error {
    Error::InvalidField(Box::new(FieldViolation {
        path: "write.changes[2].value".into(),
        reason: FieldReason::TooLong { bytes: 2048 },
    }))
}

// A form marks the refused field from these details, so both must be in one status.
#[test]
fn a_refused_field_is_named_in_the_status_details() {
    let status = failure(refused_serial());
    assert_eq!(status.code(), Code::InvalidArgument);
    let details = status.get_error_details();
    let info = details.error_info().expect("error info");
    assert_eq!(
        (info.domain.as_str(), info.reason.as_str()),
        ("omloom.com", "INVALID_INPUT")
    );
    let violations = &details.bad_request().expect("bad request").field_violations;
    assert_eq!(violations.len(), 1);
    assert_eq!(violations[0].field, "write.changes[2].value");
    assert_eq!(violations[0].reason, "TOO_LONG");
    assert_eq!(
        violations[0].description,
        "Shorten this value to at most 2048 UTF-8 bytes."
    );
    assert!(!status.metadata().contains_key("omloom-mutation-outcome"));
}

// Clients clear a pending attempt on this outcome; naming the field must not drop it.
#[test]
fn a_rejected_attempt_keeps_its_outcome_and_the_refused_field() {
    let status = failure(Error::Rejected(Box::new(refused_serial())));
    assert_eq!(
        status
            .metadata()
            .get("omloom-mutation-outcome")
            .expect("outcome"),
        "not-committed"
    );
    assert!(status.get_details_bad_request().is_some());
}

// Without a known place the status must not invent one.
#[test]
fn a_general_refusal_names_no_field() {
    let status = failure(Error::Invalid);
    assert_eq!(status.code(), Code::InvalidArgument);
    assert!(status.get_details_bad_request().is_none());
    assert_eq!(
        status.get_details_error_info().expect("error info").reason,
        "INVALID_INPUT"
    );
}

// Both HTTP/1 Host and HTTP/2 authority must identify this listener, including when both exist.
#[test]
fn fixture_requests_require_a_consistent_loopback_authority() {
    use axum::{body::Body, http::Request};
    for value in ["127.0.0.1:9086", "localhost:9086", "LOCALHOST:9086"] {
        let request = Request::builder()
            .uri("/")
            .header("host", value)
            .body(Body::empty())
            .expect("request");
        assert!(loopback_request(&request, 9086));
        let request = Request::builder()
            .uri(format!("http://{value}/"))
            .body(Body::empty())
            .expect("request");
        assert!(loopback_request(&request, 9086));
    }
    for value in [
        "rebind.example:9086",
        "127.0.0.1:80",
        "localhost",
        "user@localhost:9086",
        "localhost:9086,evil.example:9086",
    ] {
        assert!(!loopback_authority(value, 9086));
        let request = Request::builder()
            .uri("/")
            .header("host", value)
            .body(Body::empty())
            .expect("request");
        assert!(!loopback_request(&request, 9086));
    }
    let request = Request::builder()
        .uri("http://rebind.example:9086/")
        .header("host", "localhost:9086")
        .body(Body::empty())
        .expect("request");
    assert!(!loopback_request(&request, 9086));
    let request = Request::builder()
        .uri("http://localhost:9086/")
        .header("host", "rebind.example:9086")
        .body(Body::empty())
        .expect("request");
    assert!(!loopback_request(&request, 9086));
    let request = Request::builder()
        .uri("/")
        .header("host", "localhost:9086")
        .header("host", "localhost:9086")
        .body(Body::empty())
        .expect("request");
    assert!(!loopback_request(&request, 9086));
    assert!(!loopback_request(&Request::new(Body::empty()), 9086));
}
