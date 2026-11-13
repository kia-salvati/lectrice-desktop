//! Tells phones on the allowed network where the helper listens: DNS-SD `_lectrice._tcp` with TXT `v=1` and
//! `id=<peer id>` (file 24 §3.2; no `pair=` key, security review S5), on the listening addresses' interface only.

use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use lectrice_domain::{AppError, AppResult, ErrorName};
use lectrice_link::limits::{PROTOCOL_MAJOR, SERVICE_TYPE};
use mdns_sd::{IfKind, IfPredicate, ServiceDaemon, ServiceInfo};
use tracing::{info, warn};

const SERVICE: &str = "link_mdns";
const DOMAIN: &str = "local.";
const HOST_PREFIX: &str = "lectrice-";
const VERSION_KEY: &str = "v";
const ID_KEY: &str = "id";
const GOODBYE_WAIT: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Advertisement {
    /// The computer name the phone shows.
    pub instance_name: String,
    /// 16 hex digits: how a phone recognises this computer.
    pub peer_id: String,
    pub port: u16,
    pub addresses: Vec<Ipv4Addr>,
}

pub trait Advertiser: Send + Sync {
    fn start(&self, advertisement: &Advertisement) -> AppResult<Box<dyn Advertising>>;
}

/// A running advertisement; `stop` withdraws it.
pub trait Advertising: Send {
    fn stop(self: Box<Self>);
}

pub struct MdnsAdvertiser;

impl Advertiser for MdnsAdvertiser {
    fn start(&self, advertisement: &Advertisement) -> AppResult<Box<dyn Advertising>> {
        let daemon = ServiceDaemon::new().map_err(mdns_error)?;
        let addresses: Vec<IpAddr> = advertisement.addresses.iter().copied().map(IpAddr::V4).collect();
        let allowed: HashSet<IpAddr> = addresses.iter().copied().collect();
        // Applied in order: nothing, then the listening addresses' interface, and never loopback (on by default).
        daemon.disable_interface(IfKind::All).map_err(mdns_error)?;
        daemon.enable_interface(IfKind::Predicate(IfPredicate::new(move |interface| allowed.contains(&interface.ip())))).map_err(mdns_error)?;
        daemon.disable_interface(vec![IfKind::IPv6, IfKind::LoopbackV4, IfKind::LoopbackV6]).map_err(mdns_error)?;

        let service_type = format!("{SERVICE_TYPE}.{DOMAIN}");
        let host_name = format!("{HOST_PREFIX}{}.{DOMAIN}", advertisement.peer_id);
        let version = PROTOCOL_MAJOR.to_string();
        let properties = [(VERSION_KEY, version.as_str()), (ID_KEY, advertisement.peer_id.as_str())];
        let info = ServiceInfo::new(&service_type, &advertisement.instance_name, &host_name, addresses.as_slice(), advertisement.port, &properties[..])
            .map_err(mdns_error)?;
        let fullname = info.get_fullname().to_string();
        daemon.register(info).map_err(mdns_error)?;
        info!(service = SERVICE, port = advertisement.port, addresses = advertisement.addresses.len(), "Advertising on the local network");
        Ok(Box::new(MdnsAdvertising { daemon, fullname }))
    }
}

struct MdnsAdvertising {
    daemon: ServiceDaemon,
    fullname: String,
}

impl Advertising for MdnsAdvertising {
    fn stop(self: Box<Self>) {
        // Sends the "goodbye" packets before the daemon stops.
        match self.daemon.unregister(&self.fullname) {
            Ok(done) => {
                if done.recv_timeout(GOODBYE_WAIT).is_err() {
                    warn!(service = SERVICE, "The advertisement's withdrawal wasn't confirmed");
                }
            }
            Err(error) => warn!(service = SERVICE, error = %error, "Cannot withdraw the advertisement"),
        }
        if let Err(error) = self.daemon.shutdown() {
            warn!(service = SERVICE, error = %error, "Cannot stop the mDNS responder");
        }
        info!(service = SERVICE, "Advertising stopped");
    }
}

fn mdns_error(error: mdns_sd::Error) -> AppError {
    AppError::new(ErrorName::Internal).with_detail("mDNS advertising failed").with_source(error)
}
