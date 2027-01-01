//! Writes the licences of all libraries inside the app into one file, for the package:
//! `cargo run -p ipanatv-core --example licences -- <target> <package> <file> [<name> <licence file>]...`
//! What comes from elsewhere than Cargo is given at the end. Every text stands there once, below the
//! names of those that it is for, and a form feed is between them. Fails if a library has no licence.
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [target, package, out, more @ ..] = &args[..] else { panic!("Usage: licences <target> <package> <file> [<name> <licence file>]...") };
    let run = Command::new(env!("CARGO")).args(["metadata", "--locked", "--format-version", "1", "--filter-platform", target]).output().expect("cargo metadata");
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    let all: Value = serde_json::from_slice(&run.stdout).expect("cargo metadata");
    let packages: BTreeMap<&str, &Value> = list(&all["packages"]).map(|p| (text(&p["id"]), p)).collect();
    let nodes: BTreeMap<&str, &Value> = list(&all["resolve"]["nodes"]).map(|n| (text(&n["id"]), n)).collect();

    // Everything that the package needs, but not what only its tests or its making do.
    let first = packages.iter().find(|(_, p)| text(&p["name"]) == package).expect("no such package").0;
    let (mut inside, mut open) = (vec![], vec![*first]);
    while let Some(id) = open.pop() {
        if inside.contains(&id) {
            continue;
        }
        inside.push(id);
        let needed = list(&nodes[id]["deps"]).filter(|d| list(&d["dep_kinds"]).any(|k| k["kind"].is_null()));
        open.extend(needed.map(|d| text(&d["pkg"])));
    }

    let apache = packages.values().flat_map(|p| files(p)).find(|(name, text)| name.contains("APACHE") && text.contains("END OF TERMS")).expect("the Apache licence").1;
    let boost = packages.values().filter(|p| text(&p["license"]) == "BSL-1.0").flat_map(|p| files(p)).find(|(_, text)| text.starts_with("Boost Software License - Version 1.0")).map(|f| f.1);
    let mut texts: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for p in inside.iter().map(|id| packages[id]).filter(|p| !p["source"].is_null()) {
        let (name, licence) = (format!("{} {}", text(&p["name"]), text(&p["version"])), text(&p["license"]));
        let mut own = files(p);
        // Where there is a choice, it is the shortest one.
        if !licence.contains("AND") && own.iter().any(|f| f.0.contains("MIT")) {
            own.retain(|f| f.0.contains("MIT"));
        }
        // Some leave the text out, and name it only.
        if !own.iter().any(|f| !f.0.contains("FONTS")) {
            let same = if licence.contains("Apache-2.0") { Some(&apache) } else if licence == "BSL-1.0" { boost.as_ref() } else { None };
            own.push(("SAME".into(), same.unwrap_or_else(|| panic!("{name} has no licence file: {licence}")).clone()));
        }
        for (_, text) in own {
            texts.entry(text).or_default().push(name.clone());
        }
    }
    for pair in more.chunks(2) {
        let text = if pair[1] == "Apache-2.0" { apache.clone() } else { std::fs::read_to_string(&pair[1]).expect("the licence file") };
        texts.entry(text).or_default().insert(0, pair[0].clone());
    }
    // Inside every app, for suggested passwords.
    texts.insert("By the Electronic Frontier Foundation, https://www.eff.org/dice. Used under the Creative Commons Attribution 3.0 United States licence, https://creativecommons.org/licenses/by/3.0/us/. Four words with a hyphen were left out.".into(), vec!["EFF large word list".into()]);
    let mut parts: Vec<String> = texts.into_iter().map(|(text, mut names)| {
        names.dedup();
        format!("{}\n\n{}\n", names.join(", "), text.trim())
    }).collect();
    parts.sort_by_key(|p| p.to_lowercase());
    std::fs::write(out, parts.join("\n\u{c}\n")).expect("could not write");
    println!("{} libraries, {} texts", inside.len(), parts.len());
}

fn list(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

/// The licence files of a library with their names, and those of the fonts that it brings.
fn files(package: &Value) -> Vec<(String, String)> {
    let folder = Path::new(text(&package["manifest_path"])).parent().unwrap_or(Path::new("."));
    let named = |folder: &Path, fonts: bool| -> Vec<(String, String)> {
        let mut all: Vec<_> = std::fs::read_dir(folder).into_iter().flatten().flatten().filter(|f| f.path().is_file()).filter_map(|f| {
            let name = f.file_name().to_string_lossy().to_uppercase();
            let is = if fonts { name.ends_with(".TXT") } else { ["LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE"].iter().any(|s| name.starts_with(s)) };
            let text = is.then(|| std::fs::read_to_string(f.path()).ok())??;
            Some((if fonts { format!("FONTS {name}") } else { name }, text.replace("\r\n", "\n").replace('\u{c}', "")))
        }).collect();
        all.sort();
        all
    };
    let mut all = named(folder, false);
    all.extend(named(&folder.join("fonts"), true));
    all
}
