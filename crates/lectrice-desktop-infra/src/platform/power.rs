//! Keeping the computer awake while it works, and whether it is plugged in. The per-OS adapters are in `linux/` and
//! `windows/`; only the composition root picks them.

use lectrice_domain::AppResult;

/// Why the computer is kept awake; some systems show it to the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AwakeReason {
    PhoneSpeech,
    Export,
    Listening,
}

impl AwakeReason {
    pub const fn text(self) -> &'static str {
        match self {
            Self::PhoneSpeech => "Making speech for a phone",
            Self::Export => "Making an audiobook",
            Self::Listening => "Reading a book aloud",
        }
    }
}

/// While held, the computer doesn't go to sleep by itself (idle only: the display may still turn off, and a sleep
/// the user asks for is never blocked). Dropping it lets go, and so does the end of the process.
pub struct SleepHold {
    _held: Box<dyn Send>,
}

impl SleepHold {
    pub fn new(held: impl Send + 'static) -> Self {
        Self { _held: Box::new(held) }
    }
}

/// Several holds may exist at once; each ends on its own.
pub trait SleepInhibitor: Send + Sync {
    fn hold(&self, reason: AwakeReason) -> AppResult<SleepHold>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerState {
    Mains,
    Battery,
    /// A computer that is always plugged in.
    NoBattery,
    /// There is a battery, or that can't be read.
    Unknown,
}

impl PowerState {
    pub const fn is_plugged_in(self) -> bool {
        matches!(self, Self::Mains | Self::NoBattery)
    }

    /// `SYSTEM_POWER_STATUS`'s `ACLineStatus` and `BatteryFlag`.
    pub const fn from_windows(ac_line_status: u8, battery_flag: u8) -> Self {
        const OFFLINE: u8 = 0;
        const ONLINE: u8 = 1;
        const NO_SYSTEM_BATTERY: u8 = 128;
        match (ac_line_status, battery_flag) {
            (_, NO_SYSTEM_BATTERY) => Self::NoBattery,
            (ONLINE, _) => Self::Mains,
            (OFFLINE, _) => Self::Battery,
            _ => Self::Unknown,
        }
    }
}

pub trait PowerSource: Send + Sync {
    fn state(&self) -> PowerState;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_power_numbers_are_understood() {
        let cases = [
            ((1, 8), PowerState::Mains),
            ((1, 255), PowerState::Mains),
            ((0, 1), PowerState::Battery),
            ((1, 128), PowerState::NoBattery),
            ((255, 128), PowerState::NoBattery),
            ((255, 255), PowerState::Unknown),
        ];
        for ((line, battery), expected) in cases {
            assert_eq!(PowerState::from_windows(line, battery), expected, "line {line}, battery {battery}");
        }
        assert!(!PowerState::Unknown.is_plugged_in() && !PowerState::Battery.is_plugged_in());
    }
}
