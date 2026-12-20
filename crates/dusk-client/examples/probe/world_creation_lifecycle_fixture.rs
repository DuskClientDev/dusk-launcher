//! Companion of tools/test_world_creation_lifecycle_parity.py: for each case, whether Dusk's
//! world creation counts the selected dimensions (`save::dimensions_unstable`) or the enabled
//! feature flags (`title::experimental_flag`) as experimental.
use std::{collections::BTreeMap, error::Error, fmt::Write};

pub fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = crate::args().collect();
    let mut output = String::new();
    for line in std::fs::read_to_string(&args[1])?.lines() {
        let fields: Vec<&str> = line.splitn(3, '\t').collect();
        let experimental = match fields[0] {
            "dims" => {
                let stems: serde_json::Map<String, serde_json::Value> =
                    serde_json::from_str(fields[2])?;
                let dimensions: BTreeMap<String, _> = stems
                    .iter()
                    .map(|(key, stem)| (key.clone(), dusk_client::save::json_tag(stem)))
                    .collect();
                dusk_client::save::dimensions_unstable(&dimensions)
            }
            "flags" => (fields[2].split(',').filter(|name| !name.is_empty()))
                .any(dusk_client::title::experimental_flag),
            _ => return Err("unknown case".into()),
        };
        writeln!(output, "== {}\nexperimental {experimental}", fields[1])?;
    }
    std::fs::write(&args[2], output)?;
    Ok(())
}
