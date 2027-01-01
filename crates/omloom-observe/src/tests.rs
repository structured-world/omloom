use super::*;

fn report() -> api::HostReport {
    api::HostReport {
        version: 1,
        boot_basis: "test-boot".into(),
        ..Default::default()
    }
}

// The final collection fence must reject either a different installation or
// boot session before encoding/publication, including when the hostname is equal.
#[test]
fn collection_basis_cannot_change_before_publication() {
    assert!(check_identity("installation-a", "boot-a", "installation-a", "boot-a").is_ok());
    assert!(check_identity("installation-a", "boot-a", "installation-b", "boot-a").is_err());
    assert!(check_identity("installation-a", "boot-a", "installation-a", "boot-b").is_err());
    assert!(check_identity("installation-a", "boot-a", "installation-b", "boot-b").is_err());
}

// An existing symlink is not an import destination and cannot redirect the
// synced report publication into an unrelated file.
#[cfg(unix)]
#[test]
fn output_does_not_follow_an_existing_symlink() {
    let dir = tempfile::tempdir().expect("test directory");
    let retained = dir.path().join("retained");
    std::fs::write(&retained, b"retained").expect("existing file");
    let link = dir.path().join("report");
    std::os::unix::fs::symlink(&retained, &link).expect("existing symlink");
    assert!(save(&link, b"replacement").is_err());
    assert_eq!(std::fs::read(retained).expect("original data"), b"retained");
    assert!(
        std::fs::symlink_metadata(link)
            .expect("symlink")
            .is_symlink()
    );
}

// Generation class and validity are independent; temporary literals must never
// enter the serialized report while deprecated stable facts stay explicit.
#[test]
fn mac_addresses_filter_temporary_and_keep_deprecated() {
    let values=native::parse_mac_interfaces("en0: flags=1<UP> mtu 1500\n\tinet 192.0.2.1 netmask 0xffffff00\n\tinet6 2001:db8::1 prefixlen 64 temporary\n\tinet6 2001:db8::2 prefixlen 64 deprecated\n").expect("valid interface fixture");
    assert_eq!(values[0].addresses.len(), 2);
    assert_eq!(
        values[0].addresses[1].state,
        api::AddressState::Deprecated as i32
    );
    assert!(!format!("{values:?}").contains("2001:db8::1"));
}
// Process identity uses the source boot/PID, not a shared display name.
#[test]
fn equally_named_processes_remain_separate_findings() {
    let mut value = report();
    native::parse_lsof(
        "p1\ncserver\nf1\ntIPv4\nn*:80\nTST=LISTEN\np2\ncserver\nf2\ntIPv4\nn*:81\nTST=LISTEN\n",
        &mut value,
    )
    .expect("valid listener fixture");
    assert_eq!(value.findings.len(), 2);
    assert_ne!(value.findings[0].key, value.findings[1].key);
    assert_eq!(
        value.binds[0].value.as_ref().expect("socket fact").protocol,
        "tcp"
    );
}

// lsof includes unbound UDP descriptors as *:*. They are not endpoints and
// cannot invalidate actual listeners or produce a fictitious port zero.
#[test]
fn unbound_udp_descriptor_does_not_hide_listeners() {
    let mut value = report();
    native::parse_lsof(
        "p1\ncserver\nf1\ntIPv4\nn*:*\nf2\ntIPv4\nn*:80\nTST=LISTEN\n",
        &mut value,
    )
    .expect("unbound descriptor is not a listener");
    assert_eq!(value.binds.len(), 1);
    assert_eq!(value.binds[0].value.as_ref().expect("listener").port, 80);
}

