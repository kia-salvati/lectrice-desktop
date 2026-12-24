//! Windows: a power request keeps the computer awake; `GetSystemPowerStatus` says whether it is plugged in.

use lectrice_desktop_winpower::{StayAwake, power_status};
use lectrice_domain::{AppError, AppResult, ErrorName};
use tracing::{debug, info};

use crate::platform::power::{AwakeReason, PowerSource, PowerState, SleepHold, SleepInhibitor};

const SERVICE: &str = "sleep_inhibitor";

pub struct PowerRequestInhibitor;

impl SleepInhibitor for PowerRequestInhibitor {
    fn hold(&self, reason: AwakeReason) -> AppResult<SleepHold> {
        let request = StayAwake::new(reason.text())
            .map_err(|error| AppError::new(ErrorName::Internal).with_detail("Windows refused the power request").with_source(error))?;
        info!(service = SERVICE, reason = ?reason, "Automatic sleep held off");
        Ok(SleepHold::new(request))
    }
}

pub struct WindowsPower;

impl PowerSource for WindowsPower {
    fn state(&self) -> PowerState {
        match power_status() {
            Ok(status) => PowerState::from_windows(status.ac_line_status, status.battery_flag),
            Err(error) => {
                debug!(service = SERVICE, error = %error, "Cannot read the power status");
                PowerState::Unknown
            }
        }
    }
}
