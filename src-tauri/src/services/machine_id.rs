use std::process::Command;

/// Get a unique machine identifier using platform-specific methods.
///
/// - **macOS**: reads the IOPlatformSerialNumber via `ioreg`
/// - **Windows**: reads `HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Cryptography\MachineGuid`
/// - **Linux**: reads `/etc/machine-id` (falls back to `/var/lib/dbus/machine-id`)
pub fn get_machine_id() -> Result<String, String> {
    #[cfg(target_os = "macos")]
    {
        get_machine_id_macos()
    }

    #[cfg(target_os = "windows")]
    {
        get_machine_id_windows()
    }

    #[cfg(target_os = "linux")]
    {
        get_machine_id_linux()
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
        Err("Unsupported platform for machine ID".into())
    }
}

#[cfg(target_os = "macos")]
fn get_machine_id_macos() -> Result<String, String> {
    let output = Command::new("ioreg")
        .args(["-rd", "IOPlatformSerialNumber"])
        .output()
        .map_err(|e| format!("Failed to run ioreg: {}", e))?;

    if !output.status.success() {
        return Err(format!(
            "ioreg failed with status {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        ));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);

    // The output looks like:
    //   +-o Root class IORegistryEntry, retain 11
    //       | "IOPlatformSerialNumber" = "XXXXXXXXXXX"
    // We extract the value between the last pair of double quotes.
    if let Some(pos) = stdout.rfind('"') {
        let before = &stdout[..pos];
        if let Some(start) = before.rfind('"') {
            let serial = &before[start + 1..];
            let trimmed = serial.trim();
            if !trimmed.is_empty() {
                return Ok(trimmed.to_string());
            }
        }
    }

    Err("Failed to parse serial number from ioreg output".into())
}

#[cfg(target_os = "windows")]
fn get_machine_id_windows() -> Result<String, String> {
    // Use PowerShell to read the MachineGuid registry value.
    let output = Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            "Get-ItemPropertyValue -Path 'HKLM:\\SOFTWARE\\Microsoft\\Cryptography' -Name 'MachineGuid'",
        ])
        .output()
        .map_err(|e| format!("Failed to run powershell: {}", e))?;

    if !output.status.success() {
        return Err(format!(
            "powershell failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }

    let guid = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if guid.is_empty() {
        return Err("Empty MachineGuid from registry".into());
    }
    Ok(guid)
}

#[cfg(target_os = "linux")]
fn get_machine_id_linux() -> Result<String, String> {
    // Try /etc/machine-id first, then /var/lib/dbus/machine-id.
    let paths = ["/etc/machine-id", "/var/lib/dbus/machine-id"];

    for path in &paths {
        if let Ok(content) = std::fs::read_to_string(path) {
            let trimmed = content.trim();
            if !trimmed.is_empty() {
                return Ok(trimmed.to_string());
            }
        }
    }

    Err("Could not read machine-id from standard Linux paths".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_get_machine_id() {
        let id = get_machine_id();
        assert!(id.is_ok(), "Failed to get machine ID: {:?}", id.err());
        let id_str = id.unwrap();
        assert!(!id_str.is_empty(), "Machine ID should not be empty");
    }
}
