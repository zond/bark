//! The firmware's scripts pack, sign and size an image in Python
//! (`bark-fw/scripts/image.py`, `uf2.py`) and so state the image's numbers
//! a second time. Each such line is held to the constant it copies.

use bark_image::{boot, code, pieces, sign};

fn script(name: &str) -> String {
    let path = format!("{}/../bark-fw/scripts/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// What the script's line `NAME = ...` gives the name.
fn stated<'a>(text: &'a str, name: &str) -> &'a str {
    let start = format!("{name} = ");
    let mut lines = text.lines().filter_map(|l| l.strip_prefix(&start));
    let value = lines.next().unwrap_or_else(|| panic!("no line {start}..."));
    assert!(lines.next().is_none(), "{name} is stated twice");
    value
}

fn held(text: &str, name: &str, to: usize) {
    assert_eq!(stated(text, name), to.to_string(), "{name}");
}

#[test]
fn image_py_states_the_image_s_numbers() {
    let py = script("image.py");
    held(&py, "SIGNATURE_LEN", sign::SIGNATURE_LEN);
    assert_eq!(sign::SLOT_LEN, 1 + sign::SIGNATURE_LEN);
    assert_eq!(stated(&py, "SLOT_LEN"), "1 + SIGNATURE_LEN");
    held(&py, "MESH_BLOCKS", pieces::MAX_BLOCKS);
    held(&py, "CHUNK", boot::CHUNK);
    let budget: usize = stated(&py, "BUDGET_BLOCKS").parse().expect("a number");
    assert!(
        budget < pieces::MAX_BLOCKS,
        "the budget warns before the limit"
    );
}

#[test]
fn uf2_py_states_the_image_s_numbers() {
    let py = script("uf2.py");
    held(&py, "KEY_SLOTS", sign::KEYS);
    held(&py, "KEY_LEN", sign::KEY_LEN);
    held(&py, "HEADER_LEN", bark_image::HEADER_LEN);
    held(&py, "HEADER_FORMAT", bark_image::FORMAT.into());
    held(&py, "SIGNED_LEN", sign::SIGNED_LEN);
    held(&py, "SIGNATURE_SLOT", sign::SLOT_LEN);
    held(&py, "HEADER_SLOTS", sign::HEADER_SLOTS);
    held(&py, "PIECE", code::PIECE);
    assert_eq!(
        stated(&py, "BLOCK_BYTES"),
        format!("{} * PIECE", code::DATA)
    );
    held(&py, "ENTRY", pieces::ENTRY);
}
