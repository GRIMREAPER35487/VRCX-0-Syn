//! Guards against palette lookups the colour export can't answer: a
//! `get("name/NN")` that isn't an exported step panics in debug builds
//! (`unknown colour`). Use `alpha("name", NN.)` for any other step.

use std::collections::HashSet;
use std::path::Path;

const COLORS_JSON: &str = include_str!("../../native-kit/assets/vrcx-0-colors.json");

fn exported() -> HashSet<String> {
    let value: serde_json::Value = serde_json::from_str(COLORS_JSON).unwrap();
    ["light", "dark"]
        .iter()
        .filter_map(|mode| value.get(mode).and_then(|m| m.as_object()))
        .flat_map(|m| m.keys().cloned())
        .collect()
}

fn scan(dir: &Path, known: &HashSet<String>, bad: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            scan(&path, known, bad);
            continue;
        }
        if path.extension().and_then(|e| e.to_str()) != Some("rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        for (line_no, line) in text.lines().enumerate() {
            let mut rest = line;
            while let Some(at) = rest.find(".get(\"") {
                rest = &rest[at + 6..];
                let Some(end) = rest.find('"') else { break };
                let name = &rest[..end];
                let alpha_step = name.split_once('/').is_some_and(|(base, n)| {
                    !base.is_empty()
                        && base.chars().all(|c| c.is_ascii_lowercase() || c == '-')
                        && !n.is_empty()
                        && n.chars().all(|c| c.is_ascii_digit())
                });
                if alpha_step && !known.contains(name) {
                    bad.push(format!("{}:{} {name}", path.display(), line_no + 1));
                }
            }
        }
    }
}

#[test]
fn every_alpha_step_lookup_is_exported() {
    let known = exported();
    let mut bad = Vec::new();
    scan(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &known,
        &mut bad,
    );
    assert!(
        bad.is_empty(),
        "use palette.alpha(name, NN.) for these:\n{}",
        bad.join("\n")
    );
}
