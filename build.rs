//! Embed the shell icon without requiring a resource compiler on the portable
//! Rust/LLD toolchain. Both link.exe and rust-lld accept Win32 .res files.
use std::{env, fs, path::PathBuf};

fn resource(output: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    // Fixed 32-byte resource header with ordinal type/name and neutral language.
    for field in [
        data.len() as u32,
        32,
        0xffff | (kind as u32) << 16,
        0xffff | (id as u32) << 16,
        0,
        if kind == 0 { 0 } else { 0x1030 },
        0,
        0,
    ] {
        output.extend(field.to_le_bytes());
    }
    output.extend(data);
    output.resize(output.len().next_multiple_of(4), 0);
}

fn main() {
    println!("cargo:rerun-if-changed=assets/wtsac.ico");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let ico = fs::read("assets/wtsac.ico").unwrap();
    assert_eq!(&ico[..4], &[0, 0, 1, 0]);
    let count = u16::from_le_bytes([ico[4], ico[5]]);
    let mut group = ico[..6].to_vec();
    let mut res = Vec::new();
    resource(&mut res, 0, 0, &[]);
    for id in 1..=count {
        let start = 6 + 16 * usize::from(id - 1);
        let entry = &ico[start..start + 16];
        let size = u32::from_le_bytes(entry[8..12].try_into().unwrap()) as usize;
        let offset = u32::from_le_bytes(entry[12..16].try_into().unwrap()) as usize;
        resource(&mut res, 3, id, &ico[offset..offset + size]); // RT_ICON
        // Group entries refer to resource IDs instead of ICO file offsets.
        group.extend(&entry[..12]);
        group.extend(id.to_le_bytes());
    }
    resource(&mut res, 14, 1, &group); // RT_GROUP_ICON
    let path = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("wtsac.res");
    fs::write(&path, res).unwrap();
    println!("cargo:rustc-link-arg-bins={}", path.display());
}