// Kernel-only rows remain useful evidence, but never fabricate an owning service.
#[test]
fn kernel_and_process_tables_preserve_unresolved_and_dual_stack_binds() {
    let mut value = report();
    native::parse_mac_sockets("Proto Recv-Q Send-Q Local Address Foreign Address (state)\ntcp46 0 0 *.443 *.* LISTEN\ntcp4 0 0 127.0.0.1.8000 *.* LISTEN\ntcp4 0 0 192.0.2.1.22 192.0.2.2.444 ESTABLISHED\n", "tcp", &mut value).expect("kernel TCP table");
    native::parse_mac_sockets("Proto Recv-Q Send-Q Local Address Foreign Address (state)\nudp6 0 0 *.5353 *.*\nudp4 0 0 192.0.2.1.123 192.0.2.2.123\n", "udp", &mut value).expect("kernel UDP table");
    assert_eq!(value.binds.len(), 2);
    assert!(value.findings.is_empty());
    assert!(value.binds.iter().all(|v| v.owner.is_empty()));
    assert_eq!(
        value.binds[0].value.as_ref().expect("bind").family,
        "IPv4+IPv6"
    );
}

// ss can read a socket whose process is hidden from this OS account. Preserve
// its family-specific bind without guessing a service or IPv4 dual-stack support.
#[test]
fn linux_kernel_only_binds_keep_family_and_unknown_owner() {
    let mut value = report();
    native::parse_ss(
        "tcp LISTEN 0 4096 *:443 *:*\nudp UNCONN 0 0 [::]:5353 [::]:*\n",
        "IPv6",
        &mut value,
    )
    .expect("accessible kernel facts");
    assert_eq!(value.binds.len(), 2);
    assert!(value.findings.is_empty());
    assert!(
        value
            .binds
            .iter()
            .all(|v| v.owner.is_empty() && v.value.as_ref().expect("bind").family == "IPv6")
    );
}
// Decoder work is refused before constructing a deeply nested JSON object tree.
#[test]
fn structured_input_has_a_stack_safety_ceiling() {
    assert!(native::json(&format!("{}0{}", "[".repeat(17), "]".repeat(17))).is_err());
    assert!(native::json("{\"value\":\"[[[\"}").is_ok());
}

// A file that consumes the whole RPC work budget leaves no room for scope and
// reviewed matches. Refuse it at production rather than publish an unusable file.
#[test]
fn report_reserves_work_for_the_review_request_envelope() {
    let mut value = report();
    for index in 0..128 {
        let mut node = finding(
            &format!("hardware/{index}"),
            wire::AssetKind::Device,
            None,
            "Machine",
        );
        for name in [
            "description",
            "purpose",
            "supplier",
            "model",
            "purchase_reference",
            "contract_reference",
            "disposal_reference",
        ] {
            node.fields.push(text(name, "Selected reference"));
        }
        value.findings.push(node);
    }
    assert!(encode(value).is_err());
}

// ALF paths can contain spaces; a basename must never replace the rule subject.
#[test]
fn application_rules_preserve_identity_and_refuse_incomplete_rows() {
    let rows = native::parse_alf_apps("Total number of apps = 2\n1 : /Applications/A B.app\n (Allow incoming connections)\n2 : /usr/bin/test\n (Block incoming connections)\n").expect("complete ALF source");
    assert_eq!(rows[0].subject, "/Applications/A B.app");
    assert_eq!(rows[1].action, "block incoming");
    assert_eq!(
        native::parse_alf_apps(
            "Total number of apps = 1\n1 : com.example.app\n (Allow incoming connections)\n"
        )
        .expect("bundle identity")[0]
            .subject,
        "com.example.app"
    );
    assert!(
        native::parse_alf_apps(
            "Total number of apps = 2\n1 : /usr/bin/test\n (Allow incoming connections)\n"
        )
        .is_err()
    );
}
// Existing output files and symlinks cannot be overwritten by a new collection.
#[test]
fn output_does_not_replace_an_existing_report() {
    let dir = tempfile::tempdir().expect("output directory");
    let path = dir.path().join("report");
    save(&path, b"first").expect("first report");
    assert!(save(&path, b"second").is_err());
    assert_eq!(std::fs::read(path).expect("retained report"), b"first");
}

