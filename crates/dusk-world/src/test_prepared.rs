//! The prepared client resources this crate's worldgen and level tests read.
//!
//! The root is `DUSK_TEST_RESOURCES`, else `DUSK_RESOURCES`, else the
//! checkout's `.local/dusk-client/<vanilla version>`. Tests that need those
//! resources go through [`mandatory_prepared_root`], which panics naming the
//! missing path instead of letting a test pass by skipping: such tests are
//! `#[ignore = "daily"]`, so a plain run without prepared data passes by
//! ignoring them and the daily run, which prepares the data, must pass them.
use std::path::{Path, PathBuf};

/// The prepared resources root, without demanding any file under it.
pub(crate) fn prepared_root() -> PathBuf {
    std::env::var_os("DUSK_TEST_RESOURCES")
        .or_else(|| std::env::var_os("DUSK_RESOURCES"))
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../.local/dusk-client")
                .join(dusk_core::VANILLA_VERSION)
        })
}

/// The prepared root, panicking naming `required` when it is not there.
pub(crate) fn mandatory_prepared_root(required: &str) -> PathBuf {
    let root = prepared_root();
    let missing = root.join(required);
    assert!(
        missing.exists(),
        "prepared test resources missing: {} (set DUSK_TEST_RESOURCES or \
         DUSK_RESOURCES, or prepare the client resources in this checkout)",
        missing.display()
    );
    root
}
