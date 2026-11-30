use crate::config_store::atomic_write;
use std::{ffi::OsString, mem::size_of, os::windows::ffi::OsStringExt, path::PathBuf};
use tokenpulse_store_sqlite::{export, ExactRange, ExportFormat};
use windows::{
    core::{w, HSTRING, PWSTR},
    Win32::{
        Foundation::{ERROR_CANCELLED, HWND},
        System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER},
        UI::{
            Controls::Dialogs::*,
            Shell::{
                FileOpenDialog, IFileOpenDialog, FOS_FORCEFILESYSTEM, FOS_PATHMUSTEXIST,
                FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
            },
        },
    },
};

pub fn pick_sync_folder(owner: HWND, title: &str) -> Result<Option<String>, String> {
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("Failed to open folder picker: {e}"))?;
        let opts = dialog
            .GetOptions()
            .map_err(|e| format!("Folder picker options error: {e}"))?;
        dialog
            .SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST)
            .map_err(|e| format!("Folder picker set options error: {e}"))?;
        let _ = dialog.SetTitle(&HSTRING::from(title));
        match dialog.Show(owner) {
            Ok(()) => {}
            Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => return Ok(None),
            Err(e) => return Err(format!("Folder picker failed: {e}")),
        }
        let item = dialog
            .GetResult()
            .map_err(|e| format!("Folder picker result error: {e}"))?;
        let raw = item
            .GetDisplayName(SIGDN_FILESYSPATH)
            .map_err(|e| format!("Folder picker path error: {e}"))?;
        let path_str = raw
            .to_string()
            .map_err(|e| format!("Invalid UTF-16 folder path: {e}"))?;
        CoTaskMemFree(Some(raw.0 as *const _));
        let trimmed = path_str.trim().to_owned();
        if trimmed.is_empty() {
            Ok(None)
        } else {
            Ok(Some(trimmed))
        }
    }
}

pub fn save_export(
    owner: HWND,
    range: &ExactRange,
    format: ExportFormat,
) -> Result<Option<String>, String> {
    let (name, filter, extension) = match format {
        ExportFormat::Json => (
            "tokenpulse-usage-summary.json",
            w!("JSON (*.json)\0*.json\0"),
            w!("json"),
        ),
        ExportFormat::Csv => (
            "tokenpulse-usage-summary.csv",
            w!("CSV (*.csv)\0*.csv\0"),
            w!("csv"),
        ),
    };
    let mut buffer = vec![0u16; 32768];
    for (slot, unit) in buffer.iter_mut().zip(name.encode_utf16()) {
        *slot = unit;
    }
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: filter,
        nFilterIndex: 1,
        lpstrDefExt: extension,
        lpstrFile: PWSTR(buffer.as_mut_ptr()),
        nMaxFile: buffer.len() as u32,
        Flags: OFN_EXPLORER | OFN_PATHMUSTEXIST | OFN_OVERWRITEPROMPT | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    if !unsafe { GetSaveFileNameW(&mut dialog) }.as_bool() {
        return match unsafe { CommDlgExtendedError() }.0 {
            0 => Ok(None),
            code => Err(format!("Save dialog failed (0x{code:04x})")),
        };
    }
    let end = buffer
        .iter()
        .position(|&unit| unit == 0)
        .ok_or("Invalid file name")?;
    let path = PathBuf::from(OsString::from_wide(&buffer[..end]));
    let filename = path
        .file_name()
        .ok_or("Missing file name")?
        .to_string_lossy()
        .into_owned();
    let text = export(range, format).map_err(|_| "Could not prepare usage export")?;
    atomic_write(&path, text.as_bytes()).map_err(|_| "Could not save usage export")?;
    Ok(Some(filename))
}
