use super::*;

// A supported complete Windows response preserves separate hardware and installation identities.
#[test]
fn valid_windows_identity_preserves_its_typed_claims() -> Result<()> {
    let identity = windows_identity(
        r#"{"source":"ABCDEF12-3456-7890-ABCD-EF1234567890","boot":"boot-session","name":"Windows fixture","hardware":"12345678-1234-1234-1234-123456789ABC"}"#,
    )?;
    assert_eq!(identity.platform, "windows");
    assert_eq!(identity.name, "Windows fixture");
    assert_eq!(identity.boot, "boot-session");
    assert_eq!(identity.source, "ABCDEF12-3456-7890-ABCD-EF1234567890");
    let hardware = identity.hardware.ok_or("hardware claim")?;
    assert_eq!(hardware.kind, api::HostIdentityKind::HardwareUuid as i32);
    assert_eq!(hardware.namespace, "smbios/system-uuid");
    assert_eq!(
        hardware.digest,
        crate::digest("12345678-1234-1234-1234-123456789abc")
    );
    let installation = identity.installation.ok_or("installation claim")?;
    assert_eq!(
        installation.kind,
        api::HostIdentityKind::InstallationId as i32
    );
    assert_eq!(installation.namespace, "windows/machine-guid");
    assert_eq!(
        installation.digest,
        crate::digest("abcdef12-3456-7890-abcd-ef1234567890")
    );
    Ok(())
}

