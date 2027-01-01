//! Identifies the drive a folder lives on, by serial number rather than letter.

use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Volume {
    pub serial: String,
    pub label: String,
    pub root: String,
}

#[cfg(windows)]
pub fn volume_of(path: &Path) -> Option<Volume> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{GetVolumeInformationW, GetVolumePathNameW};

    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let (mut root, mut label) = ([0_u16; 261], [0_u16; 261]);
    let mut serial = 0_u32;
    // SAFETY: every pointer is to a live, NUL-terminated or correctly sized buffer.
    let found = unsafe {
        GetVolumePathNameW(wide.as_ptr(), root.as_mut_ptr(), root.len() as u32) != 0
            && GetVolumeInformationW(
                root.as_ptr(),
                label.as_mut_ptr(),
                label.len() as u32,
                &mut serial,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
            ) != 0
    };
    let text = |buffer: &[u16]| {
        let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
        String::from_utf16_lossy(&buffer[..end])
    };
    found.then(|| Volume {
        serial: format!("{serial:08x}"),
        label: text(&label),
        root: text(&root),
    })
}

#[cfg(not(windows))]
pub fn volume_of(_path: &Path) -> Option<Volume> {
    None
}
