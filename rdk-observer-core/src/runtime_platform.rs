//! Platform specific dependencies of the runtime.
//!
//! Components never access `/proc`, `/sys` or the netlink process connector
//! directly, they go through the [RuntimePlatform] stored in `RuntimeContext`.
//! The default platform describes the real system, tests replace it with a
//! procfs/sysfs tree in a temp directory and a process discovery they feed.
//!
//! The platform is set once when the `Runtime` is created and is shared
//! read-only to all workers.

use crate::process_discovery::NetlinkProcessDiscovery;
use std::path::PathBuf;
use std::sync::Arc;

////////////////////////////////////////////////////////////////////////////////
/// Provides platform specific dependencies used by components, useful for testing
pub struct RuntimePlatform {
    /// Root of the sysfs mount, `/sys` on a real system
    pub sys_root: PathBuf,
    /// Root of the procfs mount, `/proc` on a real system
    pub proc_root: PathBuf,
    /// Builder for the NetlinkProcessDiscovery component,
    /// called on worker start and again whenever discovery closes
    pub process_discovery: Arc<dyn Fn() -> NetlinkProcessDiscovery + Send + Sync>,
}

impl Default for RuntimePlatform {
    ////////////////////////////////////////////////////////////////////////////////
    fn default() -> Self {
        Self {
            sys_root: PathBuf::from("/sys"),
            proc_root: PathBuf::from("/proc"),
            process_discovery: Arc::new(NetlinkProcessDiscovery::default),
        }
    }
}