// Readable macOS/Linux source paths must retain verified coverage even on hosts running another OS.
#[tokio::test]
async fn readable_unix_socket_and_route_sources_remain_verified() -> Result<()> {
    const MAC: &[(&str, &str)] = &[
        (
            "/usr/sbin/lsof",
            "p17\ncweb\nf1\ntIPv4\nn*:443\nTST=LISTEN\n",
        ),
        (
            "/usr/sbin/netstat",
            "Proto Recv-Q Send-Q Local Address Foreign Address (state)\ntcp4 0 0 *.443 *.* LISTEN\n",
        ),
        (
            "/usr/sbin/netstat",
            "Proto Recv-Q Send-Q Local Address Foreign Address (state)\nudp4 0 0 *.5353 *.*\n",
        ),
        (
            "/usr/sbin/netstat",
            "Destination Gateway Flags Netif\n192.0.2/24 192.0.2.1 UG en0\n",
        ),
        (
            "/usr/sbin/netstat",
            "Destination Gateway Flags Netif\n2001:db8::/64 fe80::1 UG en0\n",
        ),
    ];
    const LINUX: &[(&str, &str)] = &[
        ("ss", "tcp LISTEN 0 128 0.0.0.0:443 0.0.0.0:*\n"),
        ("ss", "tcp LISTEN 0 128 [::]:443 [::]:*\n"),
        (
            "ip",
            r#"[{"dst":"192.0.2.0/24","gateway":"192.0.2.1","dev":"eth0"}]"#,
        ),
        ("ip", r#"[{"dst":"2001:db8::/64","dev":"eth0"}]"#),
    ];
    for (platform, inputs) in [("macos", MAC), ("linux", LINUX)] {
        let mut report = api::HostReport {
            platform: platform.into(),
            boot_basis: "fixture-boot".into(),
            network: Some(api::HostNetwork::default()),
            ..Default::default()
        };
        let mut runner = Runner::scripted(inputs, 16 * 1024 * 1024);
        let sockets = sockets(&mut runner, &mut report).await;
        result(&mut report, "sockets", sockets, "Readable fixture");
        let routes = routes(&mut runner, &mut report).await;
        result(&mut report, "routes", routes, "Readable fixture");
        for module in ["sockets", "routes"] {
            assert_eq!(
                report
                    .coverage
                    .iter()
                    .find(|v| v.module == module)
                    .ok_or("coverage")?
                    .status,
                "verified",
                "{platform}/{module}"
            );
        }
        assert!(!report.binds.is_empty());
        let network = report.network.ok_or("network")?;
        assert!(network.routes_complete);
        assert_eq!(network.routes.len(), 2);
        assert_eq!(network.routes[0].family, "IPv4");
        assert_eq!(network.routes[1].family, "IPv6");
        assert_eq!(runner.budget().0, inputs.len());
    }
    Ok(())
}

// Readable Windows tables must produce verified coverage and preserve their endpoint/route values.
#[tokio::test]
async fn readable_windows_tables_have_verified_coverage() -> Result<()> {
    let mut report = api::HostReport {
        boot_basis: "fixture-boot".into(),
        platform: "windows".into(),
        network: Some(api::HostNetwork::default()),
        ..Default::default()
    };
    const INPUTS: &[(&str, &str)] = &[
        (
            "Win32_ComputerSystem",
            r#"{"cpus":8,"memory":17179869184,"model":"Fixture CPU"}"#,
        ),
        (
            "Get-NetIPAddress",
            r#"[{"InterfaceIndex":5,"InterfaceAlias":"Ethernet","IPAddress":"192.0.2.5","PrefixLength":24,"State":"Preferred"}]"#,
        ),
        (
            "Get-NetTCPConnection",
            r#"[{"protocol":"tcp","bind":"0.0.0.0","port":443,"pid":17}]"#,
        ),
        (
            "Get-NetRoute",
            r#"[{"DestinationPrefix":"192.0.2.0/24","NextHop":"192.0.2.1","InterfaceIndex":5,"Family":"IPv4","Protocol":"Local","CompartmentId":1}]"#,
        ),
        (
            "Get-NetFirewallProfile",
            r#"[{"Name":"Public","Enabled":"True","Inbound":"Block","Outbound":"Allow"}]"#,
        ),
    ];
    let bytes = INPUTS.iter().map(|(_, output)| output.len()).sum::<usize>();
    let budget = 16 * 1024 * 1024;
    let mut runner = Runner::scripted(INPUTS, budget);
    report.findings.push(finding(
        "installation",
        wire::AssetKind::SoftwareInstallation,
        None,
        "Windows fixture",
    ));
    collect(&mut runner, &mut report).await?;
    assert_eq!(runner.budget(), (5, budget - bytes));
    let network = report.network.as_ref().expect("network");
    assert!(network.routes_complete);
    assert_eq!(network.routes.len(), 1);
    assert_eq!(network.routes[0].destination, "192.0.2.0/24");
    assert_eq!(network.routes[0].interface, "5");
    assert_eq!(report.binds.len(), 1);
    assert_eq!(report.binds[0].value.as_ref().expect("socket").port, 443);
    assert!(report.network.as_ref().expect("network").sockets_complete);
    assert_eq!(
        report
            .coverage
            .iter()
            .filter(|v| ["interfaces", "sockets", "routes", "packet-filter"]
                .contains(&v.module.as_str()))
            .map(|v| (v.module.as_str(), v.status.as_str()))
            .collect::<Vec<_>>(),
        [
            ("interfaces", "verified"),
            ("sockets", "verified"),
            ("routes", "verified"),
            ("packet-filter", "verified")
        ]
    );
    assert!(windows_routes(r#"[{"DestinationPrefix":"192.0.2.0/24"}]"#).is_err());
    assert!(windows_sockets(r#"[{"protocol":"tcp"}]"#, &mut report).is_err());
    Ok(())
}

// Parser failures identify the same native query as command failures without exposing source data.
#[test]
fn windows_identity_parser_errors_name_the_source() {
    for input in [
        "untrusted-private-output",
        "{}",
        r#"{"source":"installation"}"#,
        r#"{"source":"installation","boot":"session"}"#,
    ] {
        let error = windows_identity(input).err().expect("incomplete source");
        assert!(error.contains(WINDOWS_IDENTITY_SOURCE), "{error}");
        assert!(!error.contains("untrusted-private-output"));
    }
}

// Command timeouts leave source coverage unavailable, never verified or a fatal collection status.
#[test]
fn timed_out_sources_are_unavailable_with_safe_command_context() {
    assert_eq!(
        failure_status(
            "Command deadline exceeded (powershell.exe); source: Windows routes (Get-NetRoute)"
        ),
        "unavailable"
    );
    assert_eq!(
        failure_status("Permission denied; source: Windows firewall (Get-NetFirewallProfile)"),
        "blocked"
    );
}

// Exercise the native OS source on each qualified host, without assuming that
// an unreadable or unset hardware UUID exists or inventing one from an address.
#[tokio::test]
async fn native_identity_observation_keeps_layers_separate() -> Result<()> {
    let namespace = match std::env::consts::OS {
        "macos" => "macos/apfs-volume",
        "linux" => "linux/machine-id",
        "windows" => "windows/machine-guid",
        _ => return Err("Unsupported native identity platform".into()),
    };
    let value = match identity(&mut Runner::new()).await {
        Ok(value) => value,
        Err(error) => {
            let dir = tempfile::tempdir().expect("temporary directory");
            let path = dir.path().join("unavailable.omloom");
            assert!(
                crate::tests::source_unavailable(&error),
                "Unexpected identity failure: {error}"
            );
            crate::finish_collection(Err(error), &path)?;
            assert!(!path.exists());
            return Ok(());
        }
    };
    assert!(!value.boot.is_empty());
    if let Some(installation) = value.installation {
        assert!(!value.source.is_empty());
        assert_eq!(installation.namespace, namespace);
        assert_eq!(
            installation.kind,
            api::HostIdentityKind::InstallationId as i32
        );
        assert_eq!(installation.digest.len(), 64);
    } else {
        assert!(value.source.is_empty());
    }
    if let Some(hardware) = value.hardware {
        assert_eq!(hardware.kind, api::HostIdentityKind::HardwareUuid as i32);
        assert_eq!(hardware.quality, api::HostIdentityQuality::Reported as i32);
        assert_eq!(hardware.digest.len(), 64);
        assert_ne!(hardware.namespace, namespace);
    }
    Ok(())
}

fn this_host() -> api::HostReport {
    api::HostReport {
        platform: std::env::consts::OS.into(),
        boot_basis: "this-boot".into(),
        network: Some(api::HostNetwork::default()),
        ..Default::default()
    }
}

// The interface table of the running system is understood, or is reported as
// unavailable; output that cannot be parsed is a defect.
#[tokio::test]
async fn native_interface_table_is_understood() {
    let mut report = this_host();
    let mut excluded = std::collections::BTreeSet::new();
    match interfaces(&mut Runner::new(), &mut report, &mut excluded).await {
        Ok(()) => assert!(
            report
                .findings
                .iter()
                .any(|v| v.kind == wire::AssetKind::Interface as i32)
        ),
        Err(error) => assert!(crate::tests::source_unavailable(&error), "{error}"),
    }
}

// The same for the sockets of the running system.
#[tokio::test]
async fn native_socket_table_is_understood() {
    let outcome = sockets(&mut Runner::new(), &mut this_host()).await;
    if let Err(error) = outcome {
        assert!(crate::tests::source_unavailable(&error), "{error}");
    }
}

// The same for its routes. A table that was read is complete.
#[tokio::test]
async fn native_route_table_is_understood() {
    let mut report = this_host();
    match routes(&mut Runner::new(), &mut report).await {
        Ok(()) => assert!(report.network.expect("network").routes_complete),
        Err(error) => assert!(crate::tests::source_unavailable(&error), "{error}"),
    }
}

// Unset, denied or placeholder permanent IDs leave a useful anonymous subject,
// not a hostname/shape-derived replacement ID. A boot fence remains required.
#[test]
fn absent_windows_ids_do_not_reject_useful_observations() -> Result<()> {
    for source in ["null", "\"\"", "\"00000000-0000-0000-0000-000000000000\""] {
        let identity = windows_identity(&format!(
            "{{\"source\":{source},\"boot\":\"boot-session\",\"name\":\"Same fleet model\",\"hardware\":null}}"
        ))?;
        assert!(identity.source.is_empty());
        assert!(identity.installation.is_none());
        assert!(identity.hardware.is_none());
        assert_eq!(identity.name, "Same fleet model");
        assert_eq!(identity.boot, "boot-session");
    }
    Ok(())
}

// Normalized claims compare across boots, while distinct hardware UUIDs stay distinct.
// A MAC, IP or hostname is never substituted for missing hardware evidence.
#[test]
fn hardware_claims_are_scoped_normalized_and_explicitly_untrusted() {
    let first = hardware_claim("smbios/system-uuid", "8D60C19A-489A-40C9-B381-D97E5D568DF8")
        .expect("source UUID");
    let second = hardware_claim("smbios/system-uuid", "8d60c19a-489a-40c9-b381-d97e5d568df8")
        .expect("source UUID");
    assert_eq!(first, second);
    let other = hardware_claim("smbios/system-uuid", "11111111-2222-4333-8444-555555555555")
        .expect("distinct source UUID");
    assert_ne!(first.digest, other.digest);
    assert_eq!(first.quality, api::HostIdentityQuality::Reported as i32);
    assert_eq!(first.digest.len(), 64);
    assert!(!first.digest.contains("8d60c19a"));
    assert_ne!(first.namespace, "apple/platform-uuid");
    for unknown in [
        "",
        "192.0.2.1",
        "To be filled by OEM",
        "00000000-0000-0000-0000-000000000000",
        "ffffffff-ffff-ffff-ffff-ffffffffffff",
    ] {
        assert!(hardware_claim("smbios/system-uuid", unknown).is_none());
    }
}

// An installation ID remains a distinct namespace and layer even when a source
// happens to report the same bytes as its hardware UUID.
#[test]
fn installation_claims_do_not_collapse_into_hardware_identity() {
    let raw = "8d60c19a-489a-40c9-b381-d97e5d568df8";
    let hardware = hardware_claim("smbios/system-uuid", raw).expect("UUID");
    let installation = identity_claim(
        api::HostIdentityKind::InstallationId,
        "windows/machine-guid",
        raw,
    )
    .expect("installation");
    assert_eq!(hardware.digest, installation.digest);
    assert_ne!(hardware.namespace, installation.namespace);
    assert_ne!(hardware.kind, installation.kind);
    assert!(
        identity_claim(
            api::HostIdentityKind::InstallationId,
            "linux/machine-id",
            "\n"
        )
        .is_err()
    );
}

// Equivalent UUID spellings must match without invalidating the native digest
// already emitted for each installation namespace.
#[test]
fn installation_uuid_spellings_preserve_native_digests() {
    let uuid = uuid::Uuid::parse_str("8d60c19a-489a-40c9-b381-d97e5d568df8").expect("fixture UUID");
    for namespace in [
        "linux/machine-id",
        "windows/machine-guid",
        "macos/apfs-volume",
    ] {
        let compact = installation_claim(namespace, &uuid.simple().to_string()).expect("compact");
        let hyphenated = installation_claim(namespace, &uuid.to_string()).expect("hyphenated");
        assert_eq!(compact.digest, hyphenated.digest, "{namespace}");
        let native = if namespace == "linux/machine-id" {
            uuid.simple().to_string()
        } else {
            uuid.to_string()
        };
        assert_eq!(compact.digest, super::super::digest(&native));
    }
}

// Optional identity commands can fail independently. Their sanitized errors
// must reach coverage instead of certifying a complete source basis.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn mac_identity_failure_preserves_source_coverage() -> Result<()> {
    const INPUTS: &[(&str, &str)] = &[
        ("unavailable-ioreg-fixture", ""),
        (
            "/usr/sbin/diskutil",
            "Volume UUID: 8d60c19a-489a-40c9-b381-d97e5d568df8\n",
        ),
        ("/usr/sbin/sysctl", "same-boot"),
        ("/usr/sbin/sysctl", "Fixture Mac"),
    ];
    let value = identity(&mut Runner::scripted(INPUTS, 16 * 1024 * 1024)).await?;
    assert!(
        value
            .coverage
            .iter()
            .any(|c| c.module == "hardware-identity"
                && c.status == "partial"
                && c.detail.contains("ioreg"))
    );
    assert!(value.installation.is_some());
    Ok(())
}

// A partial macOS basis must not introduce a new apparently qualified mapping
// namespace; complete hardware/volume inputs retain the established source form.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn mac_incomplete_identity_is_anonymous() -> Result<()> {
    const INPUTS: &[(&str, &str)] = &[
        ("unavailable-ioreg-fixture", ""),
        (
            "/usr/sbin/diskutil",
            "Volume UUID: 8d60c19a-489a-40c9-b381-d97e5d568df8\n",
        ),
        ("/usr/sbin/sysctl", "same-boot"),
        ("/usr/sbin/sysctl", "Fixture Mac"),
    ];
    let value = identity(&mut Runner::scripted(INPUTS, 16 * 1024 * 1024)).await?;
    assert!(value.source.is_empty());
    const COMPLETE: &[(&str, &str)] = &[
        (
            "/usr/sbin/ioreg",
            "\"IOPlatformUUID\" = \"8d60c19a-489a-40c9-b381-d97e5d568df8\"\n",
        ),
        (
            "/usr/sbin/diskutil",
            "Volume UUID: 18e80235-4cb2-4648-b710-7e327d577878\n",
        ),
        ("/usr/sbin/sysctl", "same-boot"),
        ("/usr/sbin/sysctl", "Fixture Mac"),
    ];
    assert_eq!(
        identity(&mut Runner::scripted(COMPLETE, 16 * 1024 * 1024))
            .await?
            .source,
        "8d60c19a-489a-40c9-b381-d97e5d568df8/18e80235-4cb2-4648-b710-7e327d577878"
    );
    const MISSING_VOLUME: &[(&str, &str)] = &[
        (
            "/usr/sbin/ioreg",
            "\"IOPlatformUUID\" = \"8d60c19a-489a-40c9-b381-d97e5d568df8\"\n",
        ),
        ("unavailable-diskutil-fixture", ""),
        ("/usr/sbin/sysctl", "same-boot"),
        ("/usr/sbin/sysctl", "Fixture Mac"),
    ];
    let value = identity(&mut Runner::scripted(MISSING_VOLUME, 16 * 1024 * 1024)).await?;
    assert!(value.source.is_empty());
    assert!(value.hardware.is_some());
    assert!(
        value
            .coverage
            .iter()
            .any(|c| c.module == "installation-identity"
                && c.status == "partial"
                && c.detail.contains("diskutil"))
    );
    Ok(())
}
