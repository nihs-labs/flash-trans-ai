//! Linux: `/sys/class/power_supply` (SPEC-021 AC-021-27..30).

use std::path::Path;

use super::PowerStatus;

fn field(dir: &Path, name: &str) -> Option<String> {
    std::fs::read_to_string(dir.join(name))
        .ok()
        .map(|s| s.trim().to_string())
}

/// Reads the supplies below `root`. `USB` / `UPS` supplies and peripheral
/// batteries (`scope = Device`) are ignored; with several batteries, `Battery`
/// needs one `Discharging` and no `Mains` online.
pub fn read(root: &Path) -> PowerStatus {
    let Ok(entries) = std::fs::read_dir(root) else {
        return PowerStatus::Unknown;
    };
    let (mut batteries, mut mains_online) = (0usize, false);
    let (mut discharging, mut charging_like) = (false, false);
    for e in entries.flatten() {
        let dir = e.path();
        match field(&dir, "type").as_deref() {
            Some("Mains") => mains_online |= field(&dir, "online").as_deref() == Some("1"),
            Some("Battery") if field(&dir, "scope").as_deref() != Some("Device") => {
                batteries += 1;
                match field(&dir, "status").as_deref() {
                    Some("Discharging") => discharging = true,
                    Some("Charging" | "Full" | "Not charging") => charging_like = true,
                    _ => {}
                }
            }
            _ => {}
        }
    }
    if batteries == 0 {
        PowerStatus::NoBattery
    } else if mains_online {
        PowerStatus::Ac
    } else if discharging {
        PowerStatus::Battery
    } else if charging_like {
        PowerStatus::Ac
    } else {
        PowerStatus::Unknown
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn write(root: &Path, name: &str, files: &[(&str, &str)]) {
        let d = root.join(name);
        std::fs::create_dir_all(&d).unwrap();
        for (k, v) in files {
            std::fs::write(d.join(k), format!("{v}\n")).unwrap();
        }
    }

    fn tmp() -> tempfile::TempDir {
        tempfile::TempDir::new().unwrap()
    }

    #[test]
    fn ac_021_27_mains_online_is_ac() {
        let d = tmp();
        write(d.path(), "AC", &[("type", "Mains"), ("online", "1")]);
        write(
            d.path(),
            "BAT0",
            &[("type", "Battery"), ("status", "Charging")],
        );
        assert_eq!(read(d.path()), PowerStatus::Ac);
    }

    #[test]
    fn ac_021_28_discharging_without_mains_is_battery() {
        let d = tmp();
        write(d.path(), "AC", &[("type", "Mains"), ("online", "0")]);
        write(
            d.path(),
            "BAT0",
            &[("type", "Battery"), ("status", "Discharging")],
        );
        assert_eq!(read(d.path()), PowerStatus::Battery);
        // Several batteries: one discharging is enough; USB / UPS are ignored.
        write(d.path(), "BAT1", &[("type", "Battery"), ("status", "Full")]);
        write(d.path(), "ucsi", &[("type", "USB"), ("online", "1")]);
        write(d.path(), "ups0", &[("type", "UPS"), ("online", "1")]);
        assert_eq!(read(d.path()), PowerStatus::Battery);
    }

    #[test]
    fn ac_021_29_no_battery_entry_is_no_battery() {
        let d = tmp();
        write(d.path(), "AC", &[("type", "Mains"), ("online", "1")]);
        assert_eq!(read(d.path()), PowerStatus::NoBattery);
        // A mouse battery (scope = Device) is not the machine's battery.
        write(
            d.path(),
            "hid-1",
            &[
                ("type", "Battery"),
                ("scope", "Device"),
                ("status", "Discharging"),
            ],
        );
        assert_eq!(read(d.path()), PowerStatus::NoBattery);
        let empty = tmp();
        assert_eq!(read(empty.path()), PowerStatus::NoBattery);
    }

    #[test]
    fn ac_021_30_missing_directory_is_unknown() {
        let d = tmp();
        assert_eq!(read(&d.path().join("nope")), PowerStatus::Unknown);
    }
}
