//! Regression: vars aliasing the same underlying signal share a
//! SignalRef. wellen `load_signals` sorts + deduplicates requested
//! ids, so zipping its result positionally against matched vars
//! shifts every value after the alias (entries[6].pc reported the
//! num_misc_dests value, state_count vanished). Values must be
//! mapped back by SignalRef.

use std::process::Command;

#[test]
fn aliased_struct_array_values_not_shifted() {
    let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/rob_alias.vcd");
    let out = Command::new(env!("CARGO_BIN_EXE_wellen-cli"))
        .args([fixture, "--match", "rob", "--range", "0", "0", "1"])
        .output()
        .expect("run wellen-cli");
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let text = String::from_utf8(out.stdout).expect("utf8 stdout");
    for expected in [
        "rob.state_rob_entries[5].pc=0x8000000000000000",
        "rob.state_rob_entries[5].num_misc_dests=0x12",
        "rob.state_rob_entries[6].pc=0x8000000000000000",
        "rob.state_rob_entries[6].num_misc_dests=0x3",
        "rob.state_count=0x5",
    ] {
        assert!(text.contains(expected), "missing {expected} in:\n{text}");
    }
}