// Accessible process evidence must survive an empty kernel table. A known live
// listener cannot be described as absent because another source returned no rows.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn native_socket_command_preserves_kernel_output() {
    let listener = std::net::TcpListener::bind("0.0.0.0:0").expect("test listener");
    let port = u32::from(listener.local_addr().expect("listener address").port());
    let report = collect().await.expect("native host");
    assert!(report.binds.iter().any(|v| {
        !v.owner.is_empty()
            && v.value
                .as_ref()
                .is_some_and(|v| v.protocol == "tcp" && v.port == port)
    }));
    assert!(report.coverage.iter().any(|v| v.module == "kernel-tcp"));
    assert!(!report.network.as_ref().expect("coverage").sockets_complete);
}

// The final serialization boundary must reject temporary literals even when a
// module accidentally emits one outside the interface-address path.
#[test]
fn temporary_bind_cannot_be_serialized() {
    let mut value = report();
    value.binds.push(api::HostBind {
        owner: "owner".into(),
        value: Some(api::SocketBind {
            bind: "2001:db8::123".into(),
            address_stability: api::AddressStability::Temporary as i32,
            ..Default::default()
        }),
    });
    assert!(encode(value).is_err());
}

// Equivalent IPv6 spelling and scoped/prefixed literals must not bypass the
// generation filter when the same temporary address appears in other sources.
#[test]
fn temporary_literals_are_removed_from_routes_and_binds() {
    let mut value = report();
    value.binds.push(api::HostBind {
        owner: String::new(),
        value: Some(api::SocketBind {
            bind: "2001:db8:0:0::1%en0".into(),
            ..Default::default()
        }),
    });
    value.network = Some(api::HostNetwork {
        routes: vec![api::LocalRoute {
            destination: "2001:db8::1/128".into(),
            ..Default::default()
        }],
        ..Default::default()
    });
    native::redact_literals(
        &mut value,
        &std::collections::BTreeSet::from(["2001:db8::1".into()]),
    );
    assert!(value.binds.is_empty());
    assert!(value.network.expect("network").routes.is_empty());
}

// An unavailable source is a collection outcome, not a crash or an empty inventory.
#[test]
fn unavailable_collection_does_not_publish_or_fail_the_command() {
    let dir = tempfile::tempdir().expect("temporary directory");
    let path = dir.path().join("unavailable.omloom");
    assert_eq!(
        finish_collection(
            Err("Windows identity: command deadline exceeded (powershell.exe)".into()),
            &path
        ),
        Ok(())
    );
    assert!(!path.exists());
    std::fs::write(&path, b"existing report").expect("existing output");
    assert_eq!(
        finish_collection(Err("Interfaces unavailable".into()), &path),
        Ok(())
    );
    assert_eq!(
        std::fs::read(&path).expect("preserved file"),
        b"existing report"
    );
}

// An unsupported source format is incomplete collection, independent of the stricter qualification classifier.
#[test]
fn malformed_source_output_does_not_publish_or_replace_a_report() {
    let dir = tempfile::tempdir().expect("output directory");
    let path = dir.path().join("report.pb");
    let outcome = || -> Result<api::HostReport> {
        Err("Invalid structured command output; source: Windows identity".into())
    };
    assert!(!source_unavailable(
        outcome().as_ref().expect_err("source error")
    ));
    finish_collection(outcome(), &path).expect("incomplete collection");
    assert!(!path.exists());
    std::fs::write(&path, b"retained report").expect("prior report");
    finish_collection(outcome(), &path).expect("incomplete collection");
    assert_eq!(
        std::fs::read(&path).expect("retained report"),
        b"retained report"
    );
}

// Source unavailability cannot turn storage/publication failures into success.
#[test]
fn collection_publication_failures_remain_errors() {
    let dir = tempfile::tempdir().expect("temporary directory");
    let path = dir.path().join("existing.omloom");
    std::fs::write(&path, b"original report").expect("existing output");
    let error = finish_collection(Ok(report()), &path).expect_err("no replacement");
    assert!(error.contains("Cannot publish report"), "{error}");
    assert_eq!(
        std::fs::read(path).expect("preserved output"),
        b"original report"
    );
}

pub(super) fn source_unavailable(reason: &str) -> bool {
    reason.contains("Command unavailable (")
        || reason.contains("Command deadline exceeded (")
        || reason.contains("Permission denied")
        || reason.contains("Collection execution budget exhausted")
        || reason.contains("Collection byte budget exhausted")
        || reason.contains("Hardware evidence changed during collection")
        || reason.contains("Installation or boot changed during collection")
}

