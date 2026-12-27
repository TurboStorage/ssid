//! Drive queries that work whichever storage driver serves the drive.
//!
//! Each route is tried in order and the first one that gives a real page for that exact drive is kept and remembered, so
//! a refresh goes straight to it. Every answer is checked: a driver that reports success can still return another page.
#![deny(unsafe_op_in_unsafe_fn)]

pub mod ata;
pub mod bridge;
pub mod cable;
pub mod frames;
pub mod pages;
pub mod stack;
#[cfg(feature = "tape")]
pub mod tape;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

pub use frames::{AtaRead, Command, Reply};
#[cfg(target_os = "linux")]
pub use linux::Drive;
pub use pages::{Listed, Tie};
#[cfg(windows)]
pub use windows::{seal, seals, temperatures, volumes_on, Drive, Link, Temperatures};

/// What tells that a disk number still means the same drive: what the system says about the drive, its size, the place
/// the system gave it, and when it arrived there. The drive itself is asked nothing for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seal {
    pub number: u32,
    pub listed: Listed,
    pub bytes: u64,
    /// The disk's instance ID in the device tree. Two drives never share one at the same time.
    pub instance: String,
    /// When the disk last arrived. A drive that was pulled out and one put in its place have another time.
    pub arrived: Vec<u8>,
}

impl Seal {
    /// The seal belongs to a listed disk: the same size, and the same place at the end of the ID the list made for it.
    pub fn belongs_to(&self, bytes: i64, private_id: &str) -> bool {
        let (id, place) = (private_id.to_ascii_uppercase(), self.instance.to_ascii_uppercase());
        u64::try_from(bytes) == Ok(self.bytes) && !place.is_empty() && id.strip_suffix(&place).is_some_and(|rest| rest.ends_with(' '))
    }
}

/// A way to reach the drive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Route {
    AdapterQuery,
    DeviceQuery,
    IntelRst,
    IntelVroc,
    NvmeMiniport,
    SamsungDriver,
    RealtekUsb,
    RealtekFull,
    AsmediaUsb,
    JmicronUsb,
    LinuxNvme,
    AtaPassThrough,
    ScsiToAta,
}

impl Route {
    pub fn name(self) -> &'static str {
        match self {
            Route::AdapterQuery => "Windows storage query",
            Route::DeviceQuery => "Windows storage query for the disk",
            Route::IntelRst => "Intel RST pass-through",
            Route::IntelVroc => "Intel VROC pass-through",
            Route::NvmeMiniport => "NVMe driver pass-through",
            Route::SamsungDriver => "Samsung driver pass-through",
            Route::RealtekUsb => "Realtek USB bridge",
            Route::RealtekFull => "Realtek USB bridge, complete commands",
            Route::AsmediaUsb => "ASMedia USB bridge",
            Route::JmicronUsb => "JMicron USB bridge, complete commands",
            Route::LinuxNvme => "Linux NVMe driver",
            Route::AtaPassThrough => "Windows ATA pass-through",
            Route::ScsiToAta => "SCSI to ATA translation",
        }
    }
    /// Read successfully on a real drive with this code. The others are built from their published structures only.
    pub fn proven(self) -> bool {
        matches!(self, Route::AdapterQuery | Route::DeviceQuery | Route::IntelRst | Route::LinuxNvme)
    }
    /// `proven`, or a USB bridge of the very kind it was read through.
    pub fn proven_through(self, driver: &Driver) -> bool {
        let tried = match driver.usb {
            Some((0x0BDA, 0x9210)) => matches!(self, Route::RealtekUsb | Route::RealtekFull),
            Some((0x0781, 0x55A8) | (0x4791, 0x2065)) => self == Route::AsmediaUsb,
            _ => false,
        };
        // On Linux one adapter was tried, with the kernel's plain USB storage driver.
        let tried = tried && (cfg!(windows) || driver.usb == Some((0x0781, 0x55A8)) && driver.service == "usb-storage");
        self.proven() || tried
    }
    /// A USB bridge that passes on whole NVMe commands.
    pub fn complete_bridge(self) -> bool {
        matches!(self, Route::RealtekFull | Route::JmicronUsb)
    }
    /// The request goes to the disk itself, not to a port with an address on it.
    pub fn same_handle(self) -> bool {
        !matches!(self, Route::IntelRst | Route::IntelVroc | Route::NvmeMiniport)
    }
}

