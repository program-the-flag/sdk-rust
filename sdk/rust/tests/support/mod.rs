use std::path::Path;

pub fn read_fixture(name: &str) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let local = root.join("fixtures/v2");
    let directory = if local.is_dir() {
        local
    } else {
        root.join("../../protocol/fixtures/v2")
    };
    let path = directory.join(name);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("could not read {}: {error}", path.display()))
}
