//! `KYMO_INSTANCE_MAX_MEMORY_MB`: the most memory one instance may ask for.

use kymo_server::challenge_store::caps_from_env_value;

#[test]
fn memory_ceiling_defaults_to_2048() {
    assert_eq!(caps_from_env_value(None).map(|c| c.max_memory_mb), Ok(2048));
    assert_eq!(
        caps_from_env_value(Some("  ")).map(|c| c.max_memory_mb),
        Ok(2048)
    );
}

#[test]
fn memory_ceiling_can_be_raised_for_a_windows_machine() {
    let caps = caps_from_env_value(Some("4096")).expect("4096 is allowed");
    assert_eq!(caps.max_memory_mb, 4096);
    // The other ceilings are untouched.
    assert_eq!(caps.max_cpu_millis, 4000);
    assert_eq!(caps.max_pids, 512);
}

#[test]
fn memory_ceiling_refuses_nonsense() {
    for bad in ["abc", "0", "8", "-1", "999999999", "4096MB"] {
        assert!(
            caps_from_env_value(Some(bad)).is_err(),
            "{bad} must be refused"
        );
    }
}
