//! The data layer against `bootc status --json` documents.

use std::path::PathBuf;

use tuna_system_core::{BootcHost, GoBack, ParseError, SystemState, UpdateState};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests")
}

fn fixture(name: &str) -> String {
    std::fs::read_to_string(root().join("fixtures/bootc").join(name)).unwrap()
}

fn state(name: &str) -> SystemState {
    SystemState::from_host(&BootcHost::parse(&fixture(name)).unwrap())
}

fn managed(name: &str) -> tuna_system_core::Managed {
    match state(name) {
        SystemState::Managed(m) => *m,
        other => panic!("{name}: expected a managed system, got {other:?}"),
    }
}

#[test]
fn schema_matches_fixtures() {
    let schema: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(root().join("schema/host-v1.schema.json")).unwrap(),
    )
    .unwrap();
    let validator = jsonschema::validator_for(&schema).unwrap();
    let mut checked = 0;
    for entry in std::fs::read_dir(root().join("fixtures/bootc")).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap().to_string();
        if !name.ends_with(".json") || name == "malformed.json" || name == "not-bootc-api.json" {
            continue;
        }
        let doc: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let errors: Vec<String> = validator.iter_errors(&doc).map(|e| e.to_string()).collect();
        assert!(
            errors.is_empty(),
            "{name} breaks the bootc schema: {errors:?}"
        );
        checked += 1;
    }
    assert!(checked >= 10, "only {checked} fixtures were checked");
}

#[test]
fn up_to_date_system() {
    let m = managed("up-to-date.json");
    assert_eq!(m.running.version.as_deref(), Some("44.20261128.0"));
    assert_eq!(
        m.running.reference.as_deref(),
        Some("ghcr.io/tuna-os/bonito:gnome")
    );
    assert_eq!(
        m.running.built.unwrap().to_rfc3339(),
        "2026-11-28T03:12:45+00:00"
    );
    assert_eq!(m.running.short_digest(), "aaaaaaaaaaaa");
    assert_eq!(m.update, UpdateState::NoneKnown);
    assert!(
        matches!(m.previous, GoBack::Available(ref v) if v.version.as_deref() == Some("44.20261120.0"))
    );
    assert!(!m.has_local_changes);
}

#[test]
fn an_update_that_a_check_found() {
    let m = managed("update-available.json");
    match m.update {
        UpdateState::Available(v) => assert_eq!(v.version.as_deref(), Some("44.20261129.0")),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_staged_update_waits_for_a_restart() {
    let m = managed("update-staged.json");
    assert!(matches!(m.update, UpdateState::Ready(_)));
}

#[test]
fn a_staged_download_only_update_is_still_available() {
    let mut doc: serde_json::Value = serde_json::from_str(&fixture("update-staged.json")).unwrap();
    doc["status"]["staged"]["downloadOnly"] = true.into();
    let host = BootcHost::parse(&doc.to_string()).unwrap();

    match SystemState::from_host(&host) {
        SystemState::Managed(m) => match m.update {
            UpdateState::Available(v) => {
                assert_eq!(v.version.as_deref(), Some("44.20261129.0"));
            }
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    }
}

#[test]
fn short_digest_handles_short_non_sha_and_multibyte_values() {
    let version = |digest: &str| tuna_system_core::Version {
        version: None,
        built: None,
        digest: digest.to_string(),
        reference: None,
        architecture: None,
    };

    assert_eq!(version("sha256:abc").short_digest(), "abc");
    assert_eq!(
        version("not-a-sha256-prefix-123").short_digest(),
        "not-a-sha256"
    );
    assert_eq!(
        version(&format!("sha256:a{}", "界".repeat(12))).short_digest(),
        format!("a{}", "界".repeat(11))
    );
}

#[test]
fn a_queued_rollback() {
    let m = managed("rollback-queued.json");
    assert!(matches!(m.previous, GoBack::Queued(_)));
}

#[test]
fn a_new_install_has_nothing_to_go_back_to() {
    let m = managed("first-boot-no-rollback.json");
    assert_eq!(m.previous, GoBack::Unavailable);
}

#[test]
fn a_live_session_changes_nothing() {
    assert_eq!(state("live-session.json"), SystemState::LiveSession);
}

#[test]
fn real_output_of_a_machine_that_is_not_booted_from_an_image() {
    // Captured from bootc 1.17.1 in a container.
    let text = fixture("not-booted.json");
    let host = BootcHost::parse(&text).unwrap();
    assert!(!host.is_bootc_system());
    assert_eq!(SystemState::from_host(&host), SystemState::NotImage);
}

#[test]
fn a_booted_host_is_a_bootc_system() {
    let host = BootcHost::parse(&fixture("up-to-date.json")).unwrap();
    assert!(host.is_bootc_system());
}

#[test]
fn composefs_entry_without_a_version() {
    let m = managed("composefs-no-version.json");
    assert_eq!(m.running.version, None);
    assert_eq!(m.running.built, None);
    assert_eq!(m.running.short_digest(), "cccccccccccc");
}

#[test]
fn newer_bootc_fields_do_not_break_reading() {
    let m = managed("unknown-fields.json");
    assert!(matches!(m.update, UpdateState::Available(_)));
}

#[test]
fn local_changes_are_flagged() {
    assert!(managed("local-changes.json").has_local_changes);
}

#[test]
fn the_same_image_as_an_update_is_no_update() {
    let mut doc: serde_json::Value =
        serde_json::from_str(&fixture("update-available.json")).unwrap();
    let digest = doc["status"]["booted"]["image"]["imageDigest"].clone();
    doc["status"]["booted"]["cachedUpdate"]["imageDigest"] = digest;
    let host = BootcHost::parse(&doc.to_string()).unwrap();
    match SystemState::from_host(&host) {
        SystemState::Managed(m) => assert_eq!(m.update, UpdateState::NoneKnown),
        other => panic!("{other:?}"),
    }
}

#[test]
fn bad_input_is_an_error_not_a_panic() {
    assert!(matches!(
        BootcHost::parse(&fixture("malformed.json")),
        Err(ParseError::Malformed(_))
    ));
    assert!(matches!(
        BootcHost::parse(&fixture("not-bootc-api.json")),
        Err(ParseError::UnknownApi(_))
    ));
    assert!(matches!(
        BootcHost::parse(""),
        Err(ParseError::Malformed(_))
    ));
    assert!(BootcHost::parse("[]").is_err());
}
