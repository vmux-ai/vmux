use super::Workspace;

const LEGACY_DEBT_REL_PATH: &str = "crates/sdk/vmux_dx/lints/pure_data.debt";
const DEBT_DIR_REL_PATH: &str = "crates/sdk/vmux_dx/lints/debt/pure_data";

#[test]
fn pure_data_debt_is_permanently_retired() {
    let root = Workspace::current().0;
    assert!(
        !root.join(LEGACY_DEBT_REL_PATH).exists(),
        "pure_data debt is permanently retired; do not restore {LEGACY_DEBT_REL_PATH}"
    );
    assert!(
        !root.join(DEBT_DIR_REL_PATH).exists(),
        "pure_data debt is permanently retired; do not restore {DEBT_DIR_REL_PATH}"
    );
}
