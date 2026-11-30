use std::{env, fs, path::PathBuf};

fn push_res_entry(out: &mut Vec<u8>, res_type: u16, res_id: u16, data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&32u32.to_le_bytes()); // fixed header size for numeric type + id
    out.extend_from_slice(&0xFFFFu16.to_le_bytes());
    out.extend_from_slice(&res_type.to_le_bytes());
    out.extend_from_slice(&0xFFFFu16.to_le_bytes());
    out.extend_from_slice(&res_id.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // DataVersion
    out.extend_from_slice(&0x1030u16.to_le_bytes()); // MOVEABLE | PURE | DISCARDABLE
    out.extend_from_slice(&0u16.to_le_bytes()); // LanguageId: neutral
    out.extend_from_slice(&0u32.to_le_bytes()); // Version
    out.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
    out.extend_from_slice(data);
    while out.len() % 4 != 0 {
        out.push(0);
    }
}

fn main() {
    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let ico_path = manifest_dir.join("../../frontend/assets/tokenpulse.ico");
    println!("cargo:rerun-if-changed={}", ico_path.display());

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let ico = fs::read(&ico_path).expect("failed to read frontend/assets/tokenpulse.ico");
    assert!(ico.len() >= 6 && u16::from_le_bytes([ico[0], ico[1]]) == 0 && u16::from_le_bytes([ico[2], ico[3]]) == 1, "invalid ICO header");
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    assert!(count > 0 && ico.len() >= 6 + count * 16, "truncated ICO directory");

    let mut res = Vec::with_capacity(ico.len() + 512);
    // Mandatory 32-byte empty RES header
    res.extend_from_slice(&[
        0, 0, 0, 0, 32, 0, 0, 0, 0xFF, 0xFF, 0, 0, 0xFF, 0xFF, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ]);

    let mut group = Vec::with_capacity(6 + count * 14);
    group.extend_from_slice(&ico[0..6]);

    for i in 0..count {
        let dir = &ico[6 + i * 16..6 + (i + 1) * 16];
        let size = u32::from_le_bytes([dir[8], dir[9], dir[10], dir[11]]) as usize;
        let offset = u32::from_le_bytes([dir[12], dir[13], dir[14], dir[15]]) as usize;
        assert!(offset + size <= ico.len(), "ICO entry {i} out of bounds");
        let icon_id = (i + 1) as u16;
        push_res_entry(&mut res, 3, icon_id, &ico[offset..offset + size]); // RT_ICON = 3
        group.extend_from_slice(&dir[0..12]);
        group.extend_from_slice(&icon_id.to_le_bytes());
    }

    push_res_entry(&mut res, 14, 1, &group); // RT_GROUP_ICON = 14, IDI_APP_ICON = 1

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let res_path = out_dir.join("tokenpulse_icon.res");
    fs::write(&res_path, &res).expect("failed to write tokenpulse_icon.res");
    println!("cargo:rustc-link-arg-bins={}", res_path.display());
}
