//! The status the Phone tab shows, in the web UI's own shape (`PhoneHelperStatus` in the main repo's
//! `frontend/src/desktop/commands/types.ts`): camelCase fields, unions tagged by `kind`, `expiresAt`/`until` as
//! epoch milliseconds, `lastSeenAt` as an ISO time.

use std::time::{SystemTime, UNIX_EPOCH};

use lectrice_desktop_infra::platform::helper::FirewallNotice;
use lectrice_domain::Timestamp;
use lectrice_link::limits::PAIR_CODE_LIFETIME;
use lectrice_link::server::PairingStatus;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneHelperStatus {
    pub enabled: bool,
    pub listening: Listening,
    pub computer_name: String,
    pub addresses: Vec<String>,
    pub notice: Option<Notice>,
    pub network: Network,
    pub phones: Vec<PairedPhoneDto>,
    pub pairing: Pairing,
    pub model_request: Option<ModelRequest>,
    pub version_mismatch: Option<VersionMismatch>,
    pub download_voices_for_phone: bool,
    pub port: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Listening {
    Off,
    Starting,
    Ready,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Notice {
    WindowsFirstListen,
    WindowsPublicNetwork,
    LinuxFirewall { commands: Vec<String> },
    NoNetwork,
    PortInUse { port: u16 },
}

impl From<FirewallNotice> for Notice {
    fn from(notice: FirewallNotice) -> Self {
        match notice {
            FirewallNotice::WindowsFirstListen => Self::WindowsFirstListen,
            FirewallNotice::WindowsPublicNetwork => Self::WindowsPublicNetwork,
            FirewallNotice::LinuxFirewall { commands } => Self::LinuxFirewall { commands },
        }
    }
}

/// `name` stays `null` until the OS adapters can read the Wi-Fi name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Network {
    Allowed { name: Option<String> },
    Other { name: Option<String> },
    None,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairedPhoneDto {
    pub peer_id: String,
    pub name: String,
    pub state: PhoneState,
    pub last_seen_at: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PhoneState {
    Making,
    Connected,
    Offline,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Pairing {
    None,
    Showing { code: String, expires_at: u64, total_seconds: u64, wrong_codes: u32, trying: Vec<String> },
    Paired { phone_name: String, peer_id: String },
    Expired,
    TooManyWrongCodes { last_from: Option<String> },
    CoolingDown { until: u64 },
}

impl Pairing {
    /// The server's pairing window as of `now`.
    pub fn from_status(status: PairingStatus, now: SystemTime) -> Self {
        match status {
            PairingStatus::Closed => Self::None,
            PairingStatus::Showing { code, expires_in, wrong_codes, trying } => Self::Showing {
                code: code.as_str().to_string(),
                expires_at: epoch_ms(now + expires_in),
                total_seconds: PAIR_CODE_LIFETIME.as_secs(),
                wrong_codes,
                trying: trying.iter().map(ToString::to_string).collect(),
            },
            PairingStatus::Paired { peer } => Self::Paired { phone_name: peer.name, peer_id: peer.peer_id.to_string() },
            PairingStatus::Expired => Self::Expired,
            PairingStatus::TooManyWrongCodes { last_from } => Self::TooManyWrongCodes { last_from: last_from.map(|address| address.to_string()) },
            PairingStatus::CoolingDown { wait } => Self::CoolingDown { until: epoch_ms(now + wait) },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelRequest {
    pub bundle_id: String,
    pub display_name: String,
    pub download_bytes: u64,
    pub phone_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionMismatch {
    pub update: UpdateSide,
    pub phone_name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum UpdateSide {
    Computer,
    Phone,
}

impl UpdateSide {
    /// The older app updates; a phone on a newer (or unreadable) version means this computer.
    pub fn for_versions(phone: &str, computer: &str) -> Self {
        match (semver(phone), semver(computer)) {
            (Some(phone), Some(computer)) if phone <= computer => Self::Phone,
            _ => Self::Computer,
        }
    }
}

fn semver(version: &str) -> Option<(u64, u64, u64)> {
    let core = version.trim().trim_start_matches('v').split(['-', '+']).next()?;
    let mut parts = core.split('.').map(|part| part.parse::<u64>().ok());
    Some((parts.next()??, parts.next()??, parts.next()??))
}

pub fn epoch_ms(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |since| u64::try_from(since.as_millis()).unwrap_or(u64::MAX))
}

/// Unix seconds as an ISO 8601 time (UTC).
pub fn iso_time(unix_seconds: i64) -> Option<String> {
    Timestamp::from_timestamp(unix_seconds, 0).map(|time| time.to_rfc3339())
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr};
    use std::time::Duration;

    use lectrice_link::{PairingCode, PeerRecord};
    use serde_json::{Value, json};

    use super::*;

    fn to_json(value: impl Serialize) -> Value {
        serde_json::to_value(value).unwrap()
    }

    fn at_epoch_seconds(seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(seconds)
    }

    #[test]
    fn every_union_has_the_ui_shape() {
        assert_eq!(to_json(Listening::Starting), json!("starting"));
        assert_eq!(to_json(PhoneState::Making), json!("making"));
        assert_eq!(to_json(UpdateSide::Computer), json!("computer"));

        assert_eq!(to_json(Notice::WindowsFirstListen), json!({ "kind": "windowsFirstListen" }));
        assert_eq!(to_json(Notice::WindowsPublicNetwork), json!({ "kind": "windowsPublicNetwork" }));
        assert_eq!(
            to_json(Notice::LinuxFirewall { commands: vec!["sudo ufw allow 1/tcp".into()] }),
            json!({ "kind": "linuxFirewall", "commands": ["sudo ufw allow 1/tcp"] })
        );
        assert_eq!(to_json(Notice::NoNetwork), json!({ "kind": "noNetwork" }));
        assert_eq!(to_json(Notice::PortInUse { port: 47878 }), json!({ "kind": "portInUse", "port": 47878 }));

        assert_eq!(to_json(Network::Allowed { name: None }), json!({ "kind": "allowed", "name": null }));
        assert_eq!(to_json(Network::Other { name: Some("Home".into()) }), json!({ "kind": "other", "name": "Home" }));
        assert_eq!(to_json(Network::None), json!({ "kind": "none" }));
    }

    #[test]
    fn every_pairing_state_has_the_ui_shape() {
        let now = at_epoch_seconds(1_000);
        let code = PairingCode::parse("482913").unwrap();
        let from = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 7));
        let peer = PeerRecord::new("Galaxy S10+".into(), [7; 32]);
        let peer_id = peer.peer_id.to_string();
        let showing = PairingStatus::Showing { code, expires_in: Duration::from_secs(90), wrong_codes: 1, trying: vec![from] };

        assert_eq!(to_json(Pairing::from_status(PairingStatus::Closed, now)), json!({ "kind": "none" }));
        assert_eq!(
            to_json(Pairing::from_status(showing, now)),
            json!({ "kind": "showing", "code": "482913", "expiresAt": 1_090_000, "totalSeconds": 120, "wrongCodes": 1, "trying": ["192.168.1.7"] })
        );
        assert_eq!(
            to_json(Pairing::from_status(PairingStatus::Paired { peer }, now)),
            json!({ "kind": "paired", "phoneName": "Galaxy S10+", "peerId": peer_id })
        );
        assert_eq!(to_json(Pairing::from_status(PairingStatus::Expired, now)), json!({ "kind": "expired" }));
        assert_eq!(
            to_json(Pairing::from_status(PairingStatus::TooManyWrongCodes { last_from: Some(from) }, now)),
            json!({ "kind": "tooManyWrongCodes", "lastFrom": "192.168.1.7" })
        );
        assert_eq!(
            to_json(Pairing::from_status(PairingStatus::TooManyWrongCodes { last_from: None }, now)),
            json!({ "kind": "tooManyWrongCodes", "lastFrom": null })
        );
        assert_eq!(
            to_json(Pairing::from_status(PairingStatus::CoolingDown { wait: Duration::from_secs(600) }, now)),
            json!({ "kind": "coolingDown", "until": 1_600_000 })
        );
    }

    #[test]
    fn the_whole_status_has_the_ui_shape() {
        let status = PhoneHelperStatus {
            enabled: true,
            listening: Listening::Ready,
            computer_name: "Kia's laptop".into(),
            addresses: vec!["192.168.1.20:47878".into()],
            notice: None,
            network: Network::Allowed { name: None },
            phones: vec![PairedPhoneDto {
                peer_id: "0123456789abcdef".into(),
                name: "Galaxy S10+".into(),
                state: PhoneState::Offline,
                last_seen_at: iso_time(1_700_000_000),
            }],
            pairing: Pairing::None,
            model_request: Some(ModelRequest {
                bundle_id: "kokoro-en-v1_0-fast".into(),
                display_name: "Fast".into(),
                download_bytes: 140_395_500,
                phone_name: "Galaxy S10+".into(),
            }),
            version_mismatch: Some(VersionMismatch { update: UpdateSide::Phone, phone_name: "Galaxy S10+".into() }),
            download_voices_for_phone: false,
            port: 47878,
        };

        assert_eq!(
            to_json(status),
            json!({
                "enabled": true,
                "listening": "ready",
                "computerName": "Kia's laptop",
                "addresses": ["192.168.1.20:47878"],
                "notice": null,
                "network": { "kind": "allowed", "name": null },
                "phones": [{ "peerId": "0123456789abcdef", "name": "Galaxy S10+", "state": "offline", "lastSeenAt": "2023-11-14T22:13:20+00:00" }],
                "pairing": { "kind": "none" },
                "modelRequest": { "bundleId": "kokoro-en-v1_0-fast", "displayName": "Fast", "downloadBytes": 140_395_500, "phoneName": "Galaxy S10+" },
                "versionMismatch": { "update": "phone", "phoneName": "Galaxy S10+" },
                "downloadVoicesForPhone": false,
                "port": 47878
            })
        );
    }

    #[test]
    fn the_older_app_is_the_one_to_update() {
        assert_eq!(UpdateSide::for_versions("0.4.0", "0.3.1"), UpdateSide::Computer);
        assert_eq!(UpdateSide::for_versions("0.3.0", "0.4.0"), UpdateSide::Phone);
        assert_eq!(UpdateSide::for_versions("v0.10.0-beta", "0.9.9"), UpdateSide::Computer);
        assert_eq!(UpdateSide::for_versions("0.4.0", "0.4.0"), UpdateSide::Phone);
        assert_eq!(UpdateSide::for_versions("garbage", "0.4.0"), UpdateSide::Computer);
    }
}
