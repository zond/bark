//! Every citation of the specification names a heading that exists. The
//! specification is the files of [`SPECS`], whose headings are unique across
//! them, so that a citation need not say which file. What a node does that
//! no other device depends on is [`NODE`], cited as `node.md` and the heading.
//!
//! The spec cites its own sections by markdown link (`[owner](#owner)`); the
//! rest of the repository cites them by heading name (`spec "Owner"`, or a
//! list `spec "Owner", "Delivery queue"`). Section numbers are not used, so
//! that moving a section breaks no reference; a renamed heading fails here.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

const SPECS: &[&str] = &["docs/protocol.md", "docs/phone-link.md", "docs/usb.md"];
/// The node's own business: not specification, and cited as `node.md "Heading"`.
const NODE: &str = "docs/node.md";
const SKIP_DIRS: &[&str] = &[
    ".git",
    "target",
    "vendor",
    ".claude",
    ".notes",
    "build",
    ".dart_tool",
];
const SEPARATORS: &[&str] = &[", and ", ", ", " and ", " to ", " or "];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace root")
        .to_path_buf()
}

/// The anchor a markdown renderer gives a heading.
fn anchor(name: &str) -> String {
    name.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == ' ' || *c == '-' || *c == '_')
        .map(|c| if c == ' ' { '-' } else { c })
        .collect()
}

fn headings(spec: &str) -> Vec<String> {
    spec.lines()
        .filter(|l| l.starts_with("## ") || l.starts_with("### ") || l.starts_with("#### "))
        .map(|l| l.trim_start_matches('#').trim().to_string())
        .collect()
}

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("readable directory") {
        let path = entry.expect("directory entry").path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if path.is_dir() {
            if !SKIP_DIRS.contains(&name) {
                files(&path, out);
            }
        } else if [".rs", ".md", ".toml", ".dart"]
            .iter()
            .any(|e| name.ends_with(e))
        {
            out.push(path);
        }
    }
}

/// The names cited after each `word "`, with the list that may follow it;
/// `word` is `spec` or `node.md`, and is no part of a longer word.
fn cited_names(text: &str, word: &str) -> Vec<String> {
    let lower = text.to_ascii_lowercase();
    let opening = format!("{word} \"");
    let mut names = Vec::new();
    let mut from = 0;
    while let Some(i) = lower[from..].find(&opening) {
        let mut at = from + i + word.len() + 1;
        let alone = !lower[..from + i]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_alphanumeric() || c == '_');
        if !alone {
            from = at;
            continue;
        }
        loop {
            let rest = &text[at + 1..];
            let Some(end) = rest.find('"') else { break };
            names.push(unwrapped(&rest[..end]));
            at += 1 + end + 1;
            match continuation(&text[at..]) {
                Some(skip) => at += skip,
                None => break,
            }
        }
        from = at;
    }
    names
}

/// A cited name as written, with a line break inside it, and the comment
/// marker that follows the break, read as one space.
fn unwrapped(name: &str) -> String {
    let mut lines = name.lines().map(|l| {
        let l = l.trim();
        ["//!", "///", "//", "#"]
            .iter()
            .find_map(|m| l.strip_prefix(m))
            .unwrap_or(l)
            .trim()
    });
    let first = name.lines().next().unwrap_or("").trim_end().to_string();
    lines.next();
    lines.fold(first, |all, l| all + " " + l)
}

/// How far a list of cited names continues to its next quoted name, which
/// may sit on the next line of a comment.
fn continuation(next: &str) -> Option<usize> {
    let sep = SEPARATORS.iter().find(|s| next.starts_with(s.trim_end()))?;
    let mut rest = &next[sep.trim_end().len()..];
    let blank = rest.len() - rest.trim_start().len();
    if blank == 0 {
        return None;
    }
    let broke = rest[..blank].contains('\n');
    rest = rest.trim_start();
    if broke {
        for marker in ["//!", "///", "//", "#"] {
            if let Some(r) = rest.strip_prefix(marker) {
                rest = r.trim_start();
                break;
            }
        }
    }
    rest.starts_with('"').then(|| next.len() - rest.len())
}

/// Section numbers a reader would take for the spec's.
fn numbered_citations(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    for prefix in ["spec §", "design §", "protocol §", "spec's §", "design's §"] {
        for (i, _) in text.match_indices(prefix) {
            let before = text[..i].chars().next_back();
            if !matches!(before, Some(c) if c.is_alphanumeric() || c == '-') {
                found.push(text[i..].chars().take(prefix.len() + 6).collect());
            }
        }
    }
    found
}

/// Each file of the specification: its name in `docs/`, and its text.
fn specs() -> Vec<(&'static str, String)> {
    SPECS
        .iter()
        .chain([&NODE])
        .map(|rel| {
            let name = rel.rsplit('/').next().expect("a file name");
            (name, fs::read_to_string(root().join(rel)).expect("spec"))
        })
        .collect()
}

