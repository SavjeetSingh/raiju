//! The key for Claude. Windows keeps it, locked to the user's account, so it is never in
//! one of Raiju's own files.

const NAME: &str = "Raiju: key for Claude";

#[cfg(windows)]
pub fn load() -> Option<String> {
    use windows_sys::Win32::Security::Credentials::{
        CRED_TYPE_GENERIC, CREDENTIALW, CredFree, CredReadW,
    };
    let name = wide(NAME);
    let mut found: *mut CREDENTIALW = std::ptr::null_mut();
    // SAFETY: the name ends with a zero, and what Windows gives is read before it is freed.
    unsafe {
        if CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut found) == 0 {
            return None;
        }
        let (start, length) = ((*found).CredentialBlob, (*found).CredentialBlobSize);
        let key = match start.is_null() {
            true => Vec::new(),
            false => std::slice::from_raw_parts(start, length as usize).to_vec(),
        };
        CredFree(found.cast());
        String::from_utf8(key).ok().filter(|key| !key.is_empty())
    }
}

#[cfg(windows)]
pub fn save(key: &str) -> Result<(), String> {
    use windows_sys::Win32::Security::Credentials::{
        CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredWriteW,
    };
    let (mut name, mut user) = (wide(NAME), wide("Raiju"));
    let mut key = key.as_bytes().to_vec();
    // SAFETY: every pointer is to something that lives until the end of this block.
    unsafe {
        let mut entry: CREDENTIALW = std::mem::zeroed();
        entry.Type = CRED_TYPE_GENERIC;
        entry.TargetName = name.as_mut_ptr();
        entry.UserName = user.as_mut_ptr();
        entry.CredentialBlob = key.as_mut_ptr();
        entry.CredentialBlobSize = key.len() as u32;
        entry.Persist = CRED_PERSIST_LOCAL_MACHINE;
        match CredWriteW(&entry, 0) {
            0 => Err(std::io::Error::last_os_error().to_string()),
            _ => Ok(()),
        }
    }
}

#[cfg(windows)]
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

#[cfg(not(windows))]
pub fn load() -> Option<String> {
    None
}

#[cfg(not(windows))]
pub fn save(_key: &str) -> Result<(), String> {
    Err("Keys can only be kept on Windows so far. Set ANTHROPIC_API_KEY instead".into())
}
