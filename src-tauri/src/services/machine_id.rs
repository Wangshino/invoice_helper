//! Machine identifier used to derive the local encryption key.
//!
//! The value has to stay identical to what the Electron build computes through
//! `node-machine-id`'s `machineIdSync()`, otherwise secrets that were encrypted
//! by the Electron version (email account passwords) can no longer be decrypted
//! after upgrading.
//!
//! `machineIdSync()` takes a raw platform identifier and returns its SHA-256
//! digest in lower-case hex. The raw identifiers are:
//!
//! * **macOS**: `IOPlatformUUID` from `ioreg -rd1 -c IOPlatformExpertDevice`
//! * **Windows**: `MachineGuid` under `HKLM\SOFTWARE\Microsoft\Cryptography`
//! * **Linux**: first line of `/var/lib/dbus/machine-id` or `/etc/machine-id`,
//!   falling back to `hostname`

use sha2::{Digest, Sha256};
use std::sync::OnceLock;

type IdResult = Result<String, String>;

static MACHINE_ID: OnceLock<IdResult> = OnceLock::new();

/// Return `sha256(raw_platform_id)` as lower-case hex.
///
/// The platform lookup runs once per process; later calls return the cached result.
pub fn get_machine_id() -> Result<String, String> {
    MACHINE_ID
        .get_or_init(|| {
            raw_platform_id().map(|raw| hex::encode(Sha256::digest(raw.as_bytes())))
        })
        .clone()
}

/// The platform identifier before hashing, mirroring `node-machine-id`'s
/// `expose()` function for the current operating system.
fn raw_platform_id() -> IdResult {
    #[cfg(target_os = "macos")]
    {
        raw_platform_id_macos()
    }

    #[cfg(target_os = "windows")]
    {
        raw_platform_id_windows()
    }

    #[cfg(target_os = "linux")]
    {
        raw_platform_id_linux()
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
        Err("Unsupported platform for machine ID".into())
    }
}

/// Extract the first line following `marker` and strip `=`, quotes and whitespace,
/// exactly like node-machine-id does for the `ioreg` output.
#[cfg(target_os = "macos")]
fn parse_ioreg_uuid(stdout: &str) -> Option<String> {
    let after_marker = stdout.split("IOPlatformUUID").nth(1)?;
    let first_line = after_marker.split('\n').next().unwrap_or("");
    let id: String = first_line
        .chars()
        .filter(|c| *c != '=' && *c != '"' && !c.is_whitespace())
        .collect();
    (!id.is_empty()).then(|| id.to_lowercase())
}

#[cfg(target_os = "macos")]
fn raw_platform_id_macos() -> IdResult {
    let output = std::process::Command::new("ioreg")
        .args(["-rd1", "-c", "IOPlatformExpertDevice"])
        .output()
        .map_err(|e| format!("Failed to run ioreg: {e}"))?;

    if !output.status.success() {
        return Err(format!(
            "ioreg failed with status {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        ));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_ioreg_uuid(&stdout)
        .ok_or_else(|| "IOPlatformUUID not found in ioreg output".to_string())
}

/// `MachineGuid` from the 64-bit registry view.
///
/// node-machine-id shells out to `REG.exe QUERY ... /v MachineGuid` and strips
/// everything around the value; reading the key directly avoids spawning a
/// process and is not affected by command-line length or code-page issues.
#[cfg(target_os = "windows")]
fn raw_platform_id_windows() -> IdResult {
    use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY};
    use winreg::RegKey;

    let cryptography = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(
            r"SOFTWARE\Microsoft\Cryptography",
            KEY_READ | KEY_WOW64_64KEY,
        )
        .map_err(|e| format!("Failed to open HKLM\\SOFTWARE\\Microsoft\\Cryptography: {e}"))?;

    let guid: String = cryptography
        .get_value("MachineGuid")
        .map_err(|e| format!("Failed to read MachineGuid: {e}"))?;

    let cleaned: String = guid
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_lowercase();

    if cleaned.is_empty() {
        return Err("MachineGuid is empty".into());
    }
    Ok(cleaned)
}

#[cfg(target_os = "linux")]
fn raw_platform_id_linux() -> IdResult {
    for path in ["/var/lib/dbus/machine-id", "/etc/machine-id"] {
        if let Ok(content) = std::fs::read_to_string(path) {
            if let Some(first_line) = content.lines().next() {
                let id = first_line.trim();
                if !id.is_empty() {
                    return Ok(id.to_lowercase());
                }
            }
        }
    }

    let output = std::process::Command::new("hostname")
        .output()
        .map_err(|e| format!("Failed to run hostname: {e}"))?;
    let host = String::from_utf8_lossy(&output.stdout).trim().to_lowercase();
    if host.is_empty() {
        return Err("Could not determine machine ID on Linux".into());
    }
    Ok(host)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn machine_id_is_stable_and_hex_encoded() {
        let first = get_machine_id().expect("machine id should be available");
        let second = get_machine_id().expect("machine id should be available");
        assert_eq!(first, second);
        assert_eq!(first.len(), 64, "SHA-256 hex digest expected");
        assert!(
            first.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
            "expected lower-case hex"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn parses_ioreg_uuid_like_node_machine_id() {
        let sample = "\n  +-o IOPlatformExpertDevice  <class IOPlatformExpertDevice, id 0x10000023d, registered, matched, active, busy 0 (0 ms), retain 43>\n      {\n        \"IOPlatformSerialNumber\" = \"C02ABCDEFGHIJKLMNOPQRSTUVWXYZ\"\n        \"IOPlatformUUID\" = \"A1B2C3D4-E5F6-7890-ABCD-EF0123456789\"\n      }\n\n";
        assert_eq!(
            parse_ioreg_uuid(sample).as_deref(),
            Some("a1b2c3d4-e5f6-7890-abcd-ef0123456789")
        );
        assert_eq!(parse_ioreg_uuid("no marker here"), None);
    }

    #[test]
    fn hashes_the_raw_identifier() {
        // sha256("abc") — proves the digest step matches node-machine-id's `hash()`.
        let digest = hex::encode(Sha256::digest(b"abc"));
        assert_eq!(
            digest,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