/// The anchors of each file of the specification, by its name.
fn spec_anchors() -> Vec<(&'static str, HashSet<String>)> {
    specs()
        .iter()
        .map(|(name, text)| (*name, headings(text).iter().map(|h| anchor(h)).collect()))
        .collect()
}

#[test]
fn spec_headings_are_unique() {
    let mut seen = HashSet::new();
    for (name, text) in specs() {
        for h in headings(&text) {
            assert!(
                seen.insert(anchor(&h)),
                "{name}: heading {h:?} is not unique"
            );
        }
    }
}

#[test]
fn spec_links_resolve() {
    let anchors = spec_anchors();
    for (name, spec) in specs() {
        // A link within the file, and one into another file of the
        // specification.
        for (i, _) in spec.match_indices("](") {
            let rest = &spec[i + 2..];
            let target = &rest[..rest.find(')').expect("closed link")];
            let Some((file, heading)) = target.split_once('#') else {
                continue;
            };
            let file = if file.is_empty() { name } else { file };
            let Some((_, known)) = anchors.iter().find(|(n, _)| *n == file) else {
                continue;
            };
            assert!(
                known.contains(heading),
                "{name}: no heading for link {target}"
            );
        }
        // A section number left in the spec is a datasheet's, or a volume's
        // of the Bluetooth Core Specification.
        for (i, _) in spec.match_indices('§') {
            let before: String = spec[..i]
                .chars()
                .rev()
                .take(40)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            assert!(
                before.contains("datasheet") || before.contains("Vol "),
                "{name}: numbered reference after {before:?}"
            );
        }
    }
}

/// The citations in `text` that name no heading of the spec.
fn stale(rel: &str, text: &str, names: &HashSet<String>) -> Vec<String> {
    let mut bad = Vec::new();
    for name in cited_names(text, "spec") {
        if !names.contains(&name) {
            bad.push(format!("{rel}: spec \"{name}\""));
        }
    }
    let node = node_names();
    for name in cited_names(text, "node.md") {
        if !node.contains(&name) {
            bad.push(format!("{rel}: node.md \"{name}\""));
        }
    }
    for (file, anchors) in spec_anchors() {
        let link = format!("{file}#");
        for (i, _) in text.match_indices(&link) {
            let rest = &text[i + link.len()..];
            let end = rest
                .find(|c: char| !(c.is_alphanumeric() || c == '-' || c == '_'))
                .unwrap_or(rest.len());
            if !anchors.contains(&rest[..end]) {
                bad.push(format!("{rel}: {link}{}", &rest[..end]));
            }
        }
    }
    for n in numbered_citations(text) {
        bad.push(format!("{rel}: numbered citation {n:?}"));
    }
    bad
}

fn node_names() -> HashSet<String> {
    let text = fs::read_to_string(root().join(NODE)).expect("the node's file");
    headings(&text).into_iter().collect()
}

fn spec_names() -> HashSet<String> {
    specs()
        .iter()
        .filter(|(name, _)| !NODE.ends_with(name))
        .flat_map(|(_, text)| headings(text))
        .collect()
}

#[test]
fn repository_citations_resolve() {
    let root = root();
    let names = spec_names();
    let mut paths = Vec::new();
    files(&root, &mut paths);
    let mut bad = Vec::new();
    for path in paths {
        let rel = path
            .strip_prefix(&root)
            .expect("under root")
            .to_string_lossy()
            .to_string();
        if SPECS.contains(&rel.as_str()) || rel == NODE || rel.ends_with("tests/spec_refs.rs") {
            continue;
        }
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        bad.extend(stale(&rel, &text, &names));
    }
    assert!(bad.is_empty(), "stale spec citations:\n{}", bad.join("\n"));
}

#[test]
fn citations_parse() {
    let names = cited_names(
        "as in spec \"Owner\", \"Delivery queue\" and \"Hop count\"; spec \"Nope\" step 6,\n\
         /// (spec \"Delivery\",\n/// \"Bounds\") and \"not cited\"",
        "spec",
    );
    assert_eq!(
        names,
        [
            "Owner",
            "Delivery queue",
            "Hop count",
            "Nope",
            "Delivery",
            "Bounds"
        ]
    );
    assert_eq!(anchor("Positions on the wire"), "positions-on-the-wire");
    assert_eq!(anchor("Hand-over"), "hand-over");
}

#[test]
fn a_stale_citation_fails() {
    let names = spec_names();
    assert!(stale("x", "(spec \"Owner\", \"Hand-over\")", &names).is_empty());
    assert_eq!(stale("x", "(spec \"Owner\", \"Owners\")", &names).len(), 1);
    assert_eq!(
        stale("x", "see protocol.md#no-such-heading", &names).len(),
        1
    );
    assert_eq!(stale("x", "as design §9.3 says", &names).len(), 1);
}
