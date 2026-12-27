//! Run the same lightweight driver checks standalone or in the macOS suite.
#![cfg(all(target_os = "macos", feature = "markdown-editor"))]

use std::process::Command;

fn run(case: &str) {
    let output = Command::new("/bin/sh")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(["tests/iteration.sh", case])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{case} failed\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn build_driver_preserves_the_cargo_toolchain_and_job_limit() {
    run("iteration");
}

#[test]
fn build_lock_blocks_other_checkouts_before_they_start_building() {
    run("lock");
}

#[test]
fn delegated_workers_cannot_build_or_bypass_the_driver() {
    run("roles");
}

#[test]
fn only_publish_a_verified_package_once_per_input_set() {
    run("final");
}