// The full collector shares the command budget and cannot publish a partial frame on exhaustion.
#[tokio::test]
async fn collection_budget_exhaustion_publishes_no_report() {
    let dir = tempfile::tempdir().expect("output directory");
    let path = dir.path().join("report.pb");
    for budget in [0, 3] {
        let mut runner = command::Runner::scripted(&[], budget);
        let outcome = collect_with(&mut runner).await;
        let reason = outcome.as_ref().expect_err("collection refused");
        assert!(reason.contains("budget exhausted"), "{reason}");
        assert_eq!(runner.budget().1, budget);
        finish_collection(outcome, &path).expect("unavailable");
        assert!(!path.exists());
    }
}

// Unavailable commands are normal, but parsing and execution defects must not skip native assertions.
#[test]
fn native_availability_does_not_hide_implementation_errors() {
    for reason in [
        "Invalid structured output; source: Windows identity",
        "Missing source field boot",
        "Invalid native identity claim",
        "Command wait failed",
        "Cannot terminate failed command",
    ] {
        assert!(!source_unavailable(reason), "{reason}");
    }
    for reason in [
        "Initial host identity: Command unavailable (powershell.exe): NotFound",
        "Required interface table unavailable: Permission denied",
        "Command deadline exceeded (powershell.exe)",
        "Collection execution budget exhausted",
        "Installation or boot changed during collection; output not written",
    ] {
        assert!(source_unavailable(reason), "{reason}");
    }
}

fn source_coverage_valid(status: &str) -> bool {
    ["verified", "partial", "blocked", "unavailable"].contains(&status)
}

// Qualification accepts availability limits, but never an unexplained failure of a readable table.
#[test]
fn failed_native_sources_do_not_qualify_readable_tables() {
    assert!(!source_coverage_valid("failed"));
    assert!(!source_coverage_valid("unknown"));
    for status in ["verified", "partial", "blocked", "unavailable"] {
        assert!(source_coverage_valid(status));
    }
}

// Native availability is reported honestly. A failed source cannot publish an
// empty inventory; available sources retain coherent boot and decoder checks.
// On Windows every source starts a PowerShell of its own, which together exceed the
// limit of a test: each source has its own test, and CI runs the command as a whole.
#[cfg(not(windows))]
#[tokio::test]
async fn native_host_collection_reports_verified_or_unavailable_sources() {
    let report = match collect().await {
        Ok(report) => report,
        Err(reason) => {
            assert!(
                source_unavailable(&reason),
                "Unexpected native failure: {reason}"
            );
            let dir = tempfile::tempdir().expect("temporary directory");
            let path = dir.path().join("unavailable.omloom");
            finish_collection(Err(reason), &path).expect("normal unavailable outcome");
            assert!(!path.exists());
            return;
        }
    };
    for coverage in &report.coverage {
        println!("native module {}: {}", coverage.module, coverage.status);
        if coverage.status != "verified" {
            println!("native source {}: {}", coverage.module, coverage.detail);
        }
    }
    println!(
        "native findings: {}, binds: {}",
        report.findings.len(),
        report.binds.len()
    );
    assert_eq!(report.source_basis.len(), 64);
    assert_eq!(report.boot_basis.len(), 64);
    assert!(
        report
            .coverage
            .iter()
            .any(|v| v.module == "interfaces" && v.status == "verified")
    );
    for module in ["sockets", "routes"] {
        let coverage = report
            .coverage
            .iter()
            .find(|v| v.module == module)
            .expect("attempted native module");
        assert!(
            source_coverage_valid(&coverage.status),
            "{module}: {}",
            coverage.status
        );
        assert!(!coverage.detail.is_empty());
    }
    assert!(
        report
            .findings
            .iter()
            .any(|v| v.kind == wire::AssetKind::Interface as i32)
    );
    let bytes = encode(report).expect("bounded native report");
    assert!(!bytes.is_empty());
}
