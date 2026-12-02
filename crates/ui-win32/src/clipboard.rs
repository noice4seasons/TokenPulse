use windows::Win32::{
    Foundation::*,
    System::{DataExchange::*, Memory::*},
};
const TEXT: u32 = 13; // CF_UNICODETEXT
const LIMIT: usize = 64 * 1024;

struct Clipboard;
impl Clipboard {
    fn open(owner: HWND) -> Result<Self, String> {
        unsafe { OpenClipboard(owner) }.map_err(|_| "剪贴板正忙")?;
        Ok(Self)
    }
}
impl Drop for Clipboard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}
struct Locked(HGLOBAL, *mut u16);
impl Locked {
    fn new(handle: HGLOBAL) -> Result<Self, String> {
        let ptr = unsafe { GlobalLock(handle) }.cast::<u16>();
        if ptr.is_null() {
            return Err("无法锁定剪贴板内存".into());
        }
        Ok(Self(handle, ptr))
    }
}
impl Drop for Locked {
    fn drop(&mut self) {
        unsafe {
            let _ = GlobalUnlock(self.0);
        }
    }
}
fn decode(units: &[u16]) -> Result<String, String> {
    let end = units
        .iter()
        .position(|&u| u == 0)
        .ok_or("剪贴板文本超限或未终止")?;
    if end == 0 {
        return Err("剪贴板为空".into());
    }
    let s = String::from_utf16(&units[..end]).map_err(|_| "无效的 Unicode 文本")?;
    if s.len() > LIMIT {
        return Err("剪贴板文本超过 64 KiB".into());
    }
    Ok(s)
}
pub fn read_unicode_text(owner: HWND) -> Result<String, String> {
    let _clip = Clipboard::open(owner)?;
    unsafe {
        if CountClipboardFormats() == 0 {
            return Err("剪贴板为空".into());
        }
        IsClipboardFormatAvailable(TEXT).map_err(|_| "剪贴板不是文本")?;
        let handle = HGLOBAL(GetClipboardData(TEXT).map_err(|e| e.to_string())?.0);
        let size = GlobalSize(handle) / 2;
        let lock = Locked::new(handle)?;
        decode(std::slice::from_raw_parts(lock.1, size.min(LIMIT + 1)))
    }
}
pub fn write_unicode_text(owner: HWND, text: &str) -> Result<(), String> {
    if text.len() > LIMIT || text.contains('\0') {
        return Err("文本超限或包含空字符".into());
    }
    let units: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    let _clip = Clipboard::open(owner)?;
    unsafe {
        let handle = GlobalAlloc(GMEM_MOVEABLE, units.len() * 2).map_err(|e| e.to_string())?;
        let result = (|| {
            let lock = Locked::new(handle)?;
            std::ptr::copy_nonoverlapping(units.as_ptr(), lock.1, units.len());
            drop(lock);
            EmptyClipboard().map_err(|e| e.to_string())?;
            SetClipboardData(TEXT, HANDLE(handle.0)).map_err(|e| e.to_string())?;
            Ok(())
        })();
        if result.is_err() {
            let _ = GlobalFree(handle);
        }
        result
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clipboard_limits() {
        let mut units = vec![97; LIMIT];
        units.push(0);
        assert_eq!(decode(&units).unwrap().len(), LIMIT);
        units[0] = 0x4e00;
        assert!(decode(&units).is_err());
        assert!(decode(&[0xd800, 0]).is_err());
        assert!(decode(&[97]).is_err());
    }
}