/// The driver that serves the drive.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Driver {
    /// The controller's driver: its service or module name, description, version and maker.
    pub service: String,
    pub description: String,
    pub version: String,
    pub maker: String,
    /// The driver on the disk itself.
    pub disk: stack::DiskDriver,
    /// On Linux the controller can sit behind Intel's VMD.
    pub behind_vmd: bool,
    /// Vendor and device ID of the controller Windows shows. Behind a RAID or VMD driver that is not the drive.
    pub pci: Option<(u16, u16)>,
    /// Vendor and device ID of the board, which many brands leave at the controller maker's own numbers.
    pub board: Option<(u16, u16)>,
    pub usb: Option<(u16, u16)>,
    /// The USB device's own revision number. Some makers use one number for two different adapters.
    pub usb_revision: Option<u16>,
    /// The USB device as it is plugged in now. The same device has another one after it was unplugged.
    pub plugged: String,
    /// The USB device describes itself as an ASMedia NVMe bridge does. Only looked at when its number is not a known one.
    pub asmedia_layout: bool,
    /// The drive's PCIe link runs through a Thunderbolt or USB4 cable.
    pub thunderbolt: bool,
    /// The controller is a RAID or VMD controller that hides the drive's own PCIe function.
    pub hides_drive: bool,
}

impl Driver {
    fn is(&self, front: &str) -> bool {
        self.service.get(..front.len()).is_some_and(|start| start.eq_ignore_ascii_case(front))
    }
}

/// Which routes to try for an NVMe read, in order. A driver's private request is sent only to that driver.
pub fn nvme_routes(driver: &Driver) -> Vec<Route> {
    if driver.usb.is_some() {
        return bridge::chip(driver).map_or(Vec::new(), |chip| chip.routes().to_vec());
    }
    let mut routes = vec![Route::AdapterQuery, Route::DeviceQuery];
    if driver.is("iaVROC") {
        routes.push(Route::IntelVroc);
    } else if driver.is("iaStor") {
        routes.push(Route::IntelRst);
    } else if driver.is("secnvme") {
        routes.push(Route::SamsungDriver);
    } else if driver.is("IaNVMe") || driver.service.eq_ignore_ascii_case("nvme") || driver.is("ocznvme") || driver.is("nvmeofa") {
        routes.push(Route::NvmeMiniport);
    }
    routes
}

/// PCI bridges inside Thunderbolt and USB4 chips, from the Linux Thunderbolt driver (nhi.h), and Maple Ridge's two as seen
/// on add-in and mainboard controllers. A drive below one of them is on a cable.
pub fn thunderbolt_bridge(pci: (u16, u16)) -> bool {
    matches!(pci, (0x8086, 0x1133 | 0x1136 | 0x157E | 0x15C0 | 0x15D3 | 0x15DA | 0x15E7 | 0x15EA | 0x15EF | 0x5786 | 0x57A4))
}

/// Why a read has no answer, in words that can be shown as they are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    NoDisk,
    NeedsAdministrator { driver: String },
    /// Nothing the crate knows gets this read through the driver.
    DriverRefuses { driver: String },
    /// Answers came back, but none belongs to this drive, as with a RAID volume.
    NotThisDrive { driver: String },
    DriveRefuses { kind: u8, code: u8 },
    /// A USB adapter did not answer a command in time.
    AdapterSilent,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::NoDisk => f.write_str("The drive could not be opened."),
            Refusal::NeedsAdministrator { driver } => write!(f, "{driver} answers this only for an administrator."),
            Refusal::DriverRefuses { driver } => write!(f, "{driver} does not pass this request to the drive."),
            Refusal::NotThisDrive { driver } => write!(f, "{driver} did not return this drive's own page. A RAID volume has none."),
            Refusal::DriveRefuses { kind, code } => write!(f, "The drive refused this request (status {kind:X}h/{code:02X}h)."),
            Refusal::AdapterSilent => f.write_str("The USB adapter stopped answering, so SSID sends it nothing more. Unplug it and plug it in again."),
        }
    }
}

