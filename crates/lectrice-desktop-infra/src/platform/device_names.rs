//! Names Windows keeps for devices in every folder: `C:\Books\COM1` is a serial port, not a file.

const DEVICES: [&str; 6] = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];
const NUMBERED_DEVICES: [&str; 2] = ["COM", "LPT"];
/// Windows takes the raised ones for digits, too.
const DEVICE_NUMBERS: &str = "0123456789¹²³";

/// Whether `name`, one part of a path, is a device wherever it stands. With an ending (`CON.pdf`) it is a normal file on newer
/// versions of Windows; where it isn't, the real path tells.
pub fn is_device_name(name: &str) -> bool {
    let name = name.trim_end_matches([' ', '.', ':']);
    if DEVICES.iter().any(|device| device.eq_ignore_ascii_case(name)) {
        return true;
    }
    NUMBERED_DEVICES.iter().any(|device| {
        let parts = name.split_at_checked(device.len()).filter(|(kind, _)| kind.eq_ignore_ascii_case(device));
        let mut number = parts.map(|(_, number)| number.chars()).into_iter().flatten();
        number.next().is_some_and(|digit| DEVICE_NUMBERS.contains(digit)) && number.next().is_none()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devices_are_known_and_books_are_not_devices() {
        for device in ["CON", "nul", "Aux ", "PRN.", "com1", "LPT9", "COM¹", "CONIN$", "NUL:"] {
            assert!(is_device_name(device), "{device}");
        }
        for file in ["CON.pdf", "COM", "COM10", "COMx", "console", "nulls", "", "Ünicode", "co", "LPT1.pdf"] {
            assert!(!is_device_name(file), "{file}");
        }
    }
}
