//! API keys in the Windows Credential Manager (per user, this computer only):
//! one generic credential per key, named `Freefall/<ENV NAME>`. The app reads
//! them only to start its brain.

use windows::Win32::Foundation::{ERROR_NOT_FOUND, FILETIME};
use windows::Win32::Security::Credentials::{
    CRED_FLAGS, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW,
    CredWriteW,
};
use windows::core::{PCWSTR, PWSTR};

use super::wide;

fn target(env: &str) -> Vec<u16> {
    wide(&format!("Freefall/{env}"))
}

pub fn save(env: &str, key: &str) -> Result<(), String> {
    let mut name = target(env);
    let mut user = wide(env);
    let blob = key.as_bytes();
    let cred = CREDENTIALW {
        Flags: CRED_FLAGS(0),
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(name.as_mut_ptr()),
        Comment: PWSTR::null(),
        LastWritten: FILETIME::default(),
        CredentialBlobSize: blob.len() as u32,
        CredentialBlob: blob.as_ptr() as *mut u8,
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        AttributeCount: 0,
        Attributes: std::ptr::null_mut(),
        TargetAlias: PWSTR::null(),
        UserName: PWSTR(user.as_mut_ptr()),
    };
    // SAFETY: every pointer in `cred` outlives the call.
    unsafe { CredWriteW(&cred, 0) }.map_err(|e| format!("cannot save the {env} key: {e}"))
}

pub fn load(env: &str) -> Option<String> {
    let name = target(env);
    let mut out: *mut CREDENTIALW = std::ptr::null_mut();
    // SAFETY: `out` is freed with CredFree below.
    unsafe {
        CredReadW(PCWSTR(name.as_ptr()), CRED_TYPE_GENERIC, None, &mut out).ok()?;
        // Null only if CredReadW broke its contract; as_ref checks it.
        let c = out.as_ref()?;
        // An empty credential has no blob (a null pointer): no key, and no
        // slice from it, which must never be built from null.
        let key = if c.CredentialBlob.is_null() || c.CredentialBlobSize == 0 {
            None
        } else {
            let bytes = std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize);
            String::from_utf8(bytes.to_vec()).ok().filter(|k| !k.is_empty())
        };
        CredFree(out as *const _);
        key
    }
}

pub fn delete(env: &str) -> Result<(), String> {
    let name = target(env);
    // SAFETY: plain call with a live string.
    match unsafe { CredDeleteW(PCWSTR(name.as_ptr()), CRED_TYPE_GENERIC, None) } {
        Ok(()) => Ok(()),
        Err(e) if e.code() == ERROR_NOT_FOUND.to_hresult() => Ok(()),
        Err(e) => Err(format!("cannot remove the {env} key: {e}")),
    }
}

/// Every saved key, as (env name, key).
pub fn load_all() -> Vec<(String, String)> {
    crate::providers::key_envs()
        .into_iter()
        .filter_map(|env| load(env).map(|k| (env.to_string(), k)))
        .collect()
}