/// What one route did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Denied,
    Refused,
    Drive { kind: u8, code: u8 },
    /// A USB adapter does not know this SCSI command.
    UnknownCommand,
    /// A USB adapter did not answer in time.
    Silent,
}

impl Failure {
    pub(crate) fn refusal(self, driver: &Driver) -> Refusal {
        match self {
            Failure::Denied => Refusal::NeedsAdministrator { driver: driver.plain_name() },
            Failure::Refused | Failure::UnknownCommand => Refusal::DriverRefuses { driver: driver.plain_name() },
            Failure::Drive { kind, code } => Refusal::DriveRefuses { kind, code },
            Failure::Silent => Refusal::AdapterSilent,
        }
    }
}

/// Sends one read over one route.
pub trait Transport {
    fn send(&mut self, route: Route, command: Command) -> Result<Reply, Failure>;
}

/// The route found for a drive, with its own Identify Controller page.
#[derive(Clone, Debug)]
pub struct Found {
    pub route: Route,
    pub tie: Tie,
    pub controller: Vec<u8>,
    /// Which namespace of the drive this disk is. None when the drive can have several and nothing names this one.
    pub nsid: Option<u32>,
}

/// Tries the routes in order and keeps the first that returns this drive's own Identify Controller page.
pub fn find_route(routes: &[Route], listed: &Listed, driver: &Driver, transport: &mut impl Transport) -> Result<Found, Refusal> {
    let (mut denied, mut other, mut refused) = (false, false, None);
    for &route in routes {
        let controller = match transport.send(route, Command::IdentifyController) {
            Ok(reply) if pages::is_controller(&reply.data) => reply.data,
            Ok(_) => continue,
            Err(Failure::Denied) => {
                denied = true;
                continue;
            }
            Err(Failure::Drive { kind, code }) => {
                refused = Some((kind, code));
                continue;
            }
            Err(Failure::Refused | Failure::UnknownCommand) => continue,
            Err(Failure::Silent) => return Err(Refusal::AdapterSilent),
        };
        let mut silent = false;
        let mut page = |nsid| {
            let reply = transport.send(route, Command::IdentifyNamespace { nsid });
            silent |= reply == Err(Failure::Silent);
            reply.ok().map(|reply| reply.data)
        };
        let mut tied = pages::tie(listed, &controller, page(1).as_deref(), route.same_handle());
        let most = pages::namespaces(&controller);
        let mut nsid = (most == 1 || tied == Some(Tie::NamespaceId)).then_some(1);
        // A drive can be split into several disks. The identifier tells which part this disk is.
        if nsid.is_none() {
            nsid = (2..=most.min(32)).find(|nsid| pages::tie(listed, &controller, page(*nsid).as_deref(), route.same_handle()) == Some(Tie::NamespaceId));
            if nsid.is_some() {
                tied = Some(Tie::NamespaceId);
            }
        }
        if silent {
            return Err(Refusal::AdapterSilent);
        }
        let bridge = route.complete_bridge() || matches!(route, Route::RealtekUsb | Route::AsmediaUsb);
        match tied {
            Some(tie) => return Ok(Found { route, tie, controller, nsid }),
            // A bridge shows Windows its own name and number, and there is one drive behind its disk handle.
            None if bridge => return Ok(Found { route, tie: Tie::Name, controller, nsid }),
            None => other = true,
        }
    }
    let driver = driver.plain_name();
    Err(match (denied, other, refused) {
        (true, ..) => Refusal::NeedsAdministrator { driver },
        (_, true, _) => Refusal::NotThisDrive { driver },
        (_, _, Some((kind, code))) => Refusal::DriveRefuses { kind, code },
        _ => Refusal::DriverRefuses { driver },
    })
}

/// Logs that can be taken from Windows' own query when the full route is not open to this user. The health log proves
/// itself, and the namespace page too. Settings do not: Intel RST answers 0 for settings the drive has.
pub fn trusted_without_route(command: Command, data: &[u8]) -> bool {
    match command {
        Command::Log { id: 2, .. } => pages::is_health(data),
        Command::IdentifyNamespace { .. } => pages::is_namespace(data),
        _ => false,
    }
}
