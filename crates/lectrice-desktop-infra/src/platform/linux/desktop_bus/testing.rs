use std::io::{BufRead, BufReader};
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Instant;

use tempfile::TempDir;

use super::*;

/// No service folders, so nothing of the real desktop is started on it.
const CONFIG: &str = r#"<busconfig><type>session</type><listen>unix:dir=FOLDER</listen>
<policy context="default"><allow send_destination="*"/><allow receive_sender="*"/><allow own="*"/></policy></busconfig>"#;

pub struct PrivateBus {
    daemon: Child,
    address: String,
    _folder: TempDir,
}

impl PrivateBus {
    /// `None` where there is no `dbus-daemon`; the test is skipped then.
    pub fn start() -> Option<Self> {
        let folder = tempfile::tempdir().unwrap();
        let config = folder.path().join("bus.conf");
        std::fs::write(&config, CONFIG.replace("FOLDER", folder.path().to_str().unwrap())).unwrap();
        let mut command = Command::new("dbus-daemon");
        command.arg("--nofork").arg("--print-address").arg(format!("--config-file={}", config.display())).stdout(Stdio::piped());
        let Ok(mut daemon) = command.spawn() else {
            eprintln!("skipped: no dbus-daemon here");
            return None;
        };
        let mut address = String::new();
        BufReader::new(daemon.stdout.take().unwrap()).read_line(&mut address).unwrap();
        Some(Self { daemon, address: address.trim().into(), _folder: folder })
    }

    /// Another program on the bus.
    pub fn connect(&self) -> Connection {
        connect(Builder::address(self.address.as_str()).unwrap()).unwrap()
    }

    pub fn client(&self) -> Arc<DesktopBus> {
        DesktopBus::at(Addresses { session: Some(self.address.clone()), system: Some(self.address.clone()) }).unwrap()
    }

    /// How many programs are connected, without the one that asks.
    pub fn programs(&self) -> usize {
        let names = zbus::blocking::fdo::DBusProxy::new(&self.connect()).unwrap().list_names().unwrap();
        names.iter().filter(|name| name.starts_with(':')).count() - 1
    }
}

impl Drop for PrivateBus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

/// A bus that takes connections and never says a word.
pub fn silent_bus(folder: &Path) -> (UnixListener, Arc<DesktopBus>) {
    let socket = folder.join("silent");
    let listener = UnixListener::bind(&socket).unwrap();
    let address = Some(format!("unix:path={}", socket.display()));
    (listener, DesktopBus::at(Addresses { session: address.clone(), system: address }).unwrap())
}

#[track_caller]
pub fn wait_until(done: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < end, "not in time");
        std::thread::sleep(Duration::from_millis(5));
    }
}
