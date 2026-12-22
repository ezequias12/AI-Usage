//! Updates come from the latest GitHub release. The only request the app makes
//! on its own asks for that release. Nothing about the user is sent.
use crate::{desktop, lang::t};
use serde_json::Value;
use std::{env, ffi::c_void, fs, io::Write, path::Path, ptr, thread, time::Duration};
use windows_sys::Win32::{
    Networking::WinHttp::*,
    Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash},
};

const LATEST: &str = "/repos/ezequias12/AI-Usage/releases/latest";
const DOWNLOADS: &str = "/ezequias12/AI-Usage/releases/download";
const ASSET: &str = "ai-usage.exe";
/// Passed to the new version, which waits for this process to end.
pub const RESTARTED: &str = "--updated";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    tag: String,
    sha256: String,
    size: u64,
}

fn numbers(version: &str) -> Option<[u32; 3]> {
    let mut parts = version.split('.').map(|n| n.parse().ok());
    let found = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(found)
}

/// The release, if it is newer than `current` and holds a verifiable executable.
fn newer(data: &Value, current: &str) -> Option<Release> {
    let tag = data["tag_name"].as_str()?;
    let version = tag.strip_prefix('v')?;
    if numbers(version)? <= numbers(current)? {
        return None;
    }
    let asset = data["assets"]
        .as_array()?
        .iter()
        .find(|a| a["name"] == ASSET)?;
    let sha256 = asset["digest"].as_str()?.strip_prefix("sha256:")?;
    Some(Release {
        version: version.into(),
        tag: tag.into(),
        sha256: sha256.into(),
        size: asset["size"].as_u64()?.max(1),
    })
}

fn latest() -> Result<Option<Release>, String> {
    let data = get("api.github.com", LATEST, 1024 * 1024, |_| {})?;
    let data = serde_json::from_slice(&data).map_err(|e| e.to_string())?;
    Ok(newer(&data, VERSION))
}

/// Ask in the background. Being offline is not worth a message.
pub fn check() {
    thread::spawn(|| match latest() {
        Ok(release) => desktop::update_found(release),
        Err(e) => eprintln!("Update check failed: {e}"),
    });
}

/// Download, verify and replace the executable in the background.
pub fn install(release: Release) {
    thread::spawn(move || {
        let result = env::current_exe()
            .map_err(|e| e.to_string())
            .and_then(|exe| {
                let path = format!("{DOWNLOADS}/{}/{ASSET}", release.tag);
                let mut shown = 0;
                let data = get("github.com", &path, 200 * 1024 * 1024, |bytes| {
                    let percent = (bytes as u64 * 100 / release.size).min(100) as u8;
                    if percent != shown {
                        shown = percent;
                        desktop::update_progress(percent);
                    }
                })?;
                replace(&exe, &data, &release.sha256)
            });
        desktop::update_installed(result);
    });
}

fn replace(exe: &Path, data: &[u8], sha256: &str) -> Result<(), String> {
    if !data.starts_with(b"MZ") || !hash(data)?.eq_ignore_ascii_case(sha256) {
        return Err(t(
            "La descarga llegó dañada. Probá de nuevo.",
            "The download is damaged. Try again.",
        )
        .into());
    }
    let swap = || {
        let dir = exe.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
        let mut new = tempfile::NamedTempFile::new_in(dir)?;
        new.write_all(data)?;
        new.as_file().sync_all()?;
        // Windows lets a running program be renamed, but not overwritten.
        let old = exe.with_extension("old");
        let _ = fs::remove_file(&old);
        fs::rename(exe, &old)?;
        if let Err(e) = new.persist(exe) {
            fs::rename(&old, exe)?;
            return Err(e.error);
        }
        Ok(())
    };
    swap().map_err(|e: std::io::Error| e.to_string())
}

/// Remove the previous version once its process has ended.
pub fn clean() {
    thread::spawn(|| {
        thread::sleep(Duration::from_secs(5));
        if let Ok(exe) = env::current_exe() {
            let _ = fs::remove_file(exe.with_extension("old"));
        }
    });
}

fn hash(data: &[u8]) -> Result<String, String> {
    let mut out = [0u8; 32];
    let length = u32::try_from(data.len()).map_err(|e| e.to_string())?;
    // SAFETY: both buffers match their lengths. The algorithm is a constant handle.
    let status = unsafe {
        BCryptHash(
            BCRYPT_SHA256_ALG_HANDLE,
            ptr::null(),
            0,
            data.as_ptr(),
            length,
            out.as_mut_ptr(),
            32,
        )
    };
    if status != 0 {
        return Err(format!("SHA-256: {status:#x}"));
    }
    Ok(out.iter().map(|b| format!("{b:02x}")).collect())
}

struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void) -> Result<Self, String> {
        if raw.is_null() {
            Err(network())
        } else {
            Ok(Self(raw))
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is valid and owned exactly once.
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn network() -> String {
    format!(
        "{} ({})",
        t("Sin conexión con GitHub", "Cannot reach GitHub"),
        std::io::Error::last_os_error()
            .raw_os_error()
            .unwrap_or_default()
    )
}

/// HTTPS GET with the proxy and the certificates of Windows. Redirects are
/// followed, never down to plain HTTP.
fn get(
    host: &str,
    path: &str,
    limit: usize,
    mut progress: impl FnMut(usize),
) -> Result<Vec<u8>, String> {
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<_>>();
    let ok = |result: i32| if result == 0 { Err(network()) } else { Ok(()) };
    let (agent, host, verb, path) = (wide("AI-Usage"), wide(host), wide("GET"), wide(path));
    // SAFETY: strings are NUL terminated, outputs are valid for their sizes, and
    // the handles close in reverse order.
    unsafe {
        let session = Handle::new(WinHttpOpen(
            agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            ptr::null(),
            ptr::null(),
            0,
        ))?;
        let server = Handle::new(WinHttpConnect(session.0, host.as_ptr(), 443, 0))?;
        let request = Handle::new(WinHttpOpenRequest(
            server.0,
            verb.as_ptr(),
            path.as_ptr(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        ok(WinHttpSendRequest(
            request.0,
            ptr::null(),
            0,
            ptr::null(),
            0,
            0,
            0,
        ))?;
        ok(WinHttpReceiveResponse(request.0, ptr::null_mut()))?;
        let (mut status, mut size) = (0u32, 4u32);
        ok(WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            ptr::null(),
            (&raw mut status).cast(),
            &mut size,
            ptr::null_mut(),
        ))?;
        if status != 200 {
            return Err(format!("GitHub: HTTP {status}"));
        }
        let mut data = Vec::new();
        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            let mut read = 0;
            ok(WinHttpReadData(
                request.0,
                buffer.as_mut_ptr().cast(),
                buffer.len() as u32,
                &mut read,
            ))?;
            if read == 0 {
                return Ok(data);
            }
            data.extend_from_slice(&buffer[..read as usize]);
            if data.len() > limit {
                return Err("GitHub: size".into());
            }
            progress(data.len());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_newer_releases_with_a_verifiable_executable_are_offered() {
        let release = |tag: &str| {
            json!({"tag_name":tag,"assets":[
                {"name":"AI-Usage-Portable.zip","digest":"sha256:00"},
                {"name":"ai-usage.exe","digest":"sha256:ab","size":9}]})
        };
        let found = newer(&release("v1.10.0"), "1.9.3").unwrap();
        assert_eq!(
            (found.version.as_str(), found.sha256.as_str()),
            ("1.10.0", "ab")
        );
        for old in [
            "v1.9.3",
            "v1.9.2",
            "v0.99.99",
            "nightly",
            "v2",
            "v2.0.0-beta",
        ] {
            assert_eq!(newer(&release(old), "1.9.3"), None, "{old}");
        }
        let mut unsigned = release("v2.0.0");
        unsigned["assets"][1]["digest"] = Value::Null;
        assert_eq!(newer(&unsigned, "1.9.3"), None);
        assert!(numbers(VERSION).is_some());
    }

    #[test]
    fn a_damaged_download_never_touches_the_installed_version() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("ai-usage.exe");
        fs::write(&exe, "MZ old").unwrap();
        let sum = hash(b"MZ new").unwrap();
        assert_eq!(
            hash(b"abc").unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert!(replace(&exe, b"MZ cut", &sum).is_err());
        assert!(replace(&exe, b"<html>", &hash(b"<html>").unwrap()).is_err());
        assert_eq!(fs::read(&exe).unwrap(), b"MZ old");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        replace(&exe, b"MZ new", &sum).unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"MZ new");
        assert_eq!(fs::read(exe.with_extension("old")).unwrap(), b"MZ old");
        replace(&exe, b"MZ new", &sum).unwrap();
    }
}
