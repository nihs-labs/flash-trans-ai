//! Windows: `GetSystemPowerStatus` (SPEC-021 AC-021-31).

use super::PowerStatus;

/// Maps `SYSTEM_POWER_STATUS.ACLineStatus` / `BatteryFlag` (pure, so it is
/// tested on every OS).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn from_status(ac_line: u8, battery_flag: u8) -> PowerStatus {
    if battery_flag == 128 {
        return PowerStatus::NoBattery;
    }
    match ac_line {
        0 => PowerStatus::Battery,
        1 => PowerStatus::Ac,
        _ => PowerStatus::Unknown,
    }
}

#[cfg(windows)]
pub fn read_os() -> PowerStatus {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut s = SYSTEM_POWER_STATUS::default();
    // SAFETY: `s` is a valid out-pointer for the duration of the call.
    match unsafe { GetSystemPowerStatus(&mut s) } {
        Ok(()) => from_status(s.ACLineStatus, s.BatteryFlag),
        Err(_) => PowerStatus::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ac_021_31_windows_status_table() {
        let cases = [
            (0, 1, PowerStatus::Battery),
            (1, 8, PowerStatus::Ac),
            (1, 128, PowerStatus::NoBattery),
            (0, 128, PowerStatus::NoBattery),
            (255, 255, PowerStatus::Unknown),
            (255, 1, PowerStatus::Unknown),
        ];
        for (ac, flag, want) in cases {
            assert_eq!(from_status(ac, flag), want, "ac={ac} flag={flag}");
        }
    }
}
