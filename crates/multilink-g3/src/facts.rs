//! Looks at this computer for the gate. Read only.

use std::io::{self, Read};
use std::time::{SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};
use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows_sys::Win32::System::SystemInformation::{GetSystemFirmwareTable, GetTickCount64, RSMB};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_REMOTESESSION};
use windows_sys::core::w;

use crate::gate::Facts;
use crate::smbios::{self, Machine};

pub fn now_unix() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |now| now.as_secs())
}

pub fn started_unix() -> u64 {
    // SAFETY: no arguments, cannot fail.
    now_unix().saturating_sub(unsafe { GetTickCount64() } / 1_000)
}

pub fn collect() -> Facts {
    Facts {
        can_change: cfg!(all(target_arch = "x86_64", feature = "network-writer")),
        machine: machine(),
        hypervisor: has_hypervisor(),
        build: build(),
        administrator: multilink_control::pipe::is_administrator().unwrap_or(false),
        // SAFETY: a documented number.
        remote: unsafe { GetSystemMetrics(SM_REMOTESESSION) } != 0,
        adapters: adapters(),
        harness: harness().ok(),
        now_unix: now_unix(),
    }
}

fn machine() -> Option<Machine> {
    // SAFETY: a size of zero only asks for the size.
    let size = unsafe { GetSystemFirmwareTable(RSMB, 0, std::ptr::null_mut(), 0) };
    let mut data = vec![0u8; size as usize];
    // SAFETY: a writable buffer with its size.
    let size = unsafe { GetSystemFirmwareTable(RSMB, 0, data.as_mut_ptr(), size) };
    smbios::parse(data.get(..size as usize)?)
}

fn has_hypervisor() -> bool {
    #[cfg(target_arch = "x86_64")]
    return std::arch::x86_64::__cpuid(1).ecx & (1 << 31) != 0;
    #[cfg(not(target_arch = "x86_64"))]
    false
}

fn build() -> Option<u32> {
    let mut text = [0u16; 16];
    let mut size = size_of_val(&text) as u32;
    // SAFETY: static names and a writable buffer with its size. Windows adds
    // the end of the text.
    let code = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"),
            w!("CurrentBuildNumber"),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            text.as_mut_ptr().cast(),
            &mut size,
        )
    };
    let end = text.iter().position(|unit| *unit == 0)?;
    let text = String::from_utf16(&text[..end]).ok()?;
    (code == 0).then(|| text.parse().ok())?
}

/// `None` if Windows does not say it.
fn adapters() -> Option<Vec<(String, Vec<[u8; 4]>)>> {
    let all = multilink_core::discovery::adapter_addresses().ok()?;
    let connected = all.into_iter().filter(|adapter| {
        let is_loopback = adapter.ipv4.iter().any(|address| address.is_loopback());
        adapter.up && !is_loopback
    });
    let entry = |adapter: multilink_core::discovery::AdapterAddress| {
        let addresses = adapter.ipv4.iter().map(|address| address.octets());
        (adapter.name, addresses.collect())
    };
    Some(connected.map(entry).collect())
}

fn harness() -> io::Result<String> {
    let mut file = std::fs::File::open(std::env::current_exe()?)?;
    let mut hash = Sha256::new();
    let mut part = vec![0u8; 64 * 1024];
    loop {
        match file.read(&mut part)? {
            0 => break,
            read => hash.update(&part[..read]),
        }
    }
    let hash = hash.finalize();
    Ok(hash.iter().map(|byte| format!("{byte:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gate::{Approval, STATEMENT, check, template};

    /// Runs on normal computers and on GitHub, which uses virtual machines.
    #[test]
    fn this_computer_is_refused_even_with_an_approval() {
        let facts = collect();
        assert!(!facts.can_change);
        assert!(facts.build.is_some() && facts.adapters.is_some());
        assert_eq!(facts.harness.as_ref().unwrap().len(), 64);
        assert!(started_unix() < now_unix());
        let approval = template(&facts)
            .replace("statement = \"\"", &format!("statement = \"{STATEMENT}\""))
            .replace("approved_by = []", "approved_by = [\"One\", \"Two\"]")
            .replace("steps = []", "steps = [\"adapter\"]");
        let approval = Approval::parse(&approval).unwrap();
        let against = check(Some(&approval), &facts, Some("adapter")).unwrap_err();
        assert!(against[0].contains("cannot change Windows"));
        assert!(against.iter().any(|why| why.contains("Lab-A")));
    }
}
