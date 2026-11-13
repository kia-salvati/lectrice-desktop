//! The phone helper's desktop adapters (desktop phone-helper spec §2, D23): the paired-phone store, this computer's
//! identity key, the helper's settings, the mDNS advertiser and the rule for which interfaces count as "home".

pub mod advertiser;
mod hex;
pub mod identity;
pub mod interfaces;
pub mod peers;
pub mod settings;

pub use advertiser::{Advertisement, Advertiser, Advertising, MdnsAdvertiser};
pub use identity::FsIdentityStore;
pub use peers::{FsPeerStore, PairedPhone};
pub use settings::{HelperSettings, HelperSettingsStore};
