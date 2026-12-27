// A release build opens only its own window, not a console beside it.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod cell;
mod child;
mod cloud;
mod desk;
mod engine;
mod fetch;
mod folder;
mod keys;
mod local;
mod makers;
mod phison;
mod press;
#[cfg(all(test, any(windows, target_os = "linux")))]
mod sent;
mod settings;
#[cfg(windows)]
mod tool_run;
#[cfg(target_os = "linux")]
mod linux_helper;
#[cfg(target_os = "linux")]
mod linux_nvme;

use serde_json::{json, Value};
use std::collections::HashMap;
use std::env;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
use std::ffi::c_void;
#[cfg(windows)]
use std::os::windows::fs::OpenOptionsExt;
#[cfg(windows)]
use std::os::windows::io::AsRawHandle;

const LIVE_INVENTORY_QUERY: &str = r#"$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
$enumerated = @(Get-Disk)
$letters = @(Get-Partition | Where-Object { $_.DriveLetter -match '^[A-Za-z]$' })
$cimDisks = @(Get-CimInstance Win32_DiskDrive -ErrorAction SilentlyContinue)
$scsiControllerMap = @{}
foreach ($scsiLink in @(Get-CimInstance Win32_SCSIControllerDevice -ErrorAction SilentlyContinue)) {
    if ($scsiLink.Dependent -and $scsiLink.Antecedent) {
        $scsiControllerMap[[string]$scsiLink.Dependent.DeviceID] = [string]$scsiLink.Antecedent.DeviceID
    }
}
$disks = @($enumerated | ForEach-Object {
    $disk = $_
    $driveLetters = @($letters | Where-Object DiskNumber -eq $disk.Number | ForEach-Object { [string]$_.DriveLetter })
    $cimDisk = $cimDisks | Where-Object Index -eq $disk.Number | Select-Object -First 1
    $bitlocker = "Unknown"
    $bitlockerVolumes = @()
    try {
        $isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
        if (-not $isAdmin) {
            $bitlocker = "Unknown"
            foreach ($driveLetter in $driveLetters) {
                $bitlockerVolumes += [pscustomobject]@{ mountPoint = "{0}:" -f $driveLetter; volumeStatus = "Unknown"; protectionStatus = "Unknown"; lockStatus = "Unknown"; encryptionPercentage = $null; encryptionMethod = "Unknown"; reason = "administrator-required" }
            }
        } elseif (Get-Command Get-BitLockerVolume -ErrorAction SilentlyContinue) {
            $results = @()
            foreach ($driveLetter in $driveLetters) {
                try {
                    $mountPoint = "{0}:" -f $driveLetter
                    $volume = Get-BitLockerVolume -MountPoint $mountPoint -ErrorAction Stop | Select-Object -First 1
                    if ($null -eq $volume) {
                        $results += "{0}: Unknown" -f $driveLetter
                        $bitlockerVolumes += [pscustomobject]@{ mountPoint = $mountPoint; volumeStatus = "Unknown"; protectionStatus = "Unknown"; lockStatus = "Unknown"; encryptionPercentage = $null; encryptionMethod = "Unknown"; reason = "unknown" }
                    } else {
                        $statusText = "{0} | {1} | {2}" -f $volume.VolumeStatus, $volume.ProtectionStatus, $volume.EncryptionMethod
                        $results += "{0}: {1}" -f $driveLetter, $statusText
                        $bitlockerVolumes += [pscustomobject]@{ mountPoint = $mountPoint; volumeStatus = [string]$volume.VolumeStatus; protectionStatus = [string]$volume.ProtectionStatus; lockStatus = [string]$volume.LockStatus; encryptionPercentage = [int]$volume.EncryptionPercentage; encryptionMethod = [string]$volume.EncryptionMethod; reason = $null }
                    }
                } catch {
                    $results += "{0}: Unknown" -f $driveLetter
                    $bitlockerVolumes += [pscustomobject]@{ mountPoint = "{0}:" -f $driveLetter; volumeStatus = "Unknown"; protectionStatus = "Unknown"; lockStatus = "Unknown"; encryptionPercentage = $null; encryptionMethod = "Unknown"; reason = "unknown" }
                }
            }
            if ($results.Count -gt 0) {
                $bitlocker = $results -join "; "
            }
        } else {
            $bitlocker = "Unknown"
            foreach ($driveLetter in $driveLetters) {
                $bitlockerVolumes += [pscustomobject]@{ mountPoint = "{0}:" -f $driveLetter; volumeStatus = "Unknown"; protectionStatus = "Unknown"; lockStatus = "Unknown"; encryptionPercentage = $null; encryptionMethod = "Unknown"; reason = "unknown" }
            }
        }
    } catch {
        $bitlocker = "Unknown"
        foreach ($driveLetter in $driveLetters) {
            $bitlockerVolumes += [pscustomobject]@{ mountPoint = "{0}:" -f $driveLetter; volumeStatus = "Unknown"; protectionStatus = "Unknown"; lockStatus = "Unknown"; encryptionPercentage = $null; encryptionMethod = "Unknown"; reason = "unknown" }
        }
    }


    $firmware = if ($null -ne $cimDisk -and $cimDisk.Index -eq $disk.Number -and ([string]$cimDisk.Model).Trim() -eq ([string]$disk.FriendlyName).Trim() -and ([string]$cimDisk.FirmwareRevision).Trim()) { ([string]$cimDisk.FirmwareRevision).Trim() } else { '' }
    if (-not $firmware) { $firmware = ([string]$disk.FirmwareVersion).Trim() }

    $pciController = $null
    $currentLinkSpeed = $null
    $currentLinkWidth = $null
    $maxLinkSpeed = $null
    $maxLinkWidth = $null
    if ([string]$disk.BusType -eq 'NVMe') {
        $node = $null
        if ($null -ne $cimDisk -and $cimDisk.PNPDeviceID -and $scsiControllerMap.ContainsKey([string]$cimDisk.PNPDeviceID)) {
            $node = [string]$scsiControllerMap[[string]$cimDisk.PNPDeviceID]
        } elseif ($null -ne $cimDisk) {
            $node = [string]$cimDisk.PNPDeviceID
        }
        for ($i = 0; $i -lt 8 -and $node; $i++) {
            if ($node -match '^PCI\\VEN_([0-9A-Fa-f]{4})&DEV_([0-9A-Fa-f]{4})') {
                $pciController = ('{0}:{1}' -f $Matches[1], $Matches[2]).ToUpperInvariant()
                $linkProperties = @(if (-not $skipLink) { Get-PnpDeviceProperty -InstanceId $node -KeyName @('DEVPKEY_PciDevice_CurrentLinkSpeed', 'DEVPKEY_PciDevice_CurrentLinkWidth', 'DEVPKEY_PciDevice_MaxLinkSpeed', 'DEVPKEY_PciDevice_MaxLinkWidth') -ErrorAction SilentlyContinue })
                $linkSpeedProperty = $linkProperties | Where-Object { $_.KeyName -eq 'DEVPKEY_PciDevice_CurrentLinkSpeed' } | Select-Object -First 1
                if ($linkSpeedProperty) { $currentLinkSpeed = $linkSpeedProperty.Data }
                $linkWidthProperty = $linkProperties | Where-Object { $_.KeyName -eq 'DEVPKEY_PciDevice_CurrentLinkWidth' } | Select-Object -First 1
                if ($linkWidthProperty) { $currentLinkWidth = $linkWidthProperty.Data }
                $maxSpeedProperty = $linkProperties | Where-Object { $_.KeyName -eq 'DEVPKEY_PciDevice_MaxLinkSpeed' } | Select-Object -First 1
                if ($maxSpeedProperty) { $maxLinkSpeed = $maxSpeedProperty.Data }
                $maxWidthProperty = $linkProperties | Where-Object { $_.KeyName -eq 'DEVPKEY_PciDevice_MaxLinkWidth' } | Select-Object -First 1
                if ($maxWidthProperty) { $maxLinkWidth = $maxWidthProperty.Data }
                break
            }
            $node = (Get-PnpDeviceProperty -InstanceId $node -KeyName DEVPKEY_Device_Parent -ErrorAction SilentlyContinue).Data
        }
    }
    [pscustomobject]@{
        diskNumber = [int]$disk.Number
        model = [string]$disk.FriendlyName
        firmware = $firmware
        pciController = $pciController
        currentLinkSpeed = $currentLinkSpeed
        currentLinkWidth = $currentLinkWidth
        maxLinkSpeed = $maxLinkSpeed
        maxLinkWidth = $maxLinkWidth
        health = [string]$disk.HealthStatus
        bitlocker = $bitlocker
        bitlockerVolumes = $bitlockerVolumes


        bus = [string]$disk.BusType
        sizeBytes = [long]$disk.Size
        driveLetters = $driveLetters
        boot = [bool]$disk.IsBoot
        system = [bool]$disk.IsSystem
        serialReported = -not [string]::IsNullOrWhiteSpace($disk.SerialNumber)
        privateSerial = [string]$disk.SerialNumber
        privateId = $(if ([string]$disk.UniqueId) { ('{0} {1}' -f $disk.UniqueId, $cimDisk.PNPDeviceID).Trim() } else { '' })
    }
})
[pscustomobject]@{
    host = $env:COMPUTERNAME
    observedAt = [DateTimeOffset]::Now.ToString('o')
    enumeratedCount = $enumerated.Count
    disks = $disks
} | ConvertTo-Json -Depth 5"#;

const LIVE_IDENTITY_QUERY: &str = r#"$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
$enumerated = @(Get-Disk)
$letters = @(Get-Partition | Where-Object { $_.DriveLetter -match '^[A-Za-z]$' })
$cimDisks = @(Get-CimInstance Win32_DiskDrive -ErrorAction SilentlyContinue)
$scsiControllerMap = @{}
foreach ($scsiLink in @(Get-CimInstance Win32_SCSIControllerDevice -ErrorAction SilentlyContinue)) {
    if ($scsiLink.Dependent -and $scsiLink.Antecedent) {
        $scsiControllerMap[[string]$scsiLink.Dependent.DeviceID] = [string]$scsiLink.Antecedent.DeviceID
    }
}
$disks = @($enumerated | ForEach-Object {
    $disk = $_
    $driveLetters = @($letters | Where-Object DiskNumber -eq $disk.Number | ForEach-Object { [string]$_.DriveLetter })
    $cimDisk = $cimDisks | Where-Object Index -eq $disk.Number | Select-Object -First 1
    $firmware = if ($null -ne $cimDisk -and $cimDisk.Index -eq $disk.Number -and ([string]$cimDisk.Model).Trim() -eq ([string]$disk.FriendlyName).Trim() -and ([string]$cimDisk.FirmwareRevision).Trim()) { ([string]$cimDisk.FirmwareRevision).Trim() } else { '' }
    if (-not $firmware) { $firmware = ([string]$disk.FirmwareVersion).Trim() }
    $pciController = $null
    if ([string]$disk.BusType -eq 'NVMe') {
        $node = $null
        if ($null -ne $cimDisk -and $cimDisk.PNPDeviceID -and $scsiControllerMap.ContainsKey([string]$cimDisk.PNPDeviceID)) {
            $node = [string]$scsiControllerMap[[string]$cimDisk.PNPDeviceID]
        } elseif ($null -ne $cimDisk) {
            $node = [string]$cimDisk.PNPDeviceID
        }
        for ($i = 0; $i -lt 8 -and $node; $i++) {
            if ($node -match '^PCI\\VEN_([0-9A-Fa-f]{4})&DEV_([0-9A-Fa-f]{4})') {
                $pciController = ('{0}:{1}' -f $Matches[1], $Matches[2]).ToUpperInvariant()
                break
            }
            $node = (Get-PnpDeviceProperty -InstanceId $node -KeyName DEVPKEY_Device_Parent -ErrorAction SilentlyContinue).Data
        }
    }
    [pscustomobject]@{
        diskNumber = [int]$disk.Number
        model = [string]$disk.FriendlyName
        firmware = $firmware
        pciController = $pciController
        bus = [string]$disk.BusType
        sizeBytes = [long]$disk.Size
        driveLetters = $driveLetters
        boot = [bool]$disk.IsBoot
        system = [bool]$disk.IsSystem
        privateId = $(if ([string]$disk.UniqueId) { ('{0} {1}' -f $disk.UniqueId, $cimDisk.PNPDeviceID).Trim() } else { '' })
    }
})
[pscustomobject]@{
    host = $env:COMPUTERNAME
    observedAt = [DateTimeOffset]::Now.ToString('o')
    enumeratedCount = $enumerated.Count
    disks = $disks
} | ConvertTo-Json -Depth 5"#;

#[derive(Clone, Debug, PartialEq, Eq)]
struct CachedIdentity {
    disk_number: u64,
    model: String,
    firmware: String,
    pci_controller: String,
    bus: String,
    size_bytes: i64,
    drive_letters: Vec<String>,
    private_id: String,
    /// The serial number the system lists. It never goes to the window.
    private_serial: String,
    /// The NVMe drive inside a USB adapter that passes complete NVMe commands.
    inner: Option<InnerDrive>,
    /// The maker of the chip in the USB adapter, when its USB number tells.
    adapter: Option<&'static str>,
    /// Windows' own answers about the disk when it was listed. With it one direct question confirms the drive.
    seal: Option<drive_routes::Seal>,
}

impl CachedIdentity {
    /// Keeps the disk's seal only when it was the same before and after the list was made. A drive that was swapped in
    /// between gets none.
    #[cfg_attr(not(windows), allow(dead_code))]
    fn sealed(mut self, before: &[drive_routes::Seal], after: &[drive_routes::Seal]) -> Self {
        self.seal = after.iter().find(|seal| u64::from(seal.number) == self.disk_number && seal.belongs_to(self.size_bytes, &self.private_id) && before.contains(seal)).cloned();
        self
    }
    /// The drive itself, whatever number or token it has now. This never leaves the program.
    fn itself(&self) -> String {
        format!("{} | {} | {} | {} | {}", self.private_id, self.model, self.firmware, self.size_bytes, self.inner.as_ref().map_or("", |inner| &inner.serial))
    }
    /// SSID can send this drive's controller its own reads.
    fn sees_controller(&self) -> bool {
        self.bus == "NVMe" || self.inner.is_some()
    }
}

/// What a drive in a USB adapter said about itself when it was listed. The adapter shows the system its own name, and
/// adapters of one kind can share a serial number, so only this tells that the same drive is still in it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct InnerDrive {
    vendor: u16,
    model: String,
    serial: String,
    firmware: String,
    /// The Linux block device.
    device: String,
}

impl InnerDrive {
    #[cfg_attr(all(not(windows), not(target_os = "linux")), allow(dead_code))]
    fn new(page: &[u8], device: String) -> Self {
        use drive_routes::pages;
        Self { vendor: u16::from_le_bytes([page[0], page[1]]), model: pages::model(page), serial: pages::serial(page), firmware: pages::firmware(page), device }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct IdentifyInfo {
    vendor_id: u16,
    model: String,
    serial: String,
    firmware: String,
    controller_id: u16,
    version: String,
    command_effects_log_supported: bool,
    power_state_count: u32,
    hmb_preferred_4kib: u32,
    namespace_count: u32,
    vendor_nonzero_byte_count: usize,
    /// The PCI ID the system lists belongs to a RAID or VMD controller in front of the drive.
    behind_controller: bool,
}

static TOKEN_GENERATION: AtomicU64 = AtomicU64::new(0);

/// The number of a new list. On Linux the window and its helper both make lists, and a helper can be started again, so the number of
/// the process is in it. Otherwise the same token could mean one drive in one of them and another drive in the other.
fn next_generation() -> u64 {
    u64::from(std::process::id()) << 32 | (TOKEN_GENERATION.fetch_add(1, Ordering::SeqCst) + 1) & 0xFFFF_FFFF
}
static READ_LOCK: Mutex<()> = Mutex::new(());

fn token_cache() -> &'static Mutex<HashMap<String, CachedIdentity>> {
    static CACHE: OnceLock<Mutex<HashMap<String, CachedIdentity>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

#[tauri::command]
fn ssid_dispatch(request: Value) -> Value {
    if !matches!(request.get("op").and_then(Value::as_str), Some("components" | "vlo_files")) {
        return json!({
            "ok": false,
            "error": "Unsupported operation."
        });
    }
    ssid_service::dispatch_value(request)
}

/// Runs each query it reads from its input and marks the end of the answer. It ends when the app does.
#[cfg(windows)]
const QUERY_LOOP: &str = r#"$text = ''
while ($null -ne ($line = [Console]::In.ReadLine())) {
    if ($line -ne '~run~') { $text += $line + "`n"; continue }
    try { & ([ScriptBlock]::Create($text)) | ForEach-Object { [Console]::Out.WriteLine([string]$_) } } catch { [Console]::Out.WriteLine('~failed~') }
    [Console]::Out.WriteLine('~end~')
    $text = ''
}"#;

#[cfg(windows)]
struct QueryShell {
    child: std::process::Child,
    input: std::process::ChildStdin,
    output: std::io::BufReader<std::process::ChildStdout>,
}

#[cfg(windows)]
impl QueryShell {
    fn start() -> Option<Self> {
        let mut child = Command::new(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", QUERY_LOOP])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(0x0800_0000)
            .spawn()
            .ok()?;
        let (input, output) = (child.stdin.take()?, child.stdout.take()?);
        Some(Self { child, input, output: std::io::BufReader::new(output) })
    }

    /// The query's output, or None when PowerShell went away. The inner error is a query that failed.
    fn ask(&mut self, query: &str) -> Option<Result<Vec<u8>, String>> {
        use std::io::{BufRead, Write};
        self.input.write_all(format!("{}\n~run~\n", query.trim_end()).as_bytes()).ok()?;
        self.input.flush().ok()?;
        let (mut answer, mut failed) = (Vec::new(), false);
        loop {
            let from = answer.len();
            if self.output.read_until(b'\n', &mut answer).ok()? == 0 {
                return None;
            }
            match answer[from..].trim_ascii() {
                b"~end~" => {
                    answer.truncate(from);
                    return Some(if failed { Err("Windows live inventory failed.".to_string()) } else { Ok(answer) });
                }
                b"~failed~" => failed = true,
                _ => {}
            }
        }
    }
}

#[cfg(windows)]
impl Drop for QueryShell {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Every call asks Windows again. Only the PowerShell process is kept, because starting it is the slow part.
#[cfg(windows)]
fn run_powershell_query_raw(query: &str) -> Result<Value, String> {
    #[cfg(test)]
    if let Some(list) = drive_routes::tape::list() {
        return Ok(serde_json::from_str(&list).expect("a list"));
    }
    static SHELL: Mutex<Option<QueryShell>> = Mutex::new(None);
    let mut shell = SHELL.lock().map_err(|_| "Windows live inventory is unavailable.".to_string())?;
    let mut answer = None;
    for _ in 0..2 {
        if shell.is_none() {
            *shell = QueryShell::start();
        }
        answer = shell.as_mut().and_then(|shell| shell.ask(query));
        if answer.is_some() {
            break;
        }
        *shell = None;
    }
    let output = answer.ok_or_else(|| "Failed to start Windows PowerShell.".to_string())??;
    if output.trim_ascii().is_empty() {
        return Err("Windows live inventory returned no output.".to_string());
    }
    serde_json::from_slice(&output)
        .map_err(|_| "Windows live inventory returned invalid JSON.".to_string())
}

#[cfg(windows)]
fn run_fixed_inventory_raw() -> Result<Value, String> {
    run_powershell_query_raw(LIVE_INVENTORY_QUERY)
}

#[cfg(windows)]
fn run_fixed_identity_raw() -> Result<Value, String> {
    run_powershell_query_raw(LIVE_IDENTITY_QUERY)
}

#[cfg(target_os = "linux")]
fn linux_sysfs_trim(path: &str) -> Option<String> {
    let value = std::fs::read_to_string(path).ok()?;
    let trimmed = value.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// The disk number of an NVMe device name. A drive can be split into several disks (nvme1n1, nvme1n2), so the number holds
/// the controller and, in steps of 1000, which part it is.
#[cfg(target_os = "linux")]
fn linux_nvme_disk_number(name: &str) -> Option<u64> {
    let controller = linux_parse_nvme_controller(name).filter(|c| *c < LINUX_PART)?;
    let part = name.rsplit('n').next()?.parse::<u64>().ok().filter(|p| (1..LINUX_PART).contains(p))?;
    Some(controller + (part - 1) * LINUX_PART)
}
#[cfg(target_os = "linux")]
const LINUX_PART: u64 = 1000;

/// The namespace ID of a disk: the kernel's own file, since the number in the name can differ from it.
#[cfg(target_os = "linux")]
fn linux_nsid(disk_number: u64) -> u64 {
    let (controller, part) = (disk_number % LINUX_PART, disk_number / LINUX_PART + 1);
    linux_sysfs_trim(&format!("/sys/block/nvme{controller}n{part}/nsid")).and_then(|id| id.parse().ok()).unwrap_or(part)
}

#[cfg(target_os = "linux")]
fn linux_parse_nvme_controller(name: &str) -> Option<u64> {
    let rest = name.strip_prefix("nvme")?;
    let npos = rest.find('n')?;
    let controller = &rest[..npos];
    let namespace = &rest[npos + 1..];
    if controller.is_empty() || namespace.is_empty() {
        return None;
    }
    if !controller.bytes().all(|b| b.is_ascii_digit())
        || !namespace.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    controller.parse::<u64>().ok()
}


#[cfg(target_os = "linux")]
fn linux_pad_hex(value: &str) -> Option<String> {
    let trimmed = value.trim();
    let stripped = if trimmed.len() >= 2 && trimmed[..2].eq_ignore_ascii_case("0x") {
        &trimmed[2..]
    } else {
        trimmed
    };
    if stripped.is_empty() || !stripped.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let upper = stripped.to_uppercase();
    Some(format!("{:0>4}", upper))
}

#[cfg(target_os = "linux")]
fn linux_pci_controller(controller: u64) -> Value {
    let vendor = match linux_sysfs_trim(&format!("/sys/class/nvme/nvme{}/device/vendor", controller)) {
        Some(v) => v,
        None => return Value::Null,
    };
    let device = match linux_sysfs_trim(&format!("/sys/class/nvme/nvme{}/device/device", controller)) {
        Some(d) => d,
        None => return Value::Null,
    };
    match (linux_pad_hex(&vendor), linux_pad_hex(&device)) {
        (Some(v), Some(d)) => json!(format!("{}:{}", v, d)),
        _ => Value::Null,
    }
}

#[cfg(target_os = "linux")]
fn linux_pcie_gen_code(value: &str) -> Option<u64> {
    let num: String = value
        .trim()
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let parsed: f64 = num.parse().ok()?;
    if (parsed - 2.5).abs() < 0.01 {
        Some(1)
    } else if (parsed - 5.0).abs() < 0.01 {
        Some(2)
    } else if (parsed - 8.0).abs() < 0.01 {
        Some(3)
    } else if (parsed - 16.0).abs() < 0.01 {
        Some(4)
    } else if (parsed - 32.0).abs() < 0.01 {
        Some(5)
    } else if (parsed - 64.0).abs() < 0.01 {
        Some(6)
    } else {
        None
    }
}

#[cfg(target_os = "linux")]
fn linux_link_speed(controller: u64, file: &str) -> Value {
    match linux_sysfs_trim(&format!("/sys/class/nvme/nvme{}/device/{}", controller, file)) {
        Some(v) => match linux_pcie_gen_code(&v) {
            Some(code) => json!(code),
            None => Value::Null,
        },
        None => Value::Null,
    }
}

#[cfg(target_os = "linux")]
fn linux_link_width(controller: u64, file: &str) -> Value {
    match linux_sysfs_trim(&format!("/sys/class/nvme/nvme{}/device/{}", controller, file)) {
        Some(v) => {
            let trimmed = v.trim().trim_start_matches(|c: char| c == 'x' || c == 'X');
            match trimmed.parse::<u64>() {
                Ok(n) => json!(n),
                Err(_) => Value::Null,
            }
        }
        None => Value::Null,
    }
}

/// What lsblk says about a disk's parts.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
#[derive(Default)]
struct LinuxParts {
    boot: bool,
    system: bool,
    mounts: Vec<String>,
    encrypted: Vec<Value>,
    /// Kinds of pool a part belongs to. What is mounted from them does not show here.
    pools: Vec<&'static str>,
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn linux_walk_node(node: &Value, parts: &mut LinuxParts) {
    let text = |key: &str| node.get(key).and_then(Value::as_str).unwrap_or_default();
    let list = |key: &str| node.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
    for mount in list("mountpoints").iter().filter_map(Value::as_str) {
        parts.boot |= mount == "/";
        // The firmware starts the system from the EFI partition, which can be on another disk.
        parts.system |= matches!(mount, "/" | "/boot" | "/boot/efi" | "/efi");
        if !parts.mounts.iter().any(|known| known == mount) {
            parts.mounts.push(mount.to_string());
        }
    }
    let kind = match text("fstype") {
        "crypto_LUKS" => format!("LUKS{}", text("fsver")),
        "BitLocker" => "BitLocker".to_string(),
        _ => String::new(),
    };
    let pool = match text("fstype") { "zfs_member" => "ZFS", "linux_raid_member" => "RAID", "btrfs" if list("mountpoints").iter().all(Value::is_null) => "Btrfs", _ => "" };
    if !pool.is_empty() && !parts.pools.contains(&pool) {
        parts.pools.push(pool);
    }
    let children = list("children");
    if !kind.is_empty() {
        // The kernel puts an opened volume below its partition.
        let open = children.iter().any(|child| child.get("type").and_then(Value::as_str) == Some("crypt"));
        // A disk or partition has a name from the kernel. The others were named by a person.
        let volume = if matches!(text("type"), "" | "disk" | "part") { text("name") } else { "A mapped volume" };
        parts.encrypted.push(json!({"volume": volume, "kind": kind, "open": open}));
    }
    for child in &children {
        linux_walk_node(child, parts);
    }
}

/// A mount point as it may be shown and saved. The systems put a person's account name into these paths.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn linux_shown_mount(path: &str) -> String {
    // Accounts of a company network add a folder of their own here, so nothing below is shown.
    for front in ["/home/", "/var/home/"] {
        if path.starts_with(front) {
            return format!("{front}…");
        }
    }
    for (front, alone) in [("/run/media/", true), ("/var/run/media/", true), ("/media/", false)] {
        match path.strip_prefix(front).map(|rest| rest.split_once('/')) {
            Some(Some((_, below))) => return format!("{front}…/{below}"),
            // "/media/usb" is a plain mount point, "/run/media/name" is not.
            Some(None) if alone => return format!("{front}…"),
            _ => {}
        }
    }
    path.to_string()
}

/// The bus as Windows writes it, so that both systems show the same word.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn linux_bus(transport: &str) -> String {
    match transport {
        "nvme" => "NVMe".into(),
        "mmc" => "MMC".into(),
        "virtio" => "Virtual".into(),
        other => other.to_ascii_uppercase(),
    }
}

#[cfg(target_os = "linux")]
fn run_fixed_inventory_raw() -> Result<Value, String> {
    #[cfg(test)]
    if let Some(list) = drive_routes::tape::list() {
        return Ok(serde_json::from_str(&list).expect("a list"));
    }
    let output = Command::new("/usr/bin/lsblk")
        .args([
            "--json",
            "--bytes",
            "--output",
            "NAME,TYPE,MODEL,REV,SIZE,TRAN,SERIAL,FSTYPE,FSVER,MOUNTPOINTS",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .map_err(|_| "Failed to run lsblk.".to_string())?;
    if !output.status.success() {
        return Err("lsblk failed.".to_string());
    }
    let parsed: Value =
        serde_json::from_slice(&output.stdout).map_err(|_| "Invalid lsblk output.".to_string())?;
    let rows: Vec<Value> = match &parsed {
        Value::Object(_) => parsed
            .get("blockdevices")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default(),
        Value::Array(array) => array.clone(),
        _ => Vec::new(),
    };
    let mut disks: Vec<Value> = Vec::new();
    for (row_index, row) in rows.iter().enumerate() {
        if row.get("type").and_then(|v| v.as_str()) != Some("disk") {
            continue;
        }
        let name = row
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        // Compressed memory is listed as a disk too.
        if name.starts_with("zram") {
            continue;
        }
        let controller = linux_parse_nvme_controller(&name);
        let mut parts = LinuxParts::default();
        linux_walk_node(row, &mut parts);
        // Two parts of one drive, and some USB adapters, share a serial number. The kernel's own name for a disk differs.
        let unique = ["wwid", "device/wwid"].iter().find_map(|file| linux_sysfs_trim(&format!("/sys/block/{name}/{file}")));
        let disk_number: u64 = match linux_nvme_disk_number(&name) {
            Some(number) => number,
            None => 1000000u64 + row_index as u64,
        };
        let serial_raw = row
            .get("serial")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let size_bytes: i64 = match row.get("size") {
            Some(Value::Number(number)) => number
                .as_i64()
                .or_else(|| number.as_u64().map(|v| v as i64))
                .unwrap_or(0),
            _ => 0,
        };
        let (pci_controller, current_link_speed, max_link_speed, current_link_width, max_link_width): (Value, Value, Value, Value, Value) =
            match controller {
                Some(c) => (
                    linux_pci_controller(c),
                    linux_link_speed(c, "current_link_speed"),
                    linux_link_speed(c, "max_link_speed"),
                    linux_link_width(c, "current_link_width"),
                    linux_link_width(c, "max_link_width"),
                ),
                None => (Value::Null, Value::Null, Value::Null, Value::Null, Value::Null),
            };
        let bus = if controller.is_some() {
            "NVMe".to_string()
        } else {
            linux_bus(row.get("tran").and_then(|v| v.as_str()).unwrap_or(""))
        };
        disks.push(json!({
            "diskNumber": disk_number,
            "model": row.get("model").and_then(|v| v.as_str()).unwrap_or("").trim().to_string(),
            "firmware": row.get("rev").and_then(|v| v.as_str()).unwrap_or("").trim().to_string(),
            "sizeBytes": size_bytes,
            "driveLetters": [],
            "mountPoints": parts.mounts.iter().map(|mount| linux_shown_mount(mount)).collect::<Vec<_>>(),
            "boot": parts.boot,
            "system": parts.system,
            "health": "Not checked",
            "bus": bus,
            "pciController": pci_controller,
            "currentLinkSpeed": current_link_speed,
            "maxLinkSpeed": max_link_speed,
            "currentLinkWidth": current_link_width,
            "maxLinkWidth": max_link_width,
            "serialReported": !serial_raw.is_empty(),
            "privateSerial": serial_raw.clone(),
            "privateId": match unique { Some(unique) => format!("{unique} {serial_raw}"), None => serial_raw },
            "linuxDevice": name,
            "encryptedVolumes": parts.encrypted,
            "pools": parts.pools
        }));
    }
    let date_output = Command::new("/usr/bin/date")
        .args(["-u", "+%Y-%m-%dT%H:%M:%SZ"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .map_err(|_| "Failed to obtain timestamp.".to_string())?;
    if !date_output.status.success() {
        return Err("Failed to obtain timestamp.".to_string());
    }
    let observed_at = String::from_utf8_lossy(&date_output.stdout).trim().to_string();
    if observed_at.is_empty() {
        return Err("Invalid timestamp.".to_string());
    }
    Ok(json!({
        "disks": disks,
        "enumeratedCount": disks.len(),
        "observedAt": observed_at,
        "platform": "Linux"
    }))
}


#[cfg(all(not(windows), not(target_os = "linux")))]
fn run_fixed_inventory_raw() -> Result<Value, String> {
    Err("Live inventory is only available on Windows or Linux.".to_string())
}

#[cfg(not(windows))]
fn run_fixed_identity_raw() -> Result<Value, String> {
    run_fixed_inventory_raw()
}

fn row_str(row: &Value, key: &str) -> Option<String> {
    row.get(key).and_then(Value::as_str).map(|s| s.to_string())
}
fn row_letters(row: &Value) -> Vec<String> {
    row.get("driveLetters")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect())
        .unwrap_or_default()
}
fn valid_pci(value: &str) -> Option<(u16, u16)> {
    let b = value.as_bytes();
    if b.len() != 9 || b[4] != b':' {
        return None;
    }
    let hex = |part: &str| {
        let ok = part.len() == 4 && part.bytes().all(|c| c.is_ascii_hexdigit());
        ok.then(|| u16::from_str_radix(part, 16).ok()).flatten()
    };
    Some((hex(&value[..4])?, hex(&value[5..])?))
}
fn make_token(generation: u64, sequence: u64) -> String {
    format!("nvme-{generation}-{sequence}")
}

fn candidate_identity(
    row: &Value,
    private_counts: &HashMap<String, usize>,
    disk_number_counts: &HashMap<u64, usize>,
) -> Option<CachedIdentity> {
    let bus = row_str(row, "bus")?;
    let nvme = bus == "NVMe";
    if !nvme && !["SATA", "ATA", "USB"].contains(&bus.as_str()) {
        return None;
    }
    let disk_number = row.get("diskNumber")?.as_u64()?;
    if disk_number_counts.get(&disk_number).copied() != Some(1) {
        return None;
    }
    let size_bytes = row.get("sizeBytes")?.as_i64()?;
    if size_bytes <= 0 {
        return None;
    }
    let model = row_str(row, "model")?.trim().to_string();
    let firmware = row_str(row, "firmware")?.trim().to_string();
    // Only NVMe drives have a PCI ID, and some USB adapters report no firmware.
    let pci_controller = if nvme { row_str(row, "pciController")? } else { String::new() };
    let private_id = row_str(row, "privateId")?;
    if model.is_empty() || (nvme && firmware.is_empty()) || private_id.trim().is_empty() {
        return None;
    }
    if private_counts.get(&private_id).copied() != Some(1) {
        return None;
    }
    if nvme {
        valid_pci(&pci_controller)?;
    }
    Some(CachedIdentity {
        disk_number,
        model,
        firmware,
        pci_controller,
        bus,
        size_bytes,
        drive_letters: row_letters(row),
        private_id,
        private_serial: row_str(row, "privateSerial").unwrap_or_default(),
        inner: None,
        adapter: None,
        seal: None,
    })
}

fn prepare_inventory(mut inventory: Value, generation: u64) -> (Value, HashMap<String, CachedIdentity>) {
    let mut private_counts: HashMap<String, usize> = HashMap::new();
    let mut disk_number_counts: HashMap<u64, usize> = HashMap::new();
    if let Some(disks) = inventory.get("disks").and_then(Value::as_array) {
        for row in disks {
            if let Some(id) = row_str(row, "privateId") {
                if !id.trim().is_empty() {
                    *private_counts.entry(id).or_insert(0) += 1;
                }
            }
            if let Some(n) = row.get("diskNumber").and_then(Value::as_u64) {
                *disk_number_counts.entry(n).or_insert(0) += 1;
            }
        }
    }
    let mut issued: HashMap<String, CachedIdentity> = HashMap::new();
    let mut sequence: u64 = 1;
    if let Some(disks) = inventory.get_mut("disks").and_then(Value::as_array_mut) {
        for row in disks.iter_mut() {
            let candidate = candidate_identity(row, &private_counts, &disk_number_counts);
            if let Some(obj) = row.as_object_mut() {
                obj.remove("privateId");
                obj.remove("privateSerial");
            }
            if let Some(identity) = candidate {
                // Only an NVMe drive gets a controller token. The others can only be read by a VLO tool.
                let (field, token) = if identity.bus == "NVMe" {
                    ("controllerToken", make_token(generation, sequence))
                } else {
                    ("runToken", format!("disk-{generation}-{sequence}"))
                };
                sequence += 1;
                if let Some(obj) = row.as_object_mut() {
                    obj.insert(field.to_string(), Value::String(token.clone()));
                }
                issued.insert(token, identity);
            }
        }
    }
    (inventory, issued)
}

/// Adds what the drive itself says to each NVMe row: its own name, its health log, and the driver and route that gave
/// them. A drive that does not answer keeps its row, with the reason.
#[cfg(windows)]
fn add_drive_facts(inventory: &mut Value, issued: &mut HashMap<String, CachedIdentity>) {
    let Some(disks) = inventory.get_mut("disks").and_then(Value::as_array_mut) else {
        return;
    };
    for row in disks {
        let usb = row["bus"] == "USB";
        let Some(mut drive) = row.get("diskNumber").and_then(Value::as_u64).and_then(|number| open_routed(number).ok()) else {
            continue;
        };
        describe_driver(row, &drive.driver);
        if let Some(identity) = ["controllerToken", "runToken"].into_iter().find_map(|key| row_str(row, key)).and_then(|token| issued.get_mut(&token)) {
            identity.adapter = drive_routes::bridge::maker(&drive.driver);
        }
        describe_cable(row, drive.cable());
        describe_filters(row, drive.filters());
        if on_sata(row, &drive.driver) {
            describe_ata(row, drive.ata(drive_routes::frames::AtaRead::SmartData));
        }
        if row.get("controllerToken").is_none() && !usb {
            continue;
        }
        if usb && drive_routes::bridge::chip(&drive.driver).is_none() {
            continue;
        }
        let mut route = drive.found().map(|found| (found.route, found.controller.clone())).map_err(|refusal| refusal.to_string());
        let health = drive.read(drive_routes::Command::Log { id: 2, length: 512 });
        if let Err(silent @ drive_routes::Refusal::AdapterSilent) = &health {
            route = Err(silent.to_string());
        }
        let found = route.as_ref().map(|(route, page)| (*route, page.as_slice())).map_err(String::as_str);
        describe_row(row, &drive.driver, found, health.as_ref().ok().map(|(route, _)| *route));
        if usb {
            describe_bridge(row, &drive.driver, found, drive.bridge_version(), String::new(), issued);
        }
        if let Some((_, reply)) = health.ok().filter(|(_, reply)| drive_routes::pages::is_health(&reply.data)) {
            let decoded = ssid_service::dispatch_value(json!({"op": "nvme_logs", "smart": reply.data}));
            if decoded["smart"]["ok"] == true {
                row["smart"] = decoded["smart"].clone();
            }
        }
    }
}

/// The SMART values of a SATA drive. The standard fixes the table and leaves the meaning of its rows to the makers.
#[cfg_attr(all(not(windows), not(target_os = "linux")), allow(dead_code))]
fn ata_values(sector: &[u8]) -> Option<Value> {
    use drive_routes::ata;
    let rows = ata::attributes(sector)?;
    let table: Vec<Value> = rows.iter().map(|row| json!({"id": row.id, "name": ata::name(row.id), "value": row.value, "worst": row.worst, "raw": row.raw})).collect();
    Some(json!({"temperatureC": ata::temperature(&rows), "powerOnHours": ata::hours(&rows), "powerCycles": ata::count(&rows, 12), "remapped": ata::count(&rows, 5), "attributes": table}))
}

/// The answer to the SMART question in the drive's row: its values, or why there are none.
#[cfg_attr(all(not(windows), not(target_os = "linux")), allow(dead_code))]
fn describe_ata(row: &mut Value, answer: Result<(drive_routes::Route, Vec<u8>), drive_routes::Refusal>) {
    match answer {
        Ok((route, sector)) => {
            row["ata"] = ata_values(&sector).unwrap_or(Value::Null);
            row["driver"]["route"] = json!(route.name());
            row["driver"]["experimental"] = json!(!route.proven());
        }
        Err(refusal) => row["driver"]["reason"] = json!(refusal.to_string()),
    }
}

/// Whether a drive sits on a SATA port of its own. A drive behind a USB adapter is asked nothing here.
#[cfg_attr(all(not(windows), not(target_os = "linux")), allow(dead_code))]
fn on_sata(row: &Value, driver: &drive_routes::Driver) -> bool {
    matches!(row["bus"].as_str(), Some("SATA" | "ATA")) && driver.usb.is_none()
}

/// The driver behind each drive, and what a drive in a USB adapter says about itself. An NVMe drive's own pages are
/// read when it is checked.
#[cfg(target_os = "linux")]
fn add_drive_facts(inventory: &mut Value, issued: &mut HashMap<String, CachedIdentity>) {
    use drive_routes::{Command, Drive};
    for row in inventory.get_mut("disks").and_then(Value::as_array_mut).into_iter().flatten() {
        let Some(drive) = row_str(row, "linuxDevice").and_then(|name| Drive::open(&format!("/dev/{name}")).ok()) else { continue };
        describe_driver(row, &drive.driver);
        if let Some(identity) = ["controllerToken", "runToken"].into_iter().find_map(|key| row_str(row, key)).and_then(|token| issued.get_mut(&token)) {
            identity.adapter = drive_routes::bridge::maker(&drive.driver);
        }
        describe_cable(row, drive.cable());
        describe_filters(row, drive.filters());
        if row["bus"] == "NVMe" {
            let found = drive.found().map(|found| (found.route, found.controller)).map_err(|refusal| refusal.to_string());
            describe_row(row, &drive.driver, found.as_ref().map(|(route, page)| (*route, page.as_slice())).map_err(String::as_str), None);
            if let Ok((_, reply)) = drive.read(Command::Log { id: 2, length: 512 }) {
                linux_health(row, reply.data);
            }
        } else if on_sata(row, &drive.driver) {
            describe_ata(row, drive.ata(drive_routes::frames::AtaRead::SmartData));
        } else if drive_routes::bridge::chip(&drive.driver).is_some() {
            let mut route = drive.found().map(|found| (found.route, found.controller)).map_err(|refusal| refusal.to_string());
            let health = drive.read(Command::Log { id: 2, length: 512 });
            if let Err(silent @ drive_routes::Refusal::AdapterSilent) = &health {
                route = Err(silent.to_string());
            }
            let found = route.as_ref().map(|(route, page)| (*route, page.as_slice())).map_err(String::as_str);
            describe_row(row, &drive.driver, found, None);
            let device = row_str(row, "linuxDevice").unwrap_or_default();
            describe_bridge(row, &drive.driver, found, drive.bridge_version(), device, issued);
            if let Ok((_, reply)) = health {
                linux_health(row, reply.data);
            }
        }
    }
}

/// Linux has no health word of its own for a drive, so it comes from the drive's health page.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn linux_health(row: &mut Value, page: Vec<u8>) {
    // An adapter can say that all went well and hand over nothing.
    if !drive_routes::pages::is_health(&page) {
        return;
    }
    let decoded = ssid_service::dispatch_value(json!({"op": "nvme_logs", "smart": page}));
    if decoded["smart"]["ok"] == true {
        row["health"] = json!(if decoded["smart"]["criticalWarning"] == 0 { "No critical warnings" } else { "Critical warning" });
        row["smart"] = decoded["smart"].clone();
    }
}

/// The drivers that serve this very drive, from its own place in the device tree.
#[cfg_attr(all(not(windows), not(target_os = "linux")), allow(dead_code))]
fn describe_driver(row: &mut Value, driver: &drive_routes::Driver) {
    row["driver"] = json!({"name": driver.plain_name(), "service": driver.service, "version": driver.version, "maker": driver.maker, "path": driver.path(), "short": driver.short_path(),
        "disk": {"service": driver.disk.service, "version": driver.disk.version, "maker": driver.disk.maker}, "route": Value::Null, "experimental": false, "reason": Value::Null});
}

/// The filter drivers and layers on a drive and on its volumes.
#[cfg_attr(all(not(windows), not(target_os = "linux")), allow(dead_code))]
fn describe_filters(row: &mut Value, filters: Option<drive_routes::stack::Filters>) {
    let Some(filters) = filters else { return };
    let list = |filters: &[drive_routes::stack::Filter]| filters.iter().map(|filter| json!({"service": filter.service, "description": filter.description, "maker": filter.maker, "version": filter.version, "builtIn": filter.built_in()})).collect::<Vec<_>>();
    row["filters"] = json!({"disk": list(&filters.disk), "volumes": list(&filters.volumes)});
}

/// The cable to an external drive. What the system does not tell stays empty, with the reason.
#[cfg_attr(all(not(windows), not(target_os = "linux")), allow(dead_code))]
fn describe_cable(row: &mut Value, cable: Option<drive_routes::cable::Cable>) {
    use drive_routes::cable::{generation, Cable};
    let Some(cable) = cable else { return };
    let system = if cfg!(windows) { "Windows" } else { "Linux" };
    let (kind, ends, several) = match &cable {
        Cable::Usb { .. } => ("USB", Value::Null, false),
        Cable::Thunderbolt { device, port, several, .. } => ("Thunderbolt", json!({"enclosure": device.map(generation), "port": port.map(generation)}), *several),
    };
    let reason = match cable.rate() {
        Some(_) => None,
        None if several => Some(format!("{system} does not say which of several Thunderbolt devices holds this drive.")),
        None => Some(format!("{system} does not tell the speed of this cable.")),
    };
    row["cable"] = json!({"kind": kind, "name": cable.name(), "laneMbps": cable.rate().map(|rate| rate.lane_mbps), "lanes": cable.rate().map(|rate| rate.lanes), "ends": ends, "reason": reason});
}

/// How much computer memory the drive asks for, from its own Identify page: at best, and at least.
#[cfg_attr(all(not(windows), not(target_os = "linux")), allow(dead_code))]
fn describe_host_memory(row: &mut Value, page: &[u8]) {
    if let (Ok(wanted), Ok(least)) = (read_u32_le(page, 272), read_u32_le(page, 276)) {
        row["hostMemory"] = json!({"wantedKiB": u64::from(wanted) * 4, "leastKiB": u64::from(least) * 4});
    }
}

/// Behind a RAID or VMD driver the PCI ID and link Windows lists are the controller's in front, never the drive's.
#[cfg_attr(not(windows), allow(dead_code))]
fn describe_row(row: &mut Value, driver: &drive_routes::Driver, found: Result<(drive_routes::Route, &[u8]), &str>, health: Option<drive_routes::Route>) {
    let own = found.as_ref().ok().map(|(_, page)| drive_routes::pages::model(page)).filter(|name| !name.is_empty());
    let listed = row_str(row, "model").unwrap_or_default();
    row["model"] = json!(own.unwrap_or_else(|| drive_routes::pages::plain_model(&listed, None).to_string()));
    let route = found.as_ref().ok().map(|(route, _)| *route).or(health);
    describe_driver(row, driver);
    row["driver"]["route"] = json!(route.map(drive_routes::Route::name));
    row["driver"]["experimental"] = json!(route.is_some_and(|route| !route.proven_through(driver)));
    row["driver"]["reason"] = json!(found.as_ref().err());
    if driver.hides_drive {
        row["behindController"] = row["pciController"].take();
        for key in ["currentLinkSpeed", "currentLinkWidth", "maxLinkSpeed", "maxLinkWidth"] {
            row[key] = Value::Null;
        }
        row["linkReason"] = json!(if driver.usb.is_some() { "The USB adapter hides the drive's own link." } else { "The storage driver hides the drive's own PCIe link." });
    }
    if driver.thunderbolt && driver.usb.is_none() {
        row["thunderbolt"] = json!(true);
    }
    if let Some((vendor, device)) = driver.board.filter(|_| !driver.hides_drive) {
        row["boardController"] = json!(format!("{vendor:04X}:{device:04X}"));
    }
    if let Ok((_, page)) = found {
        row["controllerVendor"] = json!(format!("{:04X}", u16::from_le_bytes([page[0], page[1]])));
        describe_host_memory(row, page);
    }
}

/// A drive in a USB adapter: its own firmware in place of the adapter's, and which chip the adapter has. When the chip
/// passes complete NVMe commands the drive can be checked like one in an M.2 slot, so its token becomes a controller token.
#[cfg_attr(all(not(windows), not(target_os = "linux")), allow(dead_code))]
fn describe_bridge(row: &mut Value, driver: &drive_routes::Driver, found: Result<(drive_routes::Route, &[u8]), &str>, version: Option<drive_routes::bridge::Version>, device: String, issued: &mut HashMap<String, CachedIdentity>) {
    use drive_routes::{bridge::{self, Version}, pages};
    let Some(chip) = bridge::chip(driver) else { return };
    let full = matches!(found, Ok((route, _)) if route.complete_bridge());
    let old = version.is_some_and(Version::too_old);
    row["usbBridge"] = json!({"maker": chip.maker(), "firmware": version.map(|version| version.to_string()), "completeCommands": full, "tooOld": old});
    // Firmware 9.x belongs to newer chips that use the same USB number.
    if row["driver"]["route"].is_string() && version.is_some_and(|version| version.0 != 1) {
        row["driver"]["experimental"] = json!(true);
    }
    let Ok((_, page)) = found else { return };
    row["firmware"] = json!(pages::firmware(page));
    if !full {
        return;
    }
    let Some(identity) = row_str(row, "runToken").and_then(|token| issued.get_mut(&token)) else { return };
    identity.inner = Some(InnerDrive::new(page, device));
    if let Some(token) = row.as_object_mut().and_then(|row| row.remove("runToken")) {
        row["controllerToken"] = token;
    }
}

fn live_inventory_internal() -> Result<Value, String> {
    let _guard = READ_LOCK.lock().map_err(|_| "Live inventory is unavailable.".to_string())?;
    #[cfg(windows)]
    let before = drive_routes::seals();
    let raw = run_fixed_inventory_raw()?;
    let generation = next_generation();
    #[cfg_attr(all(not(windows), not(target_os = "linux")), allow(unused_mut))]
    let (mut sanitized, mut issued) = prepare_inventory(raw, generation);
    #[cfg(windows)]
    {
        let after = drive_routes::seals();
        issued = issued.into_iter().map(|(token, identity)| (token, identity.sealed(&before, &after))).collect();
    }
    #[cfg(any(windows, target_os = "linux"))]
    add_drive_facts(&mut sanitized, &mut issued);
    if let Ok(mut cache) = token_cache().lock() {
        cache.clear();
        cache.extend(issued);
    }
    Ok(sanitized)
}

/// The same operation done by the helper that has root's rights. None without one, and always on Windows.
#[cfg_attr(not(target_os = "linux"), allow(unused_variables))]
fn with_rights(what: &str, token: &str) -> Option<Result<Value, String>> {
    #[cfg(target_os = "linux")]
    {
        let Ok(_guard) = READ_LOCK.lock() else { return Some(Err("Another read is stuck. Restart SSID.".to_string())) };
        linux_helper::ask(what, token)
    }
    #[cfg(not(target_os = "linux"))]
    None
}

/// The list for the window's page. A helper's answer also says which drive is behind each token, and that part stays here.
fn list_for_window() -> Result<Value, String> {
    match with_rights("list", "") {
        #[cfg(target_os = "linux")]
        Some(answer) => answer.map(list_of_helper),
        _ => live_inventory_internal(),
    }
}

#[cfg(target_os = "linux")]
fn list_of_helper(mut answer: Value) -> Value {
    press::name_drives(&answer["drives"]);
    answer["list"].take()
}

#[cfg(target_os = "linux")]
fn list_with_drives() -> Result<Value, String> {
    let list = live_inventory_internal()?;
    let drives: HashMap<String, String> = token_cache().lock().map(|cache| cache.iter().map(|(token, identity)| (token.clone(), identity.itself())).collect()).unwrap_or_default();
    Ok(json!({"list": list, "drives": drives}))
}

#[tauri::command]
async fn ssid_live_inventory() -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(list_for_window)
        .await
        .map_err(|_| if cfg!(windows) { "Windows live inventory task failed." } else { "Live inventory task failed." }.to_string())?
}

/// One health log for each listed NVMe drive, by token. A drive that is no longer the listed one, does not answer, or answers with
/// a page that cannot be a health log is left out, so its last good values stay.
fn health_logs(listed: &HashMap<String, CachedIdentity>, still_there: impl Fn(&CachedIdentity) -> bool, read: impl Fn(&CachedIdentity) -> Result<Vec<u8>, String>) -> serde_json::Map<String, Value> {
    let mut found = serde_json::Map::new();
    for (token, identity) in listed.iter().filter(|(_, identity)| identity.sees_controller()) {
        if !still_there(identity) {
            continue;
        }
        if let Some(log) = read(identity).ok().filter(|log| drive_routes::pages::is_health(log)) {
            let mut decoded = ssid_service::dispatch_value(json!({"op": "nvme_logs", "smart": log}));
            if decoded["smart"]["ok"] == true {
                found.insert(token.clone(), decoded["smart"].take());
            }
        }
    }
    found
}

const SANITIZE_REFUSALS: u8 = 3;

/// How far a Sanitize has come on every drive that has the command. The others are never asked, because each
/// refused log read adds an entry to a drive's error log. `known` holds how many refusals in a row each listed
/// drive has left before it is not asked again: none for a drive without the command.
fn sanitize_logs(listed: &HashMap<String, CachedIdentity>, known: &mut HashMap<String, u8>, has_command: impl Fn(&CachedIdentity) -> Option<bool>, read: impl Fn(&CachedIdentity) -> Result<Vec<u8>, String>) -> serde_json::Map<String, Value> {
    known.retain(|token, _| listed.contains_key(token));
    let mut found = serde_json::Map::new();
    for (token, identity) in listed.iter().filter(|(_, identity)| identity.sees_controller()) {
        if !known.contains_key(token) {
            let Some(answer) = has_command(identity) else { continue };
            known.insert(token.clone(), if answer { SANITIZE_REFUSALS } else { 0 });
        }
        let left = known.get_mut(token).filter(|left| **left > 0);
        if let Some(left) = left {
            let log = read(identity);
            *left = if log.is_ok() { SANITIZE_REFUSALS } else { *left - 1 };
            if let Ok(log) = log {
                let decoded = ssid_service::dispatch_value(json!({"op": "nvme_sanitize", "log": log}));
                if decoded["running"].is_boolean() {
                    found.insert(token.clone(), decoded);
                }
            }
        }
    }
    found
}

/// Whether the drive's own Identify page lists any kind of Sanitize. None when the page is not this drive's.
#[cfg(any(windows, target_os = "linux"))]
fn has_sanitize(identity: &CachedIdentity) -> Option<bool> {
    let (info, page) = read_identify_page(identity).ok()?;
    check_binding(&info, identity).ok()?;
    Some(page.get(328)? & 0x07 != 0)
}

/// Whether the disk number still belongs to the listed drive, by the names the system gives it. A drive in a USB adapter
/// is asked itself.
#[cfg(windows)]
fn still_listed(identity: &CachedIdentity) -> bool {
    if identity.inner.is_some() {
        return read_identify_page(identity).is_ok_and(|(info, _)| check_binding(&info, identity).is_ok());
    }
    open_routed(identity.disk_number).is_ok_and(|drive| drive.listed.model == identity.model && drive.listed.firmware == identity.firmware)
}
#[cfg(target_os = "linux")]
fn still_listed(identity: &CachedIdentity) -> bool {
    read_identify_page(identity).is_ok_and(|(info, _)| check_binding(&info, identity).is_ok())
}

/// The drives' health and any running Sanitize right now. It reads those two standard logs and nothing else.
fn health_now() -> Value {
    let listed = token_cache().lock().map(|cache| cache.clone()).unwrap_or_default();
    #[cfg(any(windows, target_os = "linux"))]
    let drives = health_logs(&listed, still_listed, |identity| drive_log(identity, 2, 512));
    #[cfg(not(any(windows, target_os = "linux")))]
    let drives = health_logs(&listed, |_| false, |_| Err(String::new()));
    #[cfg(any(windows, target_os = "linux"))]
    let sanitize = {
        static KNOWN: std::sync::OnceLock<Mutex<HashMap<String, u8>>> = std::sync::OnceLock::new();
        let present: HashMap<String, CachedIdentity> = listed.into_iter().filter(|(token, _)| drives.contains_key(token)).collect();
        KNOWN.get_or_init(Default::default).lock().map(|mut known| sanitize_logs(&present, &mut known, has_sanitize, |identity| drive_log(identity, 0x81, 512))).unwrap_or_default()
    };
    #[cfg(not(any(windows, target_os = "linux")))]
    let sanitize = serde_json::Map::new();
    json!({"status": "ok", "drives": drives, "sanitize": sanitize})
}

/// It waits for nobody: while the list or a drive is being read it answers "busy" and that reading is skipped.
#[tauri::command]
async fn ssid_health_now() -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let Ok(_guard) = READ_LOCK.try_lock() else {
            return json!({"status": "busy"});
        };
        #[cfg(target_os = "linux")]
        if let Some(answer) = linux_helper::ask("health", "") {
            return answer.unwrap_or_else(|_| json!({"status": "noAccess"}));
        }
        health_now()
    })
    .await
    .map_err(|_| "The drives' health could not be read.".to_string())
}

/// Answers ten seconds later. The chart's clock, because Windows slows a page's own timers while its window is minimized.
#[tauri::command]
async fn ssid_ten_seconds() {
    let _ = tauri::async_runtime::spawn_blocking(|| std::thread::sleep(std::time::Duration::from_secs(10))).await;
}

fn write_u32_le(buffer: &mut [u8], offset: usize, value: u32) {
    buffer[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}
fn read_u16_le(buffer: &[u8], offset: usize) -> Result<u16, String> {
    buffer
        .get(offset..offset + 2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .ok_or_else(|| "Identify page is truncated.".to_string())
}
fn read_u32_le(buffer: &[u8], offset: usize) -> Result<u32, String> {
    buffer
        .get(offset..offset + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .ok_or_else(|| "Identify page is truncated.".to_string())
}
fn read_ascii(buffer: &[u8], start: usize, end: usize) -> String {
    buffer
        .get(start..end)
        .map(|b| String::from_utf8_lossy(b).trim_end_matches('\0').trim().to_string())
        .unwrap_or_default()
}

fn parse_identify(page: &[u8]) -> Result<IdentifyInfo, String> {
    if page.len() != 4096 {
        return Err("Identify page must be exactly 4096 bytes.".to_string());
    }
    let version_raw = read_u32_le(page, 80)?;
    Ok(IdentifyInfo {
        vendor_id: read_u16_le(page, 0)?,
        model: read_ascii(page, 24, 64),
        serial: drive_routes::pages::serial(page),
        firmware: read_ascii(page, 64, 72),
        controller_id: read_u16_le(page, 78)?,
        version: format!("{}.{}.{}", version_raw >> 16, (version_raw >> 8) & 0xFF, version_raw & 0xFF),
        command_effects_log_supported: page[261] & 0x02 != 0,
        power_state_count: u32::from(page[263]) + 1,
        hmb_preferred_4kib: read_u32_le(page, 272)?,
        namespace_count: read_u32_le(page, 516)?,
        vendor_nonzero_byte_count: page[3072..4096].iter().filter(|b| **b != 0).count(),
        behind_controller: false,
    })
}

fn check_binding(info: &IdentifyInfo, identity: &CachedIdentity) -> Result<(), String> {
    if let Some(inner) = &identity.inner {
        let same = (info.vendor_id, info.model.trim(), info.serial.as_str(), info.firmware.trim()) == (inner.vendor, inner.model.as_str(), inner.serial.as_str(), inner.firmware.as_str());
        return if same { Ok(()) } else { Err("Another drive is in the USB adapter now. Refresh the drives.".to_string()) };
    }
    if info.model.trim() != drive_routes::pages::plain_model(&identity.model, Some(&info.model)) || info.firmware.trim() != identity.firmware.trim() {
        return Err("Controller identity does not match the selected disk.".to_string());
    }
    let (vendor, _) = valid_pci(&identity.pci_controller)
        .ok_or_else(|| "Selected disk has an invalid PCI identity.".to_string())?;
    if !info.behind_controller && info.vendor_id != vendor {
        return Err("Controller vendor does not match the selected disk.".to_string());
    }
    Ok(())
}

/// The number in a disk's name need not be the number of its controller. A controller with another serial number than the one
/// listed for the disk belongs to another drive. The system may write a serial number with other spaces and signs.
#[cfg(any(target_os = "linux", test))]
fn confirm_serial(info: &IdentifyInfo, identity: &CachedIdentity) -> Result<(), String> {
    let plain = |text: &str| text.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase();
    // The kernel's own name for the disk stands before the serial number.
    let listed: String = identity.private_id.split_whitespace().filter(|word| !["eui.", "nvme.", "uuid."].iter().any(|kind| word.starts_with(kind))).map(plain).collect();
    let said = plain(&info.serial);
    if listed.is_empty() || !said.is_empty() && listed.contains(&said) { Ok(()) } else { Err("The controller has another serial number than the listed drive, so nothing was sent.".to_string()) }
}

fn row_matches(row: &Value, identity: &CachedIdentity) -> bool {
    row.get("diskNumber").and_then(Value::as_u64) == Some(identity.disk_number)
        && row_str(row, "model").as_deref() == Some(identity.model.as_str())
        && row_str(row, "firmware").as_deref() == Some(identity.firmware.as_str())
        && row_str(row, "pciController").unwrap_or_default() == identity.pci_controller
        && row_str(row, "bus").as_deref() == Some(identity.bus.as_str())
        && row.get("sizeBytes").and_then(Value::as_i64) == Some(identity.size_bytes)
        && row_letters(row) == identity.drive_letters
        && row_str(row, "privateId").as_deref() == Some(identity.private_id.as_str())
        && identity.inner.as_ref().is_none_or(|inner| inner.device.is_empty() || row_str(row, "linuxDevice").as_deref() == Some(inner.device.as_str()))
}

fn validate_snapshot(disks: &[Value], identity: &CachedIdentity) -> Result<(), String> {
    let mut private_counts: HashMap<String, usize> = HashMap::new();
    let mut disk_number_counts: HashMap<u64, usize> = HashMap::new();
    for row in disks {
        if let Some(id) = row_str(row, "privateId") {
            if !id.trim().is_empty() {
                *private_counts.entry(id).or_insert(0) += 1;
            }
        }
        if let Some(n) = row.get("diskNumber").and_then(Value::as_u64) {
            *disk_number_counts.entry(n).or_insert(0) += 1;
        }
    }
    if private_counts.get(&identity.private_id).copied() != Some(1) {
        return Err("Selected controller no longer matches live inventory.".to_string());
    }
    if disk_number_counts.get(&identity.disk_number).copied() != Some(1) {
        return Err("Selected controller no longer matches live inventory.".to_string());
    }
    if disks.iter().filter(|row| row_matches(row, identity)).count() != 1 {
        return Err("Selected controller no longer matches live inventory.".to_string());
    }
    Ok(())
}

/// The seal of the disk is still the one from the list.
#[cfg_attr(not(windows), allow(dead_code))]
fn confirm_seal(then: &drive_routes::Seal, now: Option<drive_routes::Seal>) -> Result<(), String> {
    if now.as_ref() == Some(then) { Ok(()) } else { Err("Selected controller no longer matches live inventory.".to_string()) }
}

/// Asked before and after every read: the disk is still the drive that was listed.
fn revalidate_identity(identity: &CachedIdentity) -> Result<(), String> {
    #[cfg(windows)]
    if let Some(seal) = &identity.seal {
        return confirm_seal(seal, drive_routes::seal(seal.number));
    }
    let raw = run_fixed_identity_raw()?;
    let disks = raw
        .get("disks")
        .and_then(Value::as_array)
        .ok_or_else(|| "Live inventory revalidation failed.".to_string())?;
    validate_snapshot(disks, identity)
}

/// The drive behind a token whose controller SSID can ask. Every command SSID sends itself goes through this.
fn lookup_token(cache: &HashMap<String, CachedIdentity>, token: &str) -> Option<CachedIdentity> {
    cache.get(token).filter(|identity| identity.sees_controller()).cloned()
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn DeviceIoControl(
        h_device: *mut c_void,
        dw_io_control_code: u32,
        lp_in_buffer: *mut c_void,
        n_in_buffer_size: u32,
        lp_out_buffer: *mut c_void,
        n_out_buffer_size: u32,
        lp_bytes_returned: *mut u32,
        lp_overlapped: *mut c_void,
    ) -> i32;
}

/// Every request this file sends to a drive on Windows leaves here. An error is Windows' own number.
#[cfg(windows)]
fn device_control(file: &std::fs::File, code: u32, buffer: &mut [u8]) -> Result<usize, i32> {
    #[cfg(test)]
    if let Some(answer) = drive_routes::tape::control(code, &buffer.to_vec(), buffer) {
        return answer.map_err(|error| error as i32);
    }
    let mut returned: u32 = 0;
    // SAFETY: the buffer is valid for its length in both directions, and the call waits for the result.
    let status = unsafe {
        DeviceIoControl(
            file.as_raw_handle() as *mut c_void,
            code,
            buffer.as_mut_ptr() as *mut c_void,
            buffer.len() as u32,
            buffer.as_mut_ptr() as *mut c_void,
            buffer.len() as u32,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    if status == 0 { Err(std::io::Error::last_os_error().raw_os_error().unwrap_or(0)) } else { Ok(returned as usize) }
}

/// The disk itself. In a test with a made-up drive no disk is opened.
#[cfg(windows)]
fn disk_path(disk_number: u64) -> String {
    #[cfg(test)]
    if drive_routes::tape::running() {
        return "NUL".to_string();
    }
    format!(r"\\.\PhysicalDrive{disk_number}")
}

#[cfg(windows)]
fn open_routed(disk_number: u64) -> Result<drive_routes::Drive, String> {
    let number = u32::try_from(disk_number).map_err(|_| "Unable to open the selected physical drive.".to_string())?;
    drive_routes::Drive::open(number).map_err(|refusal| refusal.to_string())
}

#[cfg(windows)]
fn open_drive(identity: &CachedIdentity) -> Result<drive_routes::Drive, String> {
    open_routed(identity.disk_number)
}
/// A drive in a USB adapter. The others are read through their controller.
#[cfg(target_os = "linux")]
fn open_drive(identity: &CachedIdentity) -> Result<drive_routes::Drive, String> {
    let inner = identity.inner.as_ref().ok_or("Unable to open the selected drive.")?;
    drive_routes::Drive::open(&format!("/dev/{}", inner.device)).map_err(|refusal| refusal.to_string())
}

/// Reads that only a USB adapter with complete NVMe commands is asked for, in order. The last one's data comes back.
#[cfg(any(windows, target_os = "linux"))]
fn bridge_read(identity: &CachedIdentity, reads: &[drive_routes::bridge::Full]) -> Result<Vec<u8>, String> {
    #[cfg_attr(target_os = "linux", allow(unused_mut))]
    let mut drive = open_drive(identity)?;
    let mut data = Vec::new();
    for read in reads {
        data = drive.full(*read).map_err(|refusal| refusal.to_string())?.data;
    }
    Ok(data)
}

/// The drive's own Identify Controller page, over whichever route its storage driver allows.
#[cfg(any(windows, target_os = "linux"))]
fn routed_identify_page(identity: &CachedIdentity) -> Result<(IdentifyInfo, Vec<u8>), String> {
    #[cfg_attr(target_os = "linux", allow(unused_mut))]
    let mut drive = open_drive(identity)?;
    let page = drive.found().map_err(|refusal| refusal.to_string())?.controller.clone();
    let mut info = parse_identify(&page)?;
    info.behind_controller = drive.driver.hides_drive;
    Ok((info, page))
}
#[cfg(windows)]
fn read_identify_page(identity: &CachedIdentity) -> Result<(IdentifyInfo, Vec<u8>), String> {
    routed_identify_page(identity)
}

const LINUX_NVME_ACCESS: &str = "This account may not read the NVMe controller. Flash details and drive logs need administrator (root) access.";

/// One fixed read, which returns exactly `length` bytes.
#[cfg(target_os = "linux")]
fn linux_nvme_read(disk_number: u64, command: &str, options: &[String], length: usize) -> Result<Vec<u8>, String> {
    let data = linux_nvme_run(disk_number, command, options)?;
    if data.len() != length {
        return Err(format!("The drive returned {} bytes, expected {length}.", data.len()));
    }
    Ok(data)
}

/// The controller's node, or nothing when this account may not open it.
#[cfg(target_os = "linux")]
fn linux_controller(disk_number: u64) -> Result<(String, Option<std::fs::File>), String> {
    if disk_number >= 1000000 {
        return Err("Invalid NVMe controller number.".to_string());
    }
    let device = format!("/dev/nvme{}", disk_number % LINUX_PART);
    #[cfg(test)]
    let device = if drive_routes::tape::running() { "/dev/null".to_string() } else { device };
    #[cfg(test)]
    if drive_routes::tape::without_rights() {
        return Ok((device, None));
    }
    match std::fs::File::open(&device) {
        Ok(file) => Ok((device, Some(file))),
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => Ok((device, None)),
        Err(_) => Err("Failed to open NVMe controller.".to_string()),
    }
}

#[cfg(target_os = "linux")]
fn linux_nvme_run(disk_number: u64, command: &str, options: &[String]) -> Result<Vec<u8>, String> {
    linux_nvme_on(&linux_controller(disk_number)?, command, options)
}

/// One read of a controller that is open already, so several of them go to the same one.
#[cfg(target_os = "linux")]
fn linux_nvme_on((device, controller): &(String, Option<std::fs::File>), command: &str, options: &[String]) -> Result<Vec<u8>, String> {
    linux_nvme::check(command, options).map_err(linux_refusal)?;
    if let Some(controller) = controller {
        return linux_nvme::read(controller, command, options).map(|(_, data)| data).map_err(linux_refusal);
    }
    let output = linux_nvme_cli(device, command, &[options, &["--raw-binary".to_string()]].concat())?;
    Ok(if command == "security-recv" { linux_security_data(output) } else { output })
}

#[cfg(target_os = "linux")]
fn linux_refusal(refusal: linux_nvme::Refusal) -> String {
    use linux_nvme::Refusal;
    match refusal {
        Refusal::NoAccess => LINUX_NVME_ACCESS.to_string(),
        Refusal::Drive(kind, code) => format!("The drive refused this read (status {kind}/{code:02X}h)."),
        Refusal::NotARead => "The read request is invalid.".to_string(),
        Refusal::System => "NVMe controller read failed.".to_string(),
    }
}

/// The same read through nvme-cli and sudo, where sudo needs no password. It never prompts here.
#[cfg(target_os = "linux")]
fn linux_nvme_cli(device: &str, command: &str, options: &[String]) -> Result<Vec<u8>, String> {
    #[cfg(test)]
    if let Some(answer) = linux_nvme::cli_on_tape(command, options) {
        return answer.map_err(linux_refusal);
    }
    let output = Command::new("/usr/bin/sudo")
        .args(["-n", "/usr/sbin/nvme", command, device])
        .args(options)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|_| LINUX_NVME_ACCESS.to_string())?;
    if !output.status.success() {
        return Err(linux_nvme_error(&String::from_utf8_lossy(&output.stderr)));
    }
    Ok(output.stdout)
}

/// nvme-cli prints a success line ahead of the binary Security Receive data.
#[cfg(target_os = "linux")]
fn linux_security_data(mut output: Vec<u8>) -> Vec<u8> {
    if output.starts_with(b"NVME Security Receive Command Success") {
        if let Some(end) = output.iter().position(|byte| *byte == b'\n') {
            output.drain(..=end);
        }
    }
    output
}

#[cfg(target_os = "linux")]
fn linux_nvme_error(stderr: &str) -> String {
    let lines: Vec<&str> = stderr.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
    // sudo can warn about something else and start the tool all the same. Only these words mean that it did not.
    const NOT_STARTED: [&str; 9] = ["password is required", "terminal is required", "not allowed", "not in the sudoers", "may not run", "command not found", "new privileges", "effective uid", "setuid"];
    if lines.iter().any(|line| (line.starts_with("sudo:") || line.starts_with("Sorry, user")) && NOT_STARTED.iter().any(|words| line.contains(words))) {
        return LINUX_NVME_ACCESS.to_string();
    }
    let line = lines.iter().find(|line| !line.starts_with("sudo:")).or(lines.first()).copied().unwrap_or("");
    if line.contains("Permission denied") {
        return LINUX_NVME_ACCESS.to_string();
    }
    if line.is_empty() {
        return "NVMe controller read failed.".to_string();
    }
    format!("NVMe controller read failed ({}).", line.chars().take(120).collect::<String>())
}

#[cfg(target_os = "linux")]
fn read_identify_page(identity: &CachedIdentity) -> Result<(IdentifyInfo, Vec<u8>), String> {
    if identity.inner.is_some() {
        return routed_identify_page(identity);
    }
    let payload = linux_nvme_read(identity.disk_number, "id-ctrl", &[], 4096)?;
    let info = parse_identify(&payload)?;
    Ok((info, payload))
}


#[cfg(all(not(windows), not(target_os = "linux")))]
fn read_identify_page(_identity: &CachedIdentity) -> Result<(IdentifyInfo, Vec<u8>), String> {
    Err("NVMe controller reads are only available on Windows or Linux.".to_string())
}

fn read_and_revalidate(identity: &CachedIdentity) -> Result<(IdentifyInfo, Vec<u8>), String> {
    revalidate_identity(identity)?;
    let (info, payload) = read_identify_page(identity)?;
    check_binding(&info, identity)?;
    revalidate_identity(identity)?;
    Ok((info, payload))
}

#[cfg(windows)]
const IOCTL_SCSI_PASS_THROUGH: u32 = 0x4D004;
#[cfg(any(windows, target_os = "linux"))]
fn be_u16(b: &[u8], o: usize) -> Result<u16, String> {
    b.get(o..o + 2).ok_or_else(|| "TCG discovery response is truncated.".to_string()).map(|s| u16::from_be_bytes([s[0], s[1]]))
}
#[cfg(any(windows, target_os = "linux"))]
fn be_u32(b: &[u8], o: usize) -> Result<u32, String> {
    b.get(o..o + 4).ok_or_else(|| "TCG discovery response is truncated.".to_string()).map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}
#[cfg(any(windows, target_os = "linux"))]
fn parse_security_protocol_list(data: &[u8]) -> Result<Vec<u8>, String> {
    if data.len() < 8 { return Err("Security Protocol List response is truncated.".to_string()); }
    let reported = be_u16(data, 6)? as usize;
    let end = 8usize.checked_add(reported).ok_or_else(|| "Security Protocol List length is invalid.".to_string())?;
    if end > data.len() { return Err("Security Protocol List length exceeds the returned buffer.".to_string()); }
    Ok(data[8..end].to_vec())
}
#[cfg(any(windows, target_os = "linux"))]
#[derive(Clone, Debug, Default)]
struct TcgDiscovery { classes: Vec<String>, locking_supported: Option<bool>, locking_enabled: Option<bool>, locked: Option<bool>, media_encryption: Option<bool> }
#[cfg(any(windows, target_os = "linux"))]
fn parse_tcg_discovery(data: &[u8]) -> Result<TcgDiscovery, String> {
    if data.len() < 48 { return Err("TCG Discovery response is truncated.".to_string()); }
    let reported = be_u32(data, 0)? as usize;
    let total = reported.checked_add(4).ok_or_else(|| "TCG Discovery length is invalid.".to_string())?;
    if total > data.len() { return Err("TCG Discovery length exceeds the returned buffer.".to_string()); }
    let mut out = TcgDiscovery::default();
    let mut offset = 48usize;
    while offset < total {
        if offset + 4 > total { return Err("TCG feature header exceeds the reported length.".to_string()); }
        let code = be_u16(data, offset)?;
        let _version = data[offset + 2];
        let len = data[offset + 3] as usize;
        let payload_start = offset + 4;
        if payload_start.checked_add(len).ok_or_else(|| "TCG feature length is invalid.".to_string())? > total { return Err("TCG feature payload exceeds the reported length.".to_string()); }
        let payload = &data[payload_start..payload_start + len];
        match code {
            0x0302 => out.classes.push("Pyrite SSC 1.0".to_string()),
            0x0303 => out.classes.push("Pyrite SSC 2.0".to_string()),
            0x0200 => out.classes.push("Opal 1.0".to_string()),
            0x0203 => out.classes.push("Opal 2.0".to_string()),
            0x0002 => {
                let first = payload.first().ok_or_else(|| "TCG feature 0002 payload is missing.".to_string())?;
                out.locking_supported = Some(first & 0x01 != 0);
                out.locking_enabled = Some(first & 0x02 != 0);
                out.locked = Some(first & 0x04 != 0);
                out.media_encryption = Some(first & 0x08 != 0);
            }
            _ => {}
        }
        offset = payload_start + len;
    }
    Ok(out)
}
#[cfg_attr(not(windows), allow(dead_code))]
fn security_in_cdb(protocol: u8, spsp: u16, length: u16) -> [u8; 16] {
    let mut cdb = [0u8; 16];
    cdb[0] = 0xA2; cdb[1] = protocol; cdb[2..4].copy_from_slice(&spsp.to_be_bytes()); cdb[6..10].copy_from_slice(&(length as u32).to_be_bytes()); cdb
}
/// One buffered SCSI pass-through request: header, 32 sense bytes, then the data.
#[cfg_attr(not(windows), allow(dead_code))]
fn spti_request(cdb: &[u8], send: Option<&[u8]>, length: usize) -> (Vec<u8>, usize) {
    let spt_size: usize = 56;
    let data_off = (spt_size + 32 + 7) & !7;
    let mut buf = vec![0u8; data_off + length];
    buf[0..2].copy_from_slice(&(spt_size as u16).to_le_bytes());
    buf[6] = 12;
    buf[7] = 32;
    buf[8] = u8::from(send.is_none());
    buf[12..16].copy_from_slice(&(length as u32).to_le_bytes());
    buf[16..20].copy_from_slice(&10u32.to_le_bytes());
    buf[24..32].copy_from_slice(&(data_off as u64).to_le_bytes());
    buf[32..36].copy_from_slice(&(spt_size as u32).to_le_bytes());
    buf[36..48].copy_from_slice(&cdb[..12]);
    if let Some(data) = send {
        buf[data_off..data_off + length].copy_from_slice(&data[..length]);
    }
    (buf, data_off)
}
/// The last look at a security request before Windows sends it. Only two standard questions and the steps of the two
/// Phison page reads get through. Every word is written out here again, apart from where the request is built, so that a change
/// in one place alone is refused. The same opcode with other words could be something else than a read.
#[cfg_attr(not(windows), allow(dead_code))]
fn known_security_request(buf: &[u8], data_off: usize) -> bool {
    let (Some(cdb), Some(data)) = (buf.get(36..48), buf.get(data_off..)) else { return false };
    let length = u32::from_be_bytes([cdb[6], cdb[7], cdb[8], cdb[9]]) as usize;
    if buf[6] != 12 || data.len() != length || read_u32_le(buf, 12) != Ok(length as u32) || [cdb[4], cdb[5], cdb[10], cdb[11]] != [0; 4] {
        return false;
    }
    let words: Vec<u32> = data.chunks_exact(4).map(|word| u32::from_le_bytes([word[0], word[1], word[2], word[3]])).collect();
    match (buf[8], cdb[0], cdb[1], u16::from_be_bytes([cdb[2], cdb[3]]), length) {
        (1, 0xA2, 0x00, 0x0000, 512) | (1, 0xA2, 0x01, 0x0001, 2048) | (1, 0xA2, 0xFE, 0x00C2, 4096) | (1, 0xA2, 0xFE, 0x00C3, 16) => true,
        (0, 0xB5, 0xFE, 0x00C0, 64) => [
            [0xD0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xFAEF_FE6F, 0, 0xD291_0000],
            [0xD2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x400, 0, 0x80, 0, 0, 0x0972_0000],
            [0xD2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x400, 0, 0x2FF, 0xC4, 0, 0xC9D5_0000],
        ].iter().any(|known| words == known),
        (0, 0xB5, 0xFE, 0x00C1, 512) => data.iter().all(|byte| *byte == 0),
        _ => false,
    }
}
#[cfg(windows)]
fn open_drive_for_pass_through(disk_number: u64) -> Result<std::fs::File, String> {
    std::fs::OpenOptions::new().read(true).access_mode(0xC000_0000).share_mode(3).open(disk_path(disk_number)).map_err(|e| if e.kind() == std::io::ErrorKind::PermissionDenied { "administrator-required".to_string() } else { "Unable to open the selected physical drive.".to_string() })
}
#[cfg(windows)]
fn spti_transfer(file: &std::fs::File, cdb: &[u8], send: Option<&[u8]>, length: usize, what: &str) -> Result<Vec<u8>, String> {
    let (mut buf, data_off) = spti_request(cdb, send, length);
    if !known_security_request(&buf, data_off) { return Err(format!("{what} request is none of SSID's reads.")); }
    let returned = device_control(file, IOCTL_SCSI_PASS_THROUGH, &mut buf).map_err(|code| if code == 5 || code == 1314 { "administrator-required".to_string() } else { format!("{what} request failed.") })?;
    if buf[2] != 0 { return Err(format!("SCSI status error during {what} request.")); }
    if send.is_some() { return Ok(Vec::new()); }
    let reported_transfer = read_u32_le(&buf, 12)? as usize;
    let n = reported_transfer.min(returned.saturating_sub(data_off)).min(length);
    Ok(buf[data_off..data_off + n].to_vec())
}
#[cfg(windows)]
fn spti_security_in(disk_number: u64, cdb: &[u8; 16], length: usize) -> Result<Vec<u8>, String> {
    spti_transfer(&open_drive_for_pass_through(disk_number)?, cdb, None, length, "Security IN")
}

#[cfg(windows)]
fn security_receive(disk_number: u64, protocol: u8, spsp: u16, length: u16) -> Result<Vec<u8>, String> {
    spti_security_in(disk_number, &security_in_cdb(protocol, spsp, length), usize::from(length))
}
/// nvme-cli arguments for the two Security Receive reads: the supported protocol list and TCG Level 0 Discovery.
#[cfg(target_os = "linux")]
fn linux_security_options(protocol: u8, spsp: u16, length: u16) -> Result<Vec<String>, String> {
    if !matches!((protocol, spsp, length), (0x00, 0x0000, 512) | (0x01, 0x0001, 2048)) {
        return Err("Security Receive request is invalid.".to_string());
    }
    Ok(vec![
        "--namespace-id=0".to_string(),
        format!("--secp={protocol}"),
        format!("--spsp={spsp}"),
        format!("--size={length}"),
        format!("--al={length}"),
        "--timeout=10000".to_string(),
    ])
}
#[cfg(target_os = "linux")]
fn security_receive(disk_number: u64, protocol: u8, spsp: u16, length: u16) -> Result<Vec<u8>, String> {
    linux_nvme_read(disk_number, "security-recv", &linux_security_options(protocol, spsp, length)?, usize::from(length))
}
#[cfg(any(windows, target_os = "linux"))]
fn security_read(identity: &CachedIdentity, protocol: u8, spsp: u16, length: u16) -> Result<Vec<u8>, String> {
    if identity.inner.is_some() {
        return bridge_read(identity, &[drive_routes::bridge::Full::SecurityReceive { protocol, spsp, length }]);
    }
    security_receive(identity.disk_number, protocol, spsp, length)
}
#[cfg(any(windows, target_os = "linux"))]
fn unknown_hardware_encryption(reason: &str) -> Value { json!({"status": "unknown", "reason": reason, "classes": [], "lockingSupported": Value::Null, "lockingEnabled": Value::Null, "locked": Value::Null, "mediaEncryption": Value::Null}) }
#[cfg(any(windows, target_os = "linux"))]
fn read_hardware_encryption(identity: &CachedIdentity, identify: &[u8]) -> Value {
    // Linux and USB adapters pass the command straight to the drive, so ask only a drive that offers it (OACS bit 0).
    if (cfg!(target_os = "linux") || identity.inner.is_some()) && identify.get(256).map_or(true, |oacs| oacs & 0x01 == 0) {
        return unknown_hardware_encryption("The drive does not support Security Receive.");
    }
    if let Err(e) = revalidate_identity(identity) { return unknown_hardware_encryption(&e); }
    let result = (|| -> Result<TcgDiscovery, String> {
        let list = security_read(identity, 0, 0, 512)?;
        let protocols = parse_security_protocol_list(&list)?;
        if !protocols.iter().any(|p| *p == 1) { return Err("The drive does not list the TCG protocol.".to_string()); }
        let data = security_read(identity, 1, 1, 2048)?;
        parse_tcg_discovery(&data)
    })();
    let discovery = match result { Ok(d) => d, Err(ref e) if e == "administrator-required" => { let _ = revalidate_identity(identity); return unknown_hardware_encryption("administrator-required"); } Err(e) => { let _ = revalidate_identity(identity); return unknown_hardware_encryption(&e); } };
    if let Err(e) = revalidate_identity(identity) { return unknown_hardware_encryption(&e); }
    json!({"status": if discovery.classes.is_empty() { "unknown" } else { "detected" }, "reason": Value::Null, "classes": discovery.classes, "lockingSupported": discovery.locking_supported, "lockingEnabled": discovery.locking_enabled, "locked": discovery.locked, "mediaEncryption": discovery.media_encryption})
}

fn smi_read_request(sub_function: u32, payload_len: usize) -> Option<Vec<u8>> {
    if !matches!((sub_function, payload_len), (0x40, 2048) | (0x41, 4096) | (0x48, 4096) | (0x59, 32768) | (0x141, 4096)) {
        return None;
    }
    let mut buffer = vec![0u8; 0xD0 + payload_len];
    let set_u32 = |buffer: &mut Vec<u8>, offset: usize, value: u32| {
        buffer[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    };
    set_u32(&mut buffer, 0x00, 1);
    set_u32(&mut buffer, 0x04, 0x54);
    set_u32(&mut buffer, 0x08, 3);
    set_u32(&mut buffer, 0x0C, 0x8000_0000);
    set_u32(&mut buffer, 0x18, 0x40);
    set_u32(&mut buffer, 0x1C, 0x40);
    set_u32(&mut buffer, 0x24, payload_len as u32);
    set_u32(&mut buffer, 0x28, 10);
    set_u32(&mut buffer, 0x2C, 0x90);
    set_u32(&mut buffer, 0x34, 0xD0);
    set_u32(&mut buffer, 0x38, 1);
    set_u32(&mut buffer, 0x50, 0xC2);
    set_u32(&mut buffer, 0x78, (payload_len / 4) as u32);
    set_u32(&mut buffer, 0x80, sub_function);
    set_u32(&mut buffer, 0x84, if sub_function == 0x40 { 1 } else { 0 });
    Some(buffer)
}

#[cfg_attr(not(windows), allow(dead_code))]
fn smi_read_payload(buffer: &[u8], returned: usize, payload_len: usize) -> Result<Vec<u8>, String> {
    if returned != 0xD0 + payload_len || returned > buffer.len() {
        return Err("Silicon Motion response length is invalid.".to_string());
    }
    if read_u32_le(buffer, 0x00)? != 1
        || read_u32_le(buffer, 0x04)? != 0x54
        || read_u32_le(buffer, 0x08)? != 3
        || read_u32_le(buffer, 0x10)? != 1
        || read_u32_le(buffer, 0x24)? != payload_len as u32
        || read_u32_le(buffer, 0x34)? != 0xD0
    {
        return Err("Silicon Motion response framing is invalid.".to_string());
    }
    Ok(buffer[0xD0..0xD0 + payload_len].to_vec())
}

#[cfg(windows)]
fn smi_read_page(disk_number: u64, sub_function: u32, payload_len: usize) -> Result<Vec<u8>, String> {
    use std::fs::OpenOptions;
    let mut buffer = smi_read_request(sub_function, payload_len).ok_or_else(|| "Silicon Motion read request is invalid.".to_string())?;
    let file = OpenOptions::new()
        .read(true)
        .access_mode(0xC000_0000)
        .share_mode(3)
        .open(disk_path(disk_number))
        .map_err(|e| if e.kind() == std::io::ErrorKind::PermissionDenied { "administrator-required".to_string() } else { "Unable to open the selected physical drive.".to_string() })?;
    let returned = device_control(&file, 0x002D_D3C0, &mut buffer).map_err(|code| if code == 5 || code == 1314 { "administrator-required" } else { "Silicon Motion page read failed." }.to_string())?;
    smi_read_payload(&buffer, returned, payload_len)
}

/// nvme-cli options for one Silicon Motion page, taken from the same request Windows sends.
#[cfg(target_os = "linux")]
fn linux_smi_options(sub_function: u32, payload_len: usize) -> Result<Vec<String>, String> {
    let request = smi_read_request(sub_function, payload_len).ok_or_else(|| "Silicon Motion read request is invalid.".to_string())?;
    let word = |offset: usize| read_u32_le(&request, offset);
    Ok(vec![
        format!("--opcode={:#x}", word(0x50)?),
        format!("--namespace-id={}", word(0x54)?),
        format!("--cdw10={}", word(0x78)?),
        format!("--cdw12={}", word(0x80)?),
        format!("--cdw13={}", word(0x84)?),
        format!("--data-len={}", word(0x24)?),
        format!("--timeout={}", word(0x28)? * 1000),
        "--read".to_string(),
    ])
}

#[cfg(target_os = "linux")]
fn smi_read_page(disk_number: u64, sub_function: u32, payload_len: usize) -> Result<Vec<u8>, String> {
    linux_nvme_read(disk_number, "admin-passthru", &linux_smi_options(sub_function, payload_len)?, payload_len)
}

fn smi_health_request() -> Vec<u8> {
    let mut buffer = vec![0u8; 4144];
    write_u32_le(&mut buffer, 0, 49);
    write_u32_le(&mut buffer, 8, 3);
    write_u32_le(&mut buffer, 12, 2);
    write_u32_le(&mut buffer, 16, 0xC6);
    write_u32_le(&mut buffer, 24, 40);
    write_u32_le(&mut buffer, 28, 1024);
    buffer
}

#[cfg_attr(not(windows), allow(dead_code))]
fn smi_health_payload(buffer: &[u8], returned: usize) -> Result<Vec<u8>, String> {
    let invalid = || "Silicon Motion health log response is invalid.".to_string();
    if returned > buffer.len() || returned < 1072 {
        return Err(invalid());
    }
    for (offset, expected) in [(0, 48), (4, 48), (8, 3), (12, 2), (16, 0xC6), (24, 40), (28, 1024)] {
        if read_u32_le(buffer, offset)? != expected {
            return Err(invalid());
        }
    }
    Ok(buffer[48..1072].to_vec())
}

#[cfg(windows)]
fn smi_read_health(disk_number: u64) -> Result<Vec<u8>, String> {
    use std::fs::OpenOptions;
    let mut buffer = smi_health_request();
    let file = OpenOptions::new()
        .read(true)
        .access_mode(0)
        .share_mode(3)
        .open(disk_path(disk_number))
        .map_err(|e| if e.kind() == std::io::ErrorKind::PermissionDenied { "administrator-required".to_string() } else { "Unable to open the selected physical drive.".to_string() })?;
    let returned = device_control(&file, 0x002D_1400, &mut buffer).map_err(|code| if code == 5 || code == 1314 { "administrator-required" } else { "Silicon Motion health log read failed." }.to_string())?;
    smi_health_payload(&buffer, returned)
}

/// nvme-cli options for one log page. The retain flag keeps pending drive events in place.
#[cfg(target_os = "linux")]
fn linux_log_options(log_id: u32, length: usize) -> Vec<String> {
    vec![format!("--log-id={log_id}"), format!("--log-len={length}"), "--rae".to_string()]
}

#[cfg(target_os = "linux")]
fn smi_read_health(disk_number: u64) -> Result<Vec<u8>, String> {
    let request = smi_health_request();
    let (log_id, length) = (read_u32_le(&request, 16)?, read_u32_le(&request, 28)? as usize);
    linux_nvme_read(disk_number, "get-log", &linux_log_options(log_id, length), length)
}

/// Which maker's page read fits a controller. It goes by the maker's PCI ID, whatever brand sells the drive.
#[derive(Clone, Copy, Debug, PartialEq)]
enum PageRead {
    /// Never read by itself: a check offers the button.
    Phison,
    SiliconMotion,
}

/// Drives that carry their brand's own ID and whose controller the public PCI ID list names (pci-ids.ucw.cz,
/// 24 December 2026). The number alone tells nothing: Kingston's 5013 is a Phison E18 and its 5017 an SM2267XT. 1C44:1100 is the
/// Enmotus FuzeDrive P200, whose E12S is named in Tom's Hardware's review.
const REBRANDED_PHISON: [&str; 10] = ["1C44:1100", "1BB1:5018", "2646:5008", "2646:500E", "2646:5013", "2646:5019", "2646:501C", "2646:5024", "2646:5026", "2646:5027"];
const REBRANDED_SILICON_MOTION: [&str; 15] = [
    "1D97:2263", "1F03:2262", "1F03:2263", "1F03:2268", "1F03:2269", "2646:2262", "2646:2263", "2646:500B", "2646:500F", "2646:5012", "2646:5017", "2646:5023",
    "2646:5028", "2646:502A", "2646:5030",
];

fn is_rebranded(pci: &str) -> bool {
    REBRANDED_PHISON.iter().chain(&REBRANDED_SILICON_MOTION).any(|known| known.eq_ignore_ascii_case(pci.trim()))
}

/// None for every other maker: a read is never tried on a controller it was not made for. Intel sells some
/// Silicon Motion controllers under IDs of its own.
fn page_read(bus: &str, pci: &str) -> Option<PageRead> {
    let pci = pci.trim().to_ascii_uppercase();
    let (maker, device) = pci.split_once(':')?;
    if !bus.eq_ignore_ascii_case("NVMe") {
        return None;
    }
    match (maker, device) {
        ("1987", _) => Some(PageRead::Phison),
        ("126F", _) | ("8086", "F1A5" | "F1A6" | "F1A8") => Some(PageRead::SiliconMotion),
        _ if REBRANDED_PHISON.contains(&pci.as_str()) => Some(PageRead::Phison),
        _ if REBRANDED_SILICON_MOTION.contains(&pci.as_str()) => Some(PageRead::SiliconMotion),
        _ => None,
    }
}

/// A USB adapter hides the PCI ID. The drive's own page still names the maker, and a brand's own number is not guessed at.
#[cfg_attr(all(not(windows), not(target_os = "linux")), allow(dead_code))]
fn page_read_for(identity: &CachedIdentity) -> Option<PageRead> {
    match &identity.inner {
        None => page_read(&identity.bus, &identity.pci_controller),
        Some(inner) => match inner.vendor {
            0x1987 => Some(PageRead::Phison),
            0x126F => Some(PageRead::SiliconMotion),
            _ => None,
        },
    }
}

/// The read behind one button of the drive's page, after a check offered it. An error means that nothing was sent.
fn read_on_press(token: &str, ask: press::Ask) -> Result<Value, String> {
    let _guard = READ_LOCK.lock().map_err(|_| "Controller read is unavailable.".to_string())?;
    let identity = {
        let cache = token_cache().lock().map_err(|_| "Controller read is unavailable.".to_string())?;
        lookup_token(&cache, token).ok_or_else(|| "Stale or unknown controller selection.".to_string())?
    };
    let pressed = press::take(token, ask)?;
    #[cfg(any(windows, target_os = "linux"))]
    {
        let told = match (page_read_for(&identity), ask) {
            (Some(PageRead::Phison), press::Ask::Layout) => phison::read_layout(&identity, pressed)?,
            (Some(PageRead::Phison), press::Ask::FlashId) => phison::read_flash_id(&identity, pressed)?,
            _ => return Err("SSID has no such read for this drive.".to_string()),
        };
        // The layout can bring the offer of the next read.
        press::keep(token, &told);
        press::remember(&identity.itself(), ask, &told, captured_at_unix_seconds());
        Ok(told)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (identity, pressed);
        Err("SSID has no such read for this system.".to_string())
    }
}

fn press_for_window(token: &str, ask: press::Ask) -> Result<Value, String> {
    match with_rights(ask.name(), token) {
        #[cfg(target_os = "linux")]
        Some(answer) => press_of_helper(token, ask, answer),
        _ => read_on_press(token, ask),
    }
}

/// The helper can be gone before the next check, so the window keeps that something went out.
#[cfg(target_os = "linux")]
fn press_of_helper(token: &str, ask: press::Ask, answer: Result<Value, String>) -> Result<Value, String> {
    if let Some(drive) = press::drive_behind(token) {
        press::heard(&drive, ask, &answer, captured_at_unix_seconds());
    }
    answer
}

#[tauri::command]
async fn ssid_read_on_press(token: String, read: String) -> Result<Value, String> {
    let ask = press::Ask::from(&read).ok_or("SSID does not know this read.")?;
    tauri::async_runtime::spawn_blocking(move || press_for_window(&token, ask))
        .await
        .map_err(|_| "Controller read task failed.".to_string())?
}

#[cfg(any(windows, target_os = "linux"))]
fn silicon_motion_page(identity: &CachedIdentity, page: u32, length: usize) -> Result<Vec<u8>, String> {
    if identity.inner.is_some() {
        if length > 4096 {
            return Err("The USB adapter passes on at most 4 KB at a time, and this page is larger.".to_string());
        }
        return bridge_read(identity, &[drive_routes::bridge::Full::SiliconMotionPage { page, length }]);
    }
    smi_read_page(identity.disk_number, page, length)
}
#[cfg(any(windows, target_os = "linux"))]
fn silicon_motion_health(identity: &CachedIdentity) -> Result<Vec<u8>, String> {
    if identity.inner.is_some() {
        return bridge_read(identity, &[drive_routes::bridge::Full::Nvme(drive_routes::Command::Log { id: 0xC6, length: 1024 })]);
    }
    smi_read_health(identity.disk_number)
}

/// A drive under its brand's own ID was never tested, even when its page has a layout SSID knows.
fn mark_rebranded(mut read: Value, pci: &str) -> Value {
    if read["status"] == "live" && is_rebranded(pci) {
        read["components"]["experimental"] = json!(true);
    }
    read
}

/// What a drive that did not answer looks like on screen. Missing rights are named as such.
fn page_refusal(error: &str) -> String {
    if error == "administrator-required" || error == LINUX_NVME_ACCESS {
        error.to_string()
    } else {
        format!("The drive did not share its controller page. {error}")
    }
}

/// A page SSID cannot decode goes along, so the person can save it.
fn undecoded_page(response: &Value, page: &[u8]) -> Value {
    if response["unknownPage"] != json!(true) {
        return json!({"status": "unavailable", "reason": response["error"].as_str().unwrap_or("components-decode-failed")});
    }
    json!({"status": "unknown-page", "reason": response["error"], "controller": response["controller"], "firmware": response["firmware"], "page": page})
}

#[cfg(any(windows, target_os = "linux"))]
fn read_smi_components(identity: &CachedIdentity) -> Value {
    let Some(kind) = page_read_for(identity) else { return Value::Null };
    let unavailable = |reason: &str| -> Value {
        json!({"status": "unavailable", "reason": reason})
    };
    if let Err(e) = revalidate_identity(identity) {
        return unavailable(&e);
    }
    if kind == PageRead::Phison {
        return phison::in_check(phison::ready(identity));
    }
    let payload = match silicon_motion_page(identity, 0x40, 2048) {
        Ok(payload) => payload,
        Err(e) => {
            let _ = revalidate_identity(identity);
            return unavailable(&page_refusal(&e));
        }
    };
    if let Err(e) = revalidate_identity(identity) {
        return unavailable(&e);
    }
    let mut response = ssid_service::dispatch_value(json!({"op": "components", "page": payload.clone()}));
    if response.get("ok") != Some(&json!(true)) {
        return undecoded_page(&response, &payload);
    }
    // The other pages were only ever seen on the SM2262 family, so nobody else is asked for them.
    if response["experimental"] == json!(true) {
        return json!({"status": "live", "readAt": captured_at_unix_seconds(), "components": response,
            "wear": {"ok": false, "error": "SSID reads erase counts and bad blocks only from the SM2262 family."}});
    }
    // Never tried on a Silicon Motion drive in a USB adapter.
    if identity.inner.is_some() {
        response["experimental"] = json!(true);
    }
    let wear = match silicon_motion_page(identity, 0x48, 4096) {
        Ok(erase) => match silicon_motion_page(identity, 0x59, 32768) {
            Ok(types) => ssid_service::dispatch_value(json!({"op": "smi_wear", "page": payload.clone(), "erase": erase, "types": types})),
            Err(e) => json!({"ok": false, "error": e}),
        },
        Err(e) => json!({"ok": false, "error": e}),
    };
    let bad_blocks = match silicon_motion_page(identity, 0x41, 4096) {
        Ok(original) => match silicon_motion_page(identity, 0x141, 4096) {
            Ok(current) => ssid_service::dispatch_value(json!({"op": "smi_bad_blocks", "original": original, "current": current})),
            Err(e) => json!({"ok": false, "error": e}),
        },
        Err(e) => json!({"ok": false, "error": e}),
    };
    let health = match silicon_motion_health(identity) {
        Ok(log) => ssid_service::dispatch_value(json!({"op": "smi_health", "log": log})),
        Err(e) => json!({"ok": false, "error": e}),
    };
    if let Err(e) = revalidate_identity(identity) {
        return unavailable(&e);
    }
    json!({"status": "live", "readAt": captured_at_unix_seconds(), "components": response, "wear": wear, "badBlocks": bad_blocks, "health": health})
}

/// The standard logs SSID reads, with the lengths it accepts.
fn known_log(log_id: u32, length: usize) -> bool {
    match log_id {
        0 => length == 1024,
        1 => (64..=4096).contains(&length) && length % 64 == 0,
        2 | 3 | 0x81 => length == 512,
        5 => length == 4096,
        6 => length == 564,
        _ => false,
    }
}

#[cfg(windows)]
fn read_nvme_log(disk_number: u64, log_id: u32, length: usize) -> Result<Vec<u8>, String> {
    routed_log(&mut open_routed(disk_number)?, log_id, length)
}

#[cfg(any(windows, target_os = "linux"))]
fn drive_log(identity: &CachedIdentity, log_id: u32, length: usize) -> Result<Vec<u8>, String> {
    if identity.inner.is_some() {
        return routed_log(&mut open_drive(identity)?, log_id, length);
    }
    read_nvme_log(identity.disk_number, log_id, length)
}

#[cfg(any(windows, target_os = "linux"))]
fn routed_log(drive: &mut drive_routes::Drive, log_id: u32, length: usize) -> Result<Vec<u8>, String> {
    if !known_log(log_id, length) {
        return Err("The log request is invalid.".to_string());
    }
    drive.read(drive_routes::Command::Log { id: log_id as u8, length }).map(|(_, reply)| reply.data).map_err(|refusal| refusal.to_string())
}

#[cfg(target_os = "linux")]
fn read_nvme_log(disk_number: u64, log_id: u32, length: usize) -> Result<Vec<u8>, String> {
    if !known_log(log_id, length) {
        return Err("The log request is invalid.".to_string());
    }
    linux_nvme_read(disk_number, "get-log", &linux_log_options(log_id, length), length)
}

/// Features worth reading on this drive, with the size of their data. Optional ones are asked for only when
/// the drive says it has them, because a refused command is counted in the drive's own error log.
fn detail_features(identify: &[u8]) -> Vec<(u32, usize)> {
    let word = |offset: usize| u32::from_le_bytes([identify[offset], identify[offset + 1], identify[offset + 2], identify[offset + 3]]);
    let mut list = vec![(0x01, 0), (0x02, 0), (0x04, 0), (0x07, 0), (0x08, 0), (0x0A, 0), (0x0B, 0)];
    for (supported, id, length) in [
        (identify[525] & 1 != 0, 0x06, 0),
        (identify[265] & 1 != 0, 0x0C, 256),
        // With its table of the memory it got. Windows refuses this question without room for the table.
        (word(272) != 0, 0x0D, 4096),
        (identify[520] & 0x40 != 0, 0x0E, 8),
        (identify[322] & 1 != 0, 0x10, 0),
    ] {
        if supported {
            list.push((id, length));
        }
    }
    list.sort_unstable();
    list
}

/// Whether the drive says it has a UUID List (Controller Attributes, bit 9). No other drive is asked for one.
fn has_uuid_list(identify: &[u8]) -> bool {
    identify[97] & 0x02 != 0
}

/// The logs worth reading on this drive: name, page and length. Optional ones only when the drive says it has them.
/// The error log is not among them, because its length depends on what the health page says.
fn detail_logs(identify: &[u8]) -> Vec<(&'static str, u32, usize)> {
    let mut logs = vec![("health", 2, 512), ("firmware", 3, 512)];
    if identify[261] & 0x02 != 0 { logs.push(("effects", 5, 4096)); }
    if identify[256] & 0x10 != 0 { logs.push(("selfTest", 6, 564)); }
    if identify[328] & 0x07 != 0 { logs.push(("sanitize", 0x81, 512)); }
    if identify[261] & 0x20 != 0 { logs.push(("supportedLogs", 0, 1024)); }
    logs
}

/// How many entries the drive's error log has room for.
fn error_slots(identify: &[u8]) -> usize {
    usize::from(identify[262]) + 1
}

/// Bytes of the error log that hold entries, by the drive's own count in its health page, the newest first. Never more
/// than one short command carries: one computer froze while a drive was asked for the empty part behind that.
fn error_log_length(identify: &[u8], health: &[u8]) -> usize {
    let count = health.get(176..192).map_or(0, |count| u128::from_le_bytes(count.try_into().unwrap_or_default()));
    64 * usize::try_from(count).unwrap_or(usize::MAX).min(error_slots(identify)).min(64)
}

/// The drive's standard logs, each with one command from its start.
fn standard_logs(identify: &[u8], wanted: impl Fn(&str) -> bool, mut read: impl FnMut(u32, usize) -> Result<Vec<u8>, String>) -> Vec<(&'static str, Result<Vec<u8>, String>)> {
    let mut found = Vec::new();
    for (name, id, length) in detail_logs(identify).into_iter().filter(|(name, _, _)| wanted(name)) {
        let page = read(id, length);
        if name == "health" {
            let errors = match page.as_ref().map(|health| error_log_length(identify, health)) {
                Ok(0) => Ok(Vec::new()),
                Ok(length) => read(1, length),
                Err(_) => Err("The drive did not say how many entries it holds.".to_string()),
            };
            found.push(("errors", errors));
        }
        found.push((name, page));
    }
    found
}

/// The drive's standard pages and current settings.
/// The caller confirms afterwards that the disk number still belongs to the same drive, and drops the answer if not.
#[cfg(any(windows, target_os = "linux"))]
fn read_nvme_detail(identity: &CachedIdentity, identify: &[u8]) -> Value {
    if !identity.sees_controller() || identify.len() != 4096 {
        return Value::Null;
    }
    let mut request = json!({"op": "nvme_detail", "identify": identify});
    #[cfg(target_os = "linux")]
    if identity.inner.is_none() {
        request["systemHostMemory"] = linux_sysfs_trim(&format!("/sys/class/nvme/nvme{}/hmb", identity.disk_number % LINUX_PART)).map_or(Value::Null, |on| json!(on == "1"));
    }
    if cfg!(windows) || identity.inner.is_some() {
        use drive_routes::Command;
        #[cfg_attr(target_os = "linux", allow(unused_mut))]
        let Ok(mut drive) = open_drive(identity) else { return Value::Null };
        let nsid = drive.nsid();
        if let Ok((_, reply)) = drive.read(Command::IdentifyNamespace { nsid }) {
            request["namespace"] = json!(reply.data);
        }
        // A card in a slot answers this itself. Through a USB adapter it is not asked.
        if has_uuid_list(identify) && identity.inner.is_none() {
            if let Ok((_, reply)) = drive.read(Command::UuidList) {
                request["uuids"] = json!(reply.data);
            }
        }
        for (key, page) in standard_logs(identify, |_| true, |id, length| routed_log(&mut drive, id, length)) {
            if let Ok(page) = page {
                request[key] = json!(page);
            }
        }
        request["features"] = detail_features(identify).into_iter().map(|(id, length)| match drive.read(Command::Feature { id: id as u8, select: 0, length }) {
            Ok((_, reply)) => json!({"id": id, "value": reply.dw0, "data": reply.data}),
            Err(refusal) => json!({"id": id, "error": refusal.to_string()}),
        }).collect();
        return ssid_service::dispatch_value(request);
    }
    #[cfg(target_os = "linux")]
    {
        let disk = identity.disk_number;
        if let Ok(page) = linux_nvme_read(disk, "id-ns", &[format!("--namespace-id={}", linux_nsid(disk))], 4096) {
            request["namespace"] = json!(page);
        }
        if has_uuid_list(identify) {
            if let Ok(page) = linux_nvme_read(disk, "id-uuid", &[], 4096) {
                request["uuids"] = json!(page);
            }
        }
        for (key, page) in standard_logs(identify, |_| true, |id, length| read_nvme_log(disk, id, length)) {
            if let Ok(page) = page {
                request[key] = json!(page);
            }
        }
        request["features"] = detail_features(identify).into_iter().map(|(id, length)| match linux_feature(disk, id, length) {
            Ok((value, data)) => json!({"id": id, "value": value, "data": data}),
            Err(error) => json!({"id": id, "error": error}),
        }).collect();
    }
    ssid_service::dispatch_value(request)
}

/// The current setting of one feature. nvme-cli prints the value as text and the data as bytes, so through it a feature with data is asked twice.
#[cfg(target_os = "linux")]
fn linux_feature(disk_number: u64, id: u32, length: usize) -> Result<(u32, Vec<u8>), String> {
    let feature = format!("--feature-id={id}");
    let sized = [feature.clone(), format!("--data-len={length}")];
    linux_nvme::check("get-feature", &sized).map_err(linux_refusal)?;
    let (device, controller) = linux_controller(disk_number)?;
    if let Some(controller) = controller {
        return linux_nvme::read(&controller, "get-feature", &sized).map_err(linux_refusal);
    }
    let text = String::from_utf8_lossy(&linux_nvme_cli(&device, "get-feature", std::slice::from_ref(&feature))?).into_owned();
    let value = linux_feature_value(&text).ok_or_else(|| "The setting was not returned.".to_string())?;
    let data = if length > 0 { linux_nvme_read(disk_number, "get-feature", &sized, length)? } else { Vec::new() };
    Ok((value, data))
}

/// The number behind "value:" in what nvme-cli prints for Get Features.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn linux_feature_value(text: &str) -> Option<u32> {
    let lower = text.to_ascii_lowercase();
    let after = lower.split_once("value:")?.1.trim_start();
    let digits: String = after.trim_start_matches("0x").chars().take_while(char::is_ascii_hexdigit).collect();
    u32::from_str_radix(&digits, 16).ok()
}

/// A log for the decoder, or why there is none. A health page of zeros would decode as a new drive at -273 degrees.
#[cfg_attr(all(not(windows), not(target_os = "linux")), allow(dead_code))]
fn log_or_reason(key: &str, page: Result<Vec<u8>, String>) -> Value {
    match page {
        Ok(log) if key == "health" && !drive_routes::pages::is_health(&log) => json!({"error": "The drive answered with a page that is no health log."}),
        Ok(log) => json!(log),
        Err(e) => json!({"error": e}),
    }
}

#[cfg(any(windows, target_os = "linux"))]
fn read_standard_logs(identity: &CachedIdentity, identify: &[u8]) -> Value {
    if !identity.sees_controller() || identify.len() != 4096 {
        return Value::Null;
    }
    if let Err(e) = revalidate_identity(identity) {
        return json!({"ok": false, "error": e});
    }
    let mut request = json!({"op": "nvme_logs", "errorSlots": error_slots(identify)});
    for (key, page) in standard_logs(identify, |name| !matches!(name, "sanitize" | "supportedLogs"), |id, length| drive_log(identity, id, length)) {
        request[if key == "health" { "smart" } else { key }] = log_or_reason(key, page);
    }
    if let Err(e) = revalidate_identity(identity) {
        return json!({"ok": false, "error": e});
    }
    ssid_service::dispatch_value(request)
}

static CAPTURE_SERIAL: AtomicU64 = AtomicU64::new(0);

fn capture_timestamp_millis() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn make_capture_id() -> String {
    let serial = CAPTURE_SERIAL.fetch_add(1, Ordering::SeqCst) + 1;
    format!("cap-{}-{:08x}", capture_timestamp_millis(), serial)
}

fn captured_at_unix_seconds() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

struct CaptureInput {
    source_operation: &'static str,
    model: String,
    firmware: String,
    bus: String,
    size_bytes: i64,
    pci_controller: String,
    info: Option<IdentifyInfo>,
    payload: Option<Vec<u8>>,
}

fn write_capture(
    app_local_data_dir: &std::path::Path,
    input: CaptureInput,
) -> Result<(String, String), String> {
    let captures_root = app_local_data_dir.join("captures");
    std::fs::create_dir_all(&captures_root)
        .map_err(|_| "Unable to create the local capture folder.".to_string())?;
    let mut staged = captures_root.join(".staging-unreserved");
    let mut final_dir = captures_root.join(".unreserved");
    let mut capture_id = String::new();
    let mut created_stage = false;
    for _ in 0..100 {
        capture_id = make_capture_id();
        staged = captures_root.join(format!(".staging-{capture_id}"));
        final_dir = captures_root.join(&capture_id);
        if std::fs::create_dir(&staged).is_ok() {
            created_stage = true;
            break;
        }
    }
    if !created_stage {
        return Err("Unable to reserve a unique capture folder.".to_string());
    }
    let result = (|| -> Result<(), String> {
        let has_payload = input.payload.as_ref().map(|p| p.len() == 4096).unwrap_or(false);
        if let Some(payload) = &input.payload {
            if payload.len() != 4096 {
                return Err("Identify payload must be exactly 4096 bytes.".to_string());
            }
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(staged.join("identify.bin"))
                .map_err(|_| "Unable to write the local Identify capture.".to_string())?;
            use std::io::Write;
            file.write_all(payload)
                .map_err(|_| "Unable to write the local Identify capture.".to_string())?;
            file.sync_all()
                .map_err(|_| "Unable to write the local Identify capture.".to_string())?;
        }
        let measurements = match &input.info {
            Some(info) => json!({
                "nvmeVersion": info.version,
                "firmware": info.firmware,
                "model": info.model,
                "controllerId": info.controller_id,
                "pciVendorId": format!("{:04X}", info.vendor_id),
                "namespaceCount": info.namespace_count,
                "hmbPreferred4KiB": info.hmb_preferred_4kib,
                "powerStateCount": info.power_state_count,
                "commandEffectsLogSupported": info.command_effects_log_supported,
                "vendorNonzeroByteCount": info.vendor_nonzero_byte_count,
                "vendorRegionBytes": 1024
            }),
            None => Value::Null,
        };
        let manifest = json!({
            "schemaVersion": 1,
            "captureId": capture_id,
            "capturedAtUnixSeconds": captured_at_unix_seconds(),
            "sourceOperation": input.source_operation,
            "hasIdentifyPage": has_payload,
            "identifyByteLength": if has_payload { 4096 } else { 0 },
            "model": input.model,
            "firmware": input.firmware,
            "bus": input.bus,
            "capacityBytes": input.size_bytes,
            "pciController": input.pci_controller,
            "controllerMeasurements": measurements,
            "nand": {
                "status": "unavailable",
                "nandId": Value::Null,
                "maker": "unknown",
                "partNumber": Value::Null,
                "channels": Value::Null,
                "cesPerChannel": Value::Null
            }
        });
        let manifest_bytes = serde_json::to_vec_pretty(&manifest)
            .map_err(|_| "Unable to encode the capture manifest.".to_string())?;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(staged.join("manifest.json"))
            .map_err(|_| "Unable to write the capture manifest.".to_string())?;
        use std::io::Write;
        file.write_all(&manifest_bytes)
            .map_err(|_| "Unable to write the capture manifest.".to_string())?;
        file.sync_all()
            .map_err(|_| "Unable to write the capture manifest.".to_string())?;
        drop(file);
        if final_dir.exists() {
            return Err("A capture folder with this reserved name already exists.".to_string());
        }
        std::fs::rename(&staged, &final_dir)
            .map_err(|_| "Unable to commit the local capture.".to_string())?;
        Ok(())
    })();
if result.is_err() && created_stage {
        let _ = std::fs::remove_dir_all(&staged);
    }
    result?;
    Ok((capture_id, final_dir.to_string_lossy().to_string()))
}

fn write_decode_inbox(
    app_local_data_dir: &std::path::Path,
    capture_id: &str,
    model: &str,
    firmware: &str,
    size_bytes: i64,
    pci_controller: &str,
    info: Option<&IdentifyInfo>,
) -> Result<(), String> {
    let inbox = app_local_data_dir.join("decode-inbox");
    std::fs::create_dir_all(&inbox)
        .map_err(|_| "Unable to create the local decode inbox.".to_string())?;
    let serial = CAPTURE_SERIAL.fetch_add(1, Ordering::SeqCst) + 1;
    let staged = inbox.join(format!(".staging-{capture_id}-{serial}.json"));
    let final_file = inbox.join(format!("{capture_id}.json"));
    let mut created_temp = false;
    let result = (|| -> Result<(), String> {
        let summary = json!({
            "schemaVersion": 1,
            "captureId": capture_id,
            "model": model,
            "firmware": firmware,
            "capacityBytes": size_bytes,
            "pciController": pci_controller,
            "nvmeVersion": info.map(|i| i.version.clone()).unwrap_or_else(|| "unknown".to_string()),
            "controllerId": info.map(|i| i.controller_id),
            "namespaceCount": info.map(|i| i.namespace_count),
            "hmbPreferred4KiB": info.map(|i| i.hmb_preferred_4kib),
            "powerStateCount": info.map(|i| i.power_state_count),
            "commandEffectsLogSupported": info.map(|i| i.command_effects_log_supported),
            "vendorNonzeroByteCount": info.map(|i| i.vendor_nonzero_byte_count),
            "nandId": Value::Null,
            "nandStatus": "unavailable"
        });
        let bytes = serde_json::to_vec_pretty(&summary)
            .map_err(|_| "Unable to encode the inbox summary.".to_string())?;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&staged)
            .map_err(|_| "Unable to write the local decode inbox summary.".to_string())?;
        created_temp = true;
        use std::io::Write;
        file.write_all(&bytes)
            .map_err(|_| "Unable to write the local decode inbox summary.".to_string())?;
        file.sync_all()
            .map_err(|_| "Unable to write the local decode inbox summary.".to_string())?;
        drop(file);
        if final_file.exists() {
            return Err("An inbox summary with this capture ID already exists.".to_string());
        }
        std::fs::rename(&staged, &final_file)
            .map_err(|_| "Unable to commit the local decode inbox summary.".to_string())?;
        Ok(())
    })();
    if result.is_err() && created_temp {
        let _ = std::fs::remove_file(&staged);
    }
    result
}

fn queue_summary(
    app_local_data_dir: &std::path::Path,
    submit: bool,
    capture_id: &str,
    model: &str,
    firmware: &str,
    size_bytes: i64,
    pci_controller: &str,
    info: Option<&IdentifyInfo>,
) -> (bool, String) {
    if !submit {
        return (false, "Inbox submission was not requested.".to_string());
    }
    match write_decode_inbox(
        app_local_data_dir,
        capture_id,
        model,
        firmware,
        size_bytes,
        pci_controller,
        info,
    ) {
        Ok(()) => (
            true,
            "Queued in the local decode inbox only. No upload was performed.".to_string(),
        ),
        Err(_) => (
            false,
            "The private capture was saved, but the local decode inbox write failed. The capture was retained.".to_string(),
        ),
    }
}

fn ascii_trimmed(data: &[u8], offset: usize, len: usize) -> Option<String> {
    let end = offset.checked_add(len)?;
    let bytes = data.get(offset..end)?;
    if !bytes.iter().all(|byte| (0x20..=0x7e).contains(byte)) {
        return None;
    }
    let trimmed = std::str::from_utf8(bytes).ok()?.trim_matches(' ');
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.to_string())
}

fn bytes_from_value(value: &Value) -> Option<Vec<u8>> {
    let array = value.as_array()?;
    let mut bytes = Vec::with_capacity(array.len());
    for item in array {
        let number = item.as_u64()?;
        if number > 255 {
            return None;
        }
        bytes.push(number as u8);
    }
    Some(bytes)
}

fn load_saved_components(app: &tauri::AppHandle, expected_nvme_id: &[u8]) -> Option<Value> {
    use std::io::Read;
    use tauri::Manager;

    let dir = app.path().app_local_data_dir().ok()?;
    let path = dir.join("component-evidence.json");
    let metadata = std::fs::symlink_metadata(&path).ok()?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return None;
    }
    let mut file = std::fs::File::open(&path).ok()?;
    let mut raw = Vec::new();
    file.take(65537).read_to_end(&mut raw).ok()?;
    if raw.is_empty() || raw.len() > 65536 {
        return None;
    }
    let parsed: Value = serde_json::from_slice(&raw).ok()?;
    let document: Value = serde_json::from_value(parsed).ok()?;
    let object = document.as_object()?;
    if object.get("format")?.as_str()? != "ssid-pages-v1" {
        return None;
    }
    if object.get("partial")?.as_bool()? != true {
        return None;
    }
    let captured_at = object.get("capturedAt")?.as_str()?;
    if captured_at.trim().is_empty() {
        return None;
    }
    let pages = object.get("pages")?.as_object()?;
    if pages.len() != 4 {
        return None;
    }
    let nvme_id = bytes_from_value(pages.get("nvme_id.bin")?)?;
    let sysinfo = bytes_from_value(pages.get("e12_sysinfo.bin")?)?;
    let fid = bytes_from_value(pages.get("e12_fid.bin")?)?;
    let fid2 = bytes_from_value(pages.get("e12_fid2.bin")?)?;
    if nvme_id.len() != 4096 || sysinfo.len() != 4096 || fid.len() != 512 || fid2.len() != 512 {
        return None;
    }
    if nvme_id.as_slice() != expected_nvme_id {
        return None;
    }

    let nvme_firmware = ascii_trimmed(&nvme_id, 64, 8)?;
    if ascii_trimmed(&nvme_id, 24, 40)?.is_empty() {
        return None;
    }

    let controller = ascii_trimmed(&sysinfo, 400, 8)?;
    if controller != "PS5018AA" {
        return None;
    }
    if ascii_trimmed(&sysinfo, 410, 8)? != nvme_firmware {
        return None;
    }

    let read_u8 = |offset: usize| -> Option<u8> { sysinfo.get(offset).copied() };
    let read_u16 = |offset: usize| -> Option<u16> {
        let bytes = sysinfo.get(offset..offset.checked_add(2)?)?;
        Some(u16::from_le_bytes([bytes[0], bytes[1]]))
    };
    let read_u32 = |offset: usize| -> Option<u32> {
        let bytes = sysinfo.get(offset..offset.checked_add(4)?)?;
        Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    };

    let chip_enables = read_u8(0)?;
    let channels = read_u8(1)?;
    let interleave = read_u8(2)?;
    let bits_per_cell = read_u8(8)?;
    let dies_per_ce = read_u8(15)?;
    let pages_per_block = read_u16(10)?;
    let blocks_per_ce = read_u16(12)?;
    let cpu_clk = read_u16(56)?;
    let dram_clock_mhz = read_u16(64)?;
    let flash_read_mt_s = read_u16(2944)?;
    let flash_write_mt_s = read_u16(2946)?;
    let dram_type_code = read_u8(69)?;
    let dram_size_mb = read_u32(72)?;

    if chip_enables == 0 || channels == 0 || interleave == 0 || dies_per_ce == 0 {
        return None;
    }
    if bits_per_cell != 3 || pages_per_block == 0 || blocks_per_ce == 0 {
        return None;
    }
    if cpu_clk == 0 || cpu_clk == u16::MAX || dram_clock_mhz == 0 || dram_clock_mhz == u16::MAX {
        return None;
    }
    if flash_read_mt_s == 0 || flash_read_mt_s == u16::MAX || flash_write_mt_s == 0 || flash_write_mt_s == u16::MAX {
        return None;
    }
    if dram_size_mb == 0 || dram_size_mb == u32::MAX {
        return None;
    }
    let dram_type = match dram_type_code {
        3 => "DDR3",
        4 => "DDR4",
        _ => return None,
    };

    if fid2.get(..256)? != fid2.get(256..)? {
        return None;
    }
    if fid2.get(..4)? != b"ONFI" {
        return None;
    }
    let nand_manufacturer = ascii_trimmed(&fid2, 32, 12)?;
    let nand_part = ascii_trimmed(&fid2, 44, 20)?;
    let manufacturer_id = *fid2.get(64)?;

    let mut active_count = 0usize;
    for slot in fid.chunks_exact(8) {
        if slot.iter().all(|byte| *byte == 0) || slot.iter().all(|byte| *byte == 0xff) {
            continue;
        }
        if slot.first().copied()? != manufacturer_id {
            return None;
        }
        active_count += 1;
    }
    if active_count == 0 || active_count != chip_enables as usize {
        return None;
    }

    let plane_bits = *fid2.get(113)? & 0x0f;
    let planes = if (1..=4).contains(&plane_bits) {
        Some(1u32 << plane_bits)
    } else {
        None
    };
    let read_fid2_u32 = |offset: usize| -> Option<u32> {
        let bytes = fid2.get(offset..offset.checked_add(4)?)?;
        Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    };
    let page_bytes = read_fid2_u32(80)?;
    let blocks_per_lun = read_fid2_u32(96)?;
    let luns = *fid2.get(100)?;
    let mut bank_ids: Vec<Value> = Vec::new();
    for slot in fid.chunks_exact(8) {
        if slot.iter().all(|byte| *byte == 0) || slot.iter().all(|byte| *byte == 0xff) {
            continue;
        }
        if slot.first().copied()? != manufacturer_id {
            return None;
        }
        let hex = slot
            .iter()
            .map(|byte| format!("{:02X}", byte))
            .collect::<Vec<String>>()
            .join(" ");
        bank_ids.push(Value::String(hex));
    }
    if bank_ids.len() != chip_enables as usize {
        return None;
    }
    let logs = if chip_enables == 32 && planes == Some(4) && blocks_per_ce == 2208 {
        load_flash_logs(app, &nvme_id)
    } else {
        None
    };

    let pe_limit = if sysinfo.len() >= 654 {
        let value = u16::from_le_bytes([sysinfo[652], sysinfo[653]]);
        if value != 0 && value != 0xFFFF {
            Some(value as u64)
        } else {
            None
        }
    } else {
        None
    };
    let spare_bytes = if fid2.len() >= 86 {
        let value = u16::from_le_bytes([fid2[84], fid2[85]]);
        if value != 0 && value != 0xFFFF {
            Some(value as u64)
        } else {
            None
        }
    } else {
        None
    };
    let onfi_cycles = if fid2.len() > 106 {
        let base = fid2[105] as u64;
        let exponent = fid2[106] as u32;
        if base != 0 && base != 0xFF && exponent != 0xFF && exponent <= 15 {
            10u64.checked_pow(exponent)
                .and_then(|factor| base.checked_mul(factor))
                .filter(|value| *value != 0 && *value <= 9_007_199_254_740_991u64)
        } else {
            None
        }
    } else {
        None
    };
    Some(json!({
        "capturedAt": captured_at,
        "controller": controller,
        "cpuClk": cpu_clk,
        "nandManufacturer": nand_manufacturer,
        "nandPart": nand_part,
        "cellType": "TLC",
        "channels": channels,
        "chipEnables": chip_enables,
        "flashReadMtS": flash_read_mt_s,
        "flashWriteMtS": flash_write_mt_s,
        "dramSizeMb": dram_size_mb,
        "dramType": dram_type,
        "dramClockMhz": dram_clock_mhz,
        "interleave": interleave,
        "diesPerCe": dies_per_ce,
        "pagesPerBlock": pages_per_block,
        "blocksPerCe": blocks_per_ce,
        "planeBits": plane_bits,
        "planes": planes,
        "pageBytes": page_bytes,
        "blocksPerLun": blocks_per_lun,
        "luns": luns,
        "bankIds": bank_ids,
        "peLimit": pe_limit,
        "spareBytes": spare_bytes,
        "onfiCycles": onfi_cycles,
        "logs": logs
    }))
}



fn load_flash_logs(app: &tauri::AppHandle, nvme_id: &[u8]) -> Option<Value> {
    use std::io::Read;
    use tauri::Manager;

    let dir = app.path().app_local_data_dir().ok()?;
    let path = dir.join("flash-pages-v1.bin");
    let metadata = std::fs::symlink_metadata(&path).ok()?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return None;
    }
    let mut file = std::fs::File::open(&path).ok()?;
    let mut raw = Vec::new();
    file.take(304641).read_to_end(&mut raw).ok()?;
    if raw.len() != 304640 {
        return None;
    }
    if raw.get(..4096)? != nvme_id {
        return None;
    }

    let read_u8 = |offset: usize| -> Option<u8> { raw.get(offset).copied() };
    let read_u16 = |offset: usize| -> Option<u16> {
        let bytes = raw.get(offset..offset.checked_add(2)?)?;
        Some(u16::from_le_bytes([bytes[0], bytes[1]]))
    };
    let read_u32 = |offset: usize| -> Option<u32> {
        let bytes = raw.get(offset..offset.checked_add(4)?)?;
        Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    };
    let read_u128 = |offset: usize| -> Option<u128> {
        let bytes = raw.get(offset..offset.checked_add(16)?)?;
        let mut array = [0u8; 16];
        array.copy_from_slice(bytes);
        Some(u128::from_le_bytes(array))
    };

    let smart_base = 4096usize;
    let temp_k = read_u16(smart_base.checked_add(1)?)?;
    let spare_pct = read_u8(smart_base.checked_add(3)?)?;
    let used_pct = read_u8(smart_base.checked_add(5)?)?;
    let read_units = read_u128(smart_base.checked_add(32)?)?;
    let write_units = read_u128(smart_base.checked_add(48)?)?;
    let power_cycles = read_u128(smart_base.checked_add(112)?)?;
    let hours = read_u128(smart_base.checked_add(128)?)?;
    let unsafe_shutdowns = read_u128(smart_base.checked_add(144)?)?;
    let media_errors = read_u128(smart_base.checked_add(160)?)?;
    let error_entries = read_u128(smart_base.checked_add(176)?)?;

    let bbc_ce_base = smart_base.checked_add(1024)?;
    let bbc_plane_base = bbc_ce_base.checked_add(3584)?;
    let ec_base = bbc_plane_base.checked_add(1024)?;

    let mut bbc_ce_rows: Vec<[u16; 4]> = Vec::new();
    for row in 0..32usize {
        let mut counts = [0u16; 4];
        for col in 0..4usize {
            let offset = bbc_ce_base
                .checked_add(row.checked_mul(8)?)?
                .checked_add(col.checked_mul(2)?)?;
            counts[col] = read_u16(offset)?;
        }
        bbc_ce_rows.push(counts);
    }
    let mut bbc_plane_rows: Vec<[u16; 4]> = Vec::new();
    for row in 0..128usize {
        let mut counts = [0u16; 4];
        for col in 0..4usize {
            let offset = bbc_plane_base
                .checked_add(row.checked_mul(8)?)?
                .checked_add(col.checked_mul(2)?)?;
            counts[col] = read_u16(offset)?;
        }
        bbc_plane_rows.push(counts);
    }
    for ce in 0..32usize {
        for col in 0..4usize {
            let mut total: u32 = 0;
            for plane in 0..4usize {
                let row = ce
                    .checked_mul(4)?
                    .checked_add(plane)?;
                total = total.checked_add(bbc_plane_rows.get(row)?[col] as u32)?;
            }
            if total != bbc_ce_rows.get(ce)?[col] as u32 {
                return None;
            }
        }
    }

    let mut rows: Vec<Value> = Vec::new();
    for ce in 0..32usize {
        let log_start = ec_base.checked_add(ce.checked_mul(9216)?)?;
        for index in 0..96usize {
            let offset = log_start
                .checked_add(2208usize.checked_mul(4)?)?
                .checked_add(index.checked_mul(4)?)?;
            if read_u32(offset)? != u32::MAX {
                return None;
            }
        }
        let mut min: Option<u32> = None;
        let mut max: Option<u32> = None;
        let mut sum: u64 = 0;
        let mut samples: u32 = 0;
        let mut excluded: u32 = 0;
        for index in 0..2208usize {
            let word = read_u32(log_start.checked_add(index.checked_mul(4)?)?)?;
            if word == 0xfffffffe || word == u32::MAX {
                excluded = excluded.checked_add(1)?;
                continue;
            }
            sum = sum.checked_add(word as u64)?;
            samples = samples.checked_add(1)?;
            min = Some(match min {
                Some(current) if current <= word => current,
                _ => word,
            });
            max = Some(match max {
                Some(current) if current >= word => current,
                _ => word,
            });
        }
        let ec_min = min?;
        let ec_max = max?;
        if samples == 0 {
            return None;
        }
        let ec_mean = ((sum as f64 / samples as f64) * 10.0).round() / 10.0;
        let mut plane_defects: Vec<Value> = Vec::new();
        for plane in 0..4usize {
            let row = ce.checked_mul(4)?.checked_add(plane)?;
            let counts = bbc_plane_rows.get(row)?;
            plane_defects.push(json!([counts[0], counts[1], counts[2], counts[3]]));
        }
        let defects = bbc_ce_rows.get(ce)?;
        rows.push(json!({
            "ce": ce,
            "defects": [defects[0], defects[1], defects[2], defects[3]],
            "planeDefects": plane_defects,
            "ecMin": ec_min,
            "ecMax": ec_max,
            "ecMean": ec_mean,
            "ecSamples": samples,
            "excluded": excluded
        }));
    }

    let critical_warning = read_u8(smart_base + 0)?;
    let spare_threshold = read_u8(smart_base + 4)?;
    let host_reads = read_u128(smart_base + 64)?;
    let host_writes = read_u128(smart_base + 80)?;
    let busy_minutes = read_u128(smart_base + 96)?;
    let warning_minutes = read_u32(smart_base + 192)?;
    let critical_minutes = read_u32(smart_base + 196)?;
    let mut sensors_k = [0u16; 8];
    for sensor_index in 0..8usize {
        sensors_k[sensor_index] = read_u16(smart_base + 200 + sensor_index * 2)?;
    }
    let thermal_transitions_1 = read_u32(smart_base + 216)?;
    let thermal_transitions_2 = read_u32(smart_base + 220)?;
    let thermal_seconds_1 = read_u32(smart_base + 224)?;
    let thermal_seconds_2 = read_u32(smart_base + 228)?;
    let mut smart = json!({
        "tempK": temp_k,
        "sparePct": spare_pct,
        "usedPct": used_pct,
        "readUnits": read_units.to_string(),
        "writeUnits": write_units.to_string(),
        "powerCycles": power_cycles.to_string(),
        "hours": hours.to_string(),
        "unsafeShutdowns": unsafe_shutdowns.to_string(),
        "mediaErrors": media_errors.to_string(),
        "errorEntries": error_entries.to_string()
    });
    smart["criticalWarning"] = json!(critical_warning);
    smart["spareThreshold"] = json!(spare_threshold);
    smart["hostReads"] = json!(host_reads.to_string());
    smart["hostWrites"] = json!(host_writes.to_string());
    smart["busyMinutes"] = json!(busy_minutes.to_string());
    smart["warningMinutes"] = json!(warning_minutes);
    smart["criticalMinutes"] = json!(critical_minutes);
    smart["sensorsK"] = json!(sensors_k);
    smart["thermalTransitions1"] = json!(thermal_transitions_1);
    smart["thermalTransitions2"] = json!(thermal_transitions_2);
    smart["thermalSeconds1"] = json!(thermal_seconds_1);
    smart["thermalSeconds2"] = json!(thermal_seconds_2);

    let bbc_ce: Vec<Value> = bbc_ce_rows
        .iter()
        .map(|row| json!([row[0], row[1], row[2], row[3]]))
        .collect();
    let bbc_plane: Vec<Value> = bbc_plane_rows
        .iter()
        .map(|row| json!([row[0], row[1], row[2], row[3]]))
        .collect();

    Some(json!({
        "smart": smart,
        "tempK": temp_k,
        "sparePct": spare_pct,
        "usedPct": used_pct,
        "readUnits": read_units.to_string(),
        "writeUnits": write_units.to_string(),
        "powerCycles": power_cycles.to_string(),
        "hours": hours.to_string(),
        "unsafeShutdowns": unsafe_shutdowns.to_string(),
        "mediaErrors": media_errors.to_string(),
        "errorEntries": error_entries.to_string(),
        "bbcCe": bbc_ce,
        "bbcPlane": bbc_plane,
        "rows": rows
    }))
}

/// The part of a controller check that is running now: 0 when idle, then 1 to 5.
static CHECK_STEP: AtomicU64 = AtomicU64::new(0);

/// Puts the step back to idle however the check ends.
struct CheckSteps;
impl CheckSteps {
    fn at(&self, step: u64) {
        CHECK_STEP.store(step, Ordering::Relaxed);
    }
}
impl Drop for CheckSteps {
    fn drop(&mut self) {
        CHECK_STEP.store(0, Ordering::Relaxed);
    }
}

/// Forgets the listed drives. The window and the helper each count their own lists, so a name from one must never be looked
/// up in the other.
#[cfg(target_os = "linux")]
fn forget_list() {
    token_cache().lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clear();
}

#[cfg(target_os = "linux")]
fn check_step() -> u64 {
    CHECK_STEP.load(Ordering::Relaxed)
}
#[cfg(target_os = "linux")]
fn set_check_step(step: u64) {
    CHECK_STEP.store(step, Ordering::Relaxed);
}

#[tauri::command]
fn ssid_check_progress() -> u64 {
    CHECK_STEP.load(Ordering::Relaxed)
}

/// Everything one check reads from a drive, and its Identify page.
fn check_controller(token: &str) -> Result<(Value, Vec<u8>), String> {
    let _guard = READ_LOCK.lock().map_err(|_| "Controller read is unavailable.".to_string())?;
    let steps = CheckSteps;
    steps.at(1);
    let identity = {
        let cache = token_cache().lock().map_err(|_| "Controller read is unavailable.".to_string())?;
        lookup_token(&cache, token).ok_or_else(|| "Stale or unknown controller selection.".to_string())?
    };
    let (info, payload) = read_and_revalidate(&identity)?;
    steps.at(2);
    let hardware_encryption = {
        #[cfg(any(windows, target_os = "linux"))]
        { read_hardware_encryption(&identity, &payload) }
        #[cfg(not(any(windows, target_os = "linux")))]
        { Value::Null }
    };
    steps.at(3);
    let smi_components = {
        #[cfg(any(windows, target_os = "linux"))]
        {
            let read = mark_rebranded(read_smi_components(&identity), &identity.pci_controller);
            let read = press::with_earlier(&identity.itself(), read);
            press::keep(token, &read);
            read
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        { Value::Null }
    };
    steps.at(4);
    let standard_logs = {
        #[cfg(any(windows, target_os = "linux"))]
        { read_standard_logs(&identity, &payload) }
        #[cfg(not(any(windows, target_os = "linux")))]
        { Value::Null }
    };
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut nvme_detail = {
        #[cfg(any(windows, target_os = "linux"))]
        { read_nvme_detail(&identity, &payload) }
        #[cfg(not(any(windows, target_os = "linux")))]
        { Value::Null }
    };
    let oacs = if payload.len() >= 258 {
        u16::from_le_bytes([payload[256], payload[257]])
    } else {
        0
    };
    let oncs = if payload.len() >= 522 {
        u16::from_le_bytes([payload[520], payload[521]])
    } else {
        0
    };
    let vwc = if payload.len() > 525 { payload[525] } else { 0 };
    // The system does not see it when the drive in an adapter is swapped, so the drive itself is asked once more.
    if identity.inner.is_some() {
        check_binding(&read_identify_page(&identity)?.0, &identity)?;
    }
    steps.at(5);
    let (bitlocker, health) = {
        #[cfg(windows)]
        {
            let mut bitlocker = json!([]);
            let mut health = Value::Null;
            let mut same_drive = false;
            // The PCIe link takes Windows about a second for each drive and is already known from the list.
            if let Ok(snapshot) = run_powershell_query_raw(&format!("$skipLink = $true\n{LIVE_INVENTORY_QUERY}")) {
                if let Some(disks) = snapshot.get("disks").and_then(Value::as_array) {
                    if validate_snapshot(disks, &identity).is_ok() {
                        same_drive = true;
                        if let Some(row) = disks.iter().find(|row| row_matches(row, &identity)) {
                            if let Some(volumes) = row.get("bitlockerVolumes").and_then(Value::as_array) {
                                let mut sanitized = Vec::new();
                                for volume in volumes {
                                    let mut object = serde_json::Map::new();
                                    for key in [
                                        "mountPoint",
                                        "volumeStatus",
                                        "protectionStatus",
                                        "lockStatus",
                                        "encryptionPercentage",
                                        "encryptionMethod",
                                        "reason",
                                    ] {
                                        if let Some(value) = volume.get(key) {
                                            object.insert(key.to_string(), value.clone());
                                        }
                                    }
                                    sanitized.push(Value::Object(object));
                                }
                                bitlocker = Value::Array(sanitized);
                            }
                            if let Some(health_value) = row.get("health") {
                                health = health_value.clone();
                            }
                        }
                    }
                }
            }
            if !same_drive {
                nvme_detail = Value::Null;
            }
            (bitlocker, health)
        }
        #[cfg(not(windows))]
        {
            (json!([]), Value::Null)
        }
    };
    Ok((json!({
        "ok": true,
        "nvmeVersion": info.version,
        "firmware": info.firmware,
        "controllerId": info.controller_id,
        "pciVendorId": format!("{:04X}", info.vendor_id),
        "namespaceCount": info.namespace_count,
        "model": info.model,
        "hmbPreferred4KiB": info.hmb_preferred_4kib,
        "powerStateCount": info.power_state_count,
        "commandEffectsLogSupported": info.command_effects_log_supported,
        "vendorNonzeroByteCount": info.vendor_nonzero_byte_count,
        "vendorRegionBytes": 1024,
        "securitySupported": oacs & 0x0001 != 0,
        "firmwareDownloadSupported": oacs & 0x0004 != 0,
        "deviceSelfTestSupported": oacs & 0x0010 != 0,
        "datasetManagementSupported": oncs & 0x0004 != 0,
        "writeZeroesSupported": oncs & 0x0008 != 0,
        "saveSelectSupported": oncs & 0x0010 != 0,
        "timestampSupported": oncs & 0x0040 != 0,
        "volatileWriteCachePresent": vwc & 0x01 != 0,
        "hardwareEncryption": hardware_encryption,
        "smiComponents": smi_components,
        "nvmeLogs": standard_logs,
        "nvmeDetail": nvme_detail,
        "bitlocker": bitlocker,
        "health": health
    }), payload))
}

/// A page of 4,096 bytes that came through the helper as numbers.
#[cfg(target_os = "linux")]
fn told_page(value: &Value) -> Result<Vec<u8>, String> {
    let page: Option<Vec<u8>> = value.as_array().and_then(|list| list.iter().map(|byte| byte.as_u64().and_then(|byte| u8::try_from(byte).ok())).collect());
    page.filter(|page| page.len() == 4096).ok_or_else(|| "The drive's page did not arrive complete.".to_string())
}

/// The helper's check with what the window knows about earlier presses, also those through a helper that is gone.
#[cfg(target_os = "linux")]
fn check_of_helper(token: &str, mut answer: Value) -> Result<(Value, Vec<u8>), String> {
    let mut result = answer["result"].take();
    if let Some(drive) = press::drive_behind(token) {
        result["smiComponents"] = press::with_earlier(&drive, result["smiComponents"].take());
    }
    Ok((result, told_page(&answer["page"])?))
}

#[tauri::command]
async fn ssid_read_controller(app: tauri::AppHandle, token: String) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (mut result, payload) = match with_rights("check", &token) {
            #[cfg(target_os = "linux")]
            Some(answer) => {
                check_of_helper(&token, answer?)?
            }
            _ => check_controller(&token)?,
        };
        result["savedComponents"] = json!(load_saved_components(&app, &payload));
        Ok(result)
    })
    .await
    .map_err(|_| "Controller read task failed.".to_string())?
}

/// One drive's Identify page with what the list says about it, for a capture that the window's own account saves.
#[cfg(target_os = "linux")]
fn captured_page(token: &str) -> Result<Value, String> {
    let _guard = READ_LOCK.lock().map_err(|_| "Capture is unavailable.".to_string())?;
    let identity = token_cache().lock().ok().and_then(|cache| lookup_token(&cache, token)).ok_or("Stale or unknown controller selection.")?;
    let (_, page) = read_and_revalidate(&identity)?;
    Ok(json!({"model": identity.model, "firmware": identity.firmware, "bus": identity.bus, "sizeBytes": identity.size_bytes, "pciController": identity.pci_controller, "page": page}))
}

#[tauri::command]
async fn ssid_capture_controller(
    token: String,
    submit: bool,
    app: tauri::AppHandle,
) -> Result<Value, String> {
    use tauri::Manager;
    let app_local_data_dir = app
        .path()
        .app_local_data_dir()
        .map_err(|_| "Unable to resolve the local application data directory.".to_string())?;
    tauri::async_runtime::spawn_blocking(move || {
        #[cfg(target_os = "linux")]
        let helped = with_rights("page", &token);
        #[cfg(not(target_os = "linux"))]
        let helped: Option<Result<Value, String>> = None;
        let _guard = READ_LOCK.lock().map_err(|_| "Capture is unavailable.".to_string())?;
        let (identity, info, payload) = match helped {
            #[cfg(target_os = "linux")]
            Some(answer) => {
                let row = answer?;
                let payload = told_page(&row["page"])?;
                let text = |key: &str| row_str(&row, key).unwrap_or_default();
                let identity = CachedIdentity {
                    disk_number: 0, model: text("model"), firmware: text("firmware"), pci_controller: text("pciController"), bus: text("bus"),
                    size_bytes: row["sizeBytes"].as_i64().unwrap_or(0), drive_letters: Vec::new(), private_id: String::new(), private_serial: String::new(), inner: None, adapter: None, seal: None,
                };
                (identity, parse_identify(&payload)?, payload)
            }
            _ => {
                let identity = {
                    let cache = token_cache().lock().map_err(|_| "Capture is unavailable.".to_string())?;
                    lookup_token(&cache, &token).ok_or_else(|| "Stale or unknown controller selection.".to_string())?
                };
                let (info, payload) = read_and_revalidate(&identity)?;
                (identity, info, payload)
            }
        };
        let (capture_id, path) = write_capture(
            &app_local_data_dir,
            CaptureInput {
                source_operation: "ssid_capture_controller",
                model: identity.model.clone(),
                firmware: identity.firmware.clone(),
                bus: identity.bus.clone(),
                size_bytes: identity.size_bytes,
                pci_controller: identity.pci_controller.clone(),
                info: Some(info.clone()),
                payload: Some(payload),
            },
        )?;
        let (queued, queue_status) = queue_summary(
            &app_local_data_dir,
            submit,
            &capture_id,
            &identity.model,
            &identity.firmware,
            identity.size_bytes,
            &identity.pci_controller,
            Some(&info),
        );
        Ok(json!({
            "ok": true,
            "captureId": capture_id,
            "path": path,
            "queued": queued,
            "queueStatus": queue_status,
            "identifyByteLength": 4096,
            "hasIdentifyPage": true,
            "sourceOperation": "ssid_capture_controller"
        }))
    })
    .await
    .map_err(|_| "Capture task failed.".to_string())?
}

#[tauri::command]
async fn ssid_capture_inventory(
    disk_number: u64,
    model: String,
    firmware: String,
    bus: String,
    size_bytes: i64,
    submit: bool,
    app: tauri::AppHandle,
) -> Result<Value, String> {
    use tauri::Manager;
    let app_local_data_dir = app
        .path()
        .app_local_data_dir()
        .map_err(|_| "Unable to resolve the local application data directory.".to_string())?;
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = READ_LOCK.lock().map_err(|_| "Capture is unavailable.".to_string())?;
                if bus.is_empty() || size_bytes <= 0 {
            return Err("Inventory-only capture requires a disk with a bus type and a positive size.".to_string());
        }
        let raw = run_fixed_inventory_raw()?;
        let disks = raw
            .get("disks")
            .and_then(Value::as_array)
            .ok_or_else(|| "Live inventory revalidation failed.".to_string())?;
        let mut matches: Vec<&Value> = disks
            .iter()
            .filter(|row| {
                row.get("diskNumber").and_then(Value::as_u64) == Some(disk_number)
                    && row_str(row, "model").as_deref() == Some(model.as_str())
                    && row_str(row, "firmware").as_deref() == Some(firmware.as_str())
                    && row_str(row, "bus").as_deref() == Some(bus.as_str())
                    && row.get("sizeBytes").and_then(Value::as_i64) == Some(size_bytes)
            })
            .collect();
        if matches.len() != 1 {
            return Err("The selected inventory row no longer matches a unique live inventory row.".to_string());
        }
        let row = matches.remove(0);
        let fresh_model = row_str(row, "model").unwrap_or_default();
        let fresh_firmware = row_str(row, "firmware").unwrap_or_default();
        let fresh_bus = row_str(row, "bus").unwrap_or_default();
        let fresh_size = row.get("sizeBytes").and_then(Value::as_i64).unwrap_or(0);
        let fresh_pci = row_str(row, "pciController").unwrap_or_default();
        let (capture_id, path) = write_capture(
            &app_local_data_dir,
            CaptureInput {
                source_operation: "ssid_capture_inventory",
                model: fresh_model.clone(),
                firmware: fresh_firmware.clone(),
                bus: fresh_bus.clone(),
                size_bytes: fresh_size,
                pci_controller: fresh_pci.clone(),
                info: None,
                payload: None,
            },
        )?;
        let (queued, queue_status) = queue_summary(
            &app_local_data_dir,
            submit,
            &capture_id,
            &fresh_model,
            &fresh_firmware,
            fresh_size,
            &fresh_pci,
            None,
        );
        Ok(json!({
            "ok": true,
            "captureId": capture_id,
            "path": path,
            "queued": queued,
            "queueStatus": queue_status,
            "identifyByteLength": 0,
            "hasIdentifyPage": false,
            "sourceOperation": "ssid_capture_inventory"
        }))
    })
    .await
    .map_err(|_| "Inventory capture task failed.".to_string())?
}

/// The page cannot start a download in Linux's web view, so SSID saves reports there itself.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn save_report(dir: &std::path::Path, name: &str, contents: &str) -> Result<std::path::PathBuf, String> {
    if contents.len() > 8 * 1024 * 1024 {
        return Err("Report exceeds 8 MiB limit.".to_string());
    }
    if !name.starts_with("SSID-") || name.contains("..") || name.contains('/') || name.contains('\\') {
        return Err("Invalid report filename.".to_string());
    }
    if !name.as_bytes().iter().all(|b| b.is_ascii_alphanumeric() || *b == b'.' || *b == b'_' || *b == b'-') {
        return Err("Invalid report filename.".to_string());
    }
    if !(name.ends_with(".json") || name.ends_with(".txt") || name.ends_with(".html")) {
        return Err("Invalid report extension.".to_string());
    }
    save_new_file(dir, name, contents.as_bytes())
}

/// A picture of the window, under a name SSID made.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn save_picture(dir: &std::path::Path, name: &str, png: &[u8]) -> Result<std::path::PathBuf, String> {
    if png.len() > 64 * 1024 * 1024 || !png.starts_with(&[0x89, b'P', b'N', b'G']) {
        return Err("This is not a picture.".to_string());
    }
    let plain = name.strip_prefix("SSID-").and_then(|rest| rest.strip_suffix(".png")).is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_digit() || byte == b'-'));
    if !plain {
        return Err("Invalid picture filename.".to_string());
    }
    save_new_file(dir, name, png)
}

/// Writes a file that only this account can read, and never over one that is there.
#[cfg(not(unix))]
#[allow(dead_code)]
fn save_new_file(dir: &std::path::Path, name: &str, contents: &[u8]) -> Result<std::path::PathBuf, String> {
    use std::io::Write;
    let held = folder::hold(dir)?;
    let mut file = held.create(name).map_err(|error| not_made(&error))?;
    let written = file.write_all(contents).and_then(|_| file.flush());
    drop(file);
    written.map_err(|_| {
        let _ = std::fs::remove_file(held.path().join(name));
        "The file could not be written.".to_string()
    })?;
    Ok(dir.join(name))
}

#[cfg(unix)]
fn at(folder: &std::fs::File, name: &std::ffi::CStr, flags: i32) -> std::io::Result<std::fs::File> {
    use std::os::fd::{AsRawFd, FromRawFd};
    // SAFETY: the name ends in zero, and a handle that is not negative is new and belongs to the file made here.
    let handle = unsafe { libc::openat(folder.as_raw_fd(), name.as_ptr(), flags | libc::O_CLOEXEC, 0o600 as libc::c_uint) };
    if handle < 0 { Err(std::io::Error::last_os_error()) } else { Ok(unsafe { std::fs::File::from_raw_fd(handle) }) }
}

/// Opens a folder. Root goes there step by step and follows only links that belong to root, so nobody else can lead it away.
#[cfg(unix)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn open_folder(dir: &std::path::Path) -> Result<std::fs::File, String> {
    let failed = |_| "The folder for reports could not be opened.".to_string();
    if unsafe { libc::geteuid() } == 0 { step_by_step(dir) } else { std::fs::File::open(dir) }.map_err(failed)
}

#[cfg(unix)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn step_by_step(dir: &std::path::Path) -> std::io::Result<std::fs::File> {
    use std::os::fd::AsRawFd;
    let mut folder = std::fs::File::open("/")?;
    for part in dir.components() {
        let name = match part {
            std::path::Component::RootDir => continue,
            std::path::Component::Normal(name) => std::ffi::CString::new(name.as_encoded_bytes())?,
            _ => return Err(std::io::ErrorKind::InvalidInput.into()),
        };
        folder = at(&folder, &name, libc::O_DIRECTORY | libc::O_NOFOLLOW).or_else(|error| {
            let mut info: libc::stat = unsafe { std::mem::zeroed() };
            // SAFETY: `info` is the structure this call fills.
            let known = unsafe { libc::fstatat(folder.as_raw_fd(), name.as_ptr(), &mut info, libc::AT_SYMLINK_NOFOLLOW) } == 0;
            // In a folder only root can change, nobody can swap the link after this look at it.
            let fixed = folder.metadata().is_ok_and(|folder| std::os::unix::fs::MetadataExt::uid(&folder) == 0 && std::os::unix::fs::MetadataExt::mode(&folder) & 0o022 == 0);
            if known && fixed && info.st_uid == 0 && info.st_mode & libc::S_IFMT == libc::S_IFLNK { at(&folder, &name, libc::O_DIRECTORY) } else { Err(error) }
        })?;
    }
    Ok(folder)
}

/// A folder in an open one, made when it is missing. Made by root, it gets the owner of the folder it is in.
#[cfg(unix)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn make_folder_in(folder: &std::fs::File, name: &str) -> Result<std::fs::File, String> {
    use std::os::{fd::AsRawFd, unix::fs::MetadataExt};
    let failed = |_: std::io::Error| "The folder for reports could not be made.".to_string();
    let entry = std::ffi::CString::new(name).map_err(|_| "Invalid folder name.".to_string())?;
    // SAFETY: the name ends in zero.
    let made = unsafe { libc::mkdirat(folder.as_raw_fd(), entry.as_ptr(), 0o700) } == 0;
    let inner = at(folder, &entry, libc::O_DIRECTORY | libc::O_NOFOLLOW).map_err(failed)?;
    if made && unsafe { libc::geteuid() } == 0 {
        let owner = folder.metadata().map_err(failed)?;
        std::os::unix::fs::fchown(&inner, Some(owner.uid()), Some(owner.gid())).map_err(failed)?;
    }
    Ok(inner)
}

/// The same on Linux. The folder is opened once and everything happens through that, so nobody can swap it in between.
#[cfg(unix)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn save_new_file(dir: &std::path::Path, name: &str, contents: &[u8]) -> Result<std::path::PathBuf, String> {
    use std::io::Write;
    use std::os::{fd::AsRawFd, unix::fs::MetadataExt};
    let root = unsafe { libc::geteuid() } == 0;
    let folder = open_folder(dir)?;
    let owner = folder.metadata().map_err(|_| "The folder for reports could not be opened.".to_string())?;
    let entry = std::ffi::CString::new(name).map_err(|_| "Invalid report filename.".to_string())?;
    let mut file = at(&folder, &entry, libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW).map_err(|error| not_made(&error))?;
    // Started with sudo, the file would belong to root. It gets the owner of its folder.
    let written = file.write_all(contents).and_then(|_| file.flush())
        .and_then(|_| if root { std::os::unix::fs::fchown(&file, Some(owner.uid()), Some(owner.gid())) } else { Ok(()) });
    written.map_err(|_| {
        unsafe { libc::unlinkat(folder.as_raw_fd(), entry.as_ptr(), 0) };
        "The file could not be written.".to_string()
    })?;
    Ok(dir.join(name))
}

#[allow(dead_code)]
fn not_made(error: &std::io::Error) -> String {
    if error.kind() == std::io::ErrorKind::AlreadyExists { "A file with this name is already there." } else { "The file could not be made." }.to_string()
}

/// The person's Downloads folder, or SSID's own folder on a system without one.
#[cfg(target_os = "linux")]
fn downloads_folder(app: &tauri::AppHandle) -> Result<std::path::PathBuf, String> {
    use tauri::Manager;
    // Root does not follow a link another account could have put there.
    let root = unsafe { libc::geteuid() } == 0;
    if let Some(dir) = app.path().download_dir().ok().filter(|dir| dir.is_dir() && (!root || open_folder(dir).is_ok())) {
        return Ok(dir);
    }
    let data = data_folder(app)?;
    let (above, name) = data.parent().zip(data.file_name().and_then(|name| name.to_str())).ok_or("The folder for reports could not be found.")?;
    make_folder_in(&make_folder_in(&open_folder(above)?, name)?, "reports")?;
    let dir = data.join("reports");
    Ok(dir)
}

/// Where the report was saved. The window on Windows saves reports as a download of its own.
#[tauri::command]
fn ssid_save_report(name: String, contents: String, app: tauri::AppHandle) -> Result<String, String> {
    #[cfg(target_os = "linux")]
    return save_report(&downloads_folder(&app)?, &name, &contents).map(|path| path.to_string_lossy().into_owned());
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (name, contents, app);
        Err("Report saving is only available on Linux.".to_string())
    }
}

#[tauri::command]
fn ssid_open_vlo_download(key: String) -> Result<(), String> {
    let url = match key.as_str() {
        "catalog" => "http://vlo.name:3000/ssdtool/",
        _ => return Err(format!("Unknown VLO download key: {key}")),
    };

    let program = if cfg!(windows) {
        let root = std::env::var("SystemRoot")
            .map_err(|_| "SystemRoot environment variable is not set".to_string())?;
        std::path::Path::new(&root).join("explorer.exe")
    } else if cfg!(unix) {
        std::path::PathBuf::from("/usr/bin/xdg-open")
    } else {
        return Err("The website cannot be opened on this system".to_string());
    };

    let mut child = Command::new(&program)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Failed to open VLO download: {e}"))?;

    std::thread::spawn(move || {
        let _ = child.wait();
    });

    Ok(())
}

fn ssid_tools_catalog() -> [(&'static str, &'static str, u64, &'static str); 53] {
    [
        ("asm_fw_reader", "asm_fw_reader.rar", 24442, "dffa12e05e4d40a876213919c8b9a48fffc9197d3d1e9398841ab030b76ae924"),
        ("ata_ident", "ata_ident.rar", 32111, "17dbe850376dd8ec825f388b3ad6624ee68f3827404a65559673b1961008b56f"),
        ("build-s10-flasher", "build-s10-flasher.rar", 1052117, "254f7b22f44b0dddf1aefa3e5ea4cfe822b78d0e50f4baccd564f0eb1496d87b"),
        ("idx_info", "idx_info.rar", 32292, "4a0e8f7cdd0413e3ea2579d11192651d2e9e3df3c6d7c125dda05329ec7e3c9d"),
        ("innogrit_nvme_flash_id", "innogrit_nvme_flash_id.rar", 34325, "d43bbbb13da6759a6e22f9e216538709123b542c79f30554880a5a7514797727"),
        ("jm_fid", "jm_fid.rar", 340174, "5dbbbaf1783edf8a89381bc8212a6adc74246c6de32e762ebe320fe76467a560"),
        ("jm_id", "jm_id.rar", 32112, "1e42c2079c0bf8f7350f9c76be2af51b48ce5fb4ee6bf3938a04daf2b9d765b5"),
        ("jms_fw_reader", "jms_fw_reader.rar", 21069, "ac205aaa09d6bb91b19b603841eab336cc593d2fe1360569901a0792b3b92c0b"),
        ("maxio_nvme_fid", "maxio_nvme_fid.rar", 43581, "79cb1d7cdfffcc3e05d2bbb15b3c5d201cb5b57c57b2199575b4b8e475c89c62"),
        ("mv1120_flash_id", "mv1120_flash_id.rar", 31938, "afef2f78654520d6badeba794398a8676b15c16f9ce344197b602ec993e62622"),
        ("mv1160_flash_id", "mv1160_flash_id.rar", 32630, "87b4848c4a078934650346dca599d47881d6a45a6ebac71732945415f85d3d64"),
        ("nvme-hmb", "nvme-hmb.rar", 15963, "25d89b16756a044eb9b8093cc7e240df5e958fef27cc2f458f8cfba4db6d901f"),
        ("nvme-se", "nvme-se.rar", 27274, "2bc936de768419813356fdafcc72c5e89f5cfccfc781029bfe158d17ccd48a26"),
        ("nvme_smart_log", "nvme_smart_log.rar", 27370, "0a990df8b88434a5bf1dcfd7bcd3a2e3964d9e81612edf7e7bdc8a3724512b77"),
        ("parpage", "parpage.rar", 20651, "b20084e6a4eb357a0e8bb553c2ca0687e190e9f0706c44f7b4c97ae72cb7f6b7"),
        ("parpg", "parpg.rar", 26716, "8902be546542e55425fcf374fda17c035d6a61987eb92c0bc60fac413e074e28"),
        ("phison_e7_flash_id", "phison_e7_flash_id.rar", 55724, "00b69f3272c78a7ca90711b652e6333673ba2d290e05757839af3e45c8e23d81"),
        ("phison_flash_id", "phison_flash_id.rar", 63914, "c1031e8d10299a273be1794f62800abd7d956dc6d2dd6cd31def9d5d3a04f80a"),
        ("phison_fw_info", "phison_fw_info.rar", 17821, "55b6fdb454584b711eb3052f6e6759c911d2ec0f8972b8c408eb080cb43c9836"),
        ("phison_load_cfg_smart_s11", "phison_load_cfg_smart_s11.rar", 26312, "491bb84ab1367fa501732f7748998831b1ccbc20199095223e4cbe6706ce0eba"),
        ("phison_nvme_flash_id", "phison_nvme_flash_id.rar", 632178, "adf46ff6a8a0660838679c3d1cdde05f0dc06fd43e44fab34f0f7a85e44eded0"),
        ("phison_nvme_flash_id2", "phison_nvme_flash_id2.rar", 1098180, "31925b1690d8a37c160594518173f7008fe629472a547e3b71238e49170e882f"),
        ("phison_s12_flash_id", "phison_s12_flash_id.rar", 49235, "99f322956579ef240fe44d4e566a677c2383420ffc812ac125162d84f4f900d3"),
        ("phison_upd_smart", "phison_upd_smart.rar", 22922, "748eea38687d35b18f85e2047f5ecfe62453f9e17484a8039764e7bb75b1d59a"),
        ("phison_usb_pssd_flash_id", "phison_usb_pssd_flash_id.rar", 35036, "db71208fddb5912bc84dfb980e7b3ad3fbac8256c192f598dc51ba5540edef9c"),
        ("repair1120", "repair1120.rar", 23704, "65776216cbe386d54879f47e86a1e339e7fd98b488a9d15d53467aa3b51f22fe"),
        ("repairs10", "repairs10.rar", 21752, "1770dfdb3a86fa505aff5d64bda00151aea3fcd9640e1cc12f84fbb18cd6e873"),
        ("repairs11", "repairs11.rar", 17907, "e31530233aebd483d5b64a57dbb3909c799aa30fb4353b27aa27ccf78b0a36a6"),
        ("rr140209", "rr140209.rar", 24018, "b56e486fab0cf7192c6e3ce0fb505659b78300005f2fa2e89a5a560a6fcf968e"),
        ("rr200830", "rr200830.rar", 28327, "92ea3e1a961259b63fd840fc561073825e5521a143e8053c4a77a1c94f932799"),
        ("rtl_flash_id", "rtl_flash_id.rar", 32369, "c8abe5b9c9cb9c0c00ae47b33a3cd1c224ca12c7e8fb5be931f695ffe1609561"),
        ("rtl_nvme_flash_id", "rtl_nvme_flash_id.rar", 31910, "117215fcbcd21c73b993a1975ea87c0f94e2b6551025e5ea261e966aec8324f7"),
        ("s11-flasher", "s11-flasher.rar", 1901414, "fcf0ba2d52f7716ddb48b09543dacead43f88613427ef060f8d922bbed9fdec0"),
        ("s11_unlocker", "s11_unlocker.rar", 802804, "534ee88c9d1fed23deba418fec3ab35cc4e4835bc9d1510b6a61c11877bd82b3"),
        ("s9-fixed", "s9-fixed.rar", 63284, "29c5fe9d7bc385265dd86f771cbaa1f0f9681379765df23c919fdd4a84b79e94"),
        ("sf_cdu_decoder", "sf_cdu_decoder.rar", 18731, "794a0b8d58725059bfd0c0c061669f81f546b885af97f425bc402005a090561d"),
        ("sf_diagkey_reset", "sf_diagkey_reset.rar", 22001, "4c2165a7fede09d0d4eaa75536030950e101553f13d98c0a7dad1b30b2797384"),
        ("sf_flash_id", "sf_flash_id.rar", 21565, "925f753ee4773b02e5c8bb37a8fe40c5b0b09e1a7a75076d0145097891ae762d"),
        ("sf_flash_id_rommode", "sf_flash_id_rommode.rar", 276718, "2562f4d50ac3a8d149e2c7e34dc721d5f554b8dbcb9c6262bc0689972e194884"),
        ("sf_info", "sf_info.rar", 48212, "cd0e2204bb53aff6dc020c96a5750d2ad29fde98b1622e09bb9190f3c3585655"),
        ("sf_info_res", "sf_info_res.rar", 41881, "d6b1c69e304cab49bb324f225ee2446d67e01429b802a81a940f1aac3bb891cd"),
        ("sf_intel_smart_aa_e8_no_treshold", "sf_intel_smart_aa_e8_no_treshold.rar", 23501, "226243e5de407872d5682361c01b596cf55ec4859395e596c3cd108a6ca792c8"),
        ("sf_load_cfg", "sf_load_cfg.rar", 22152, "8796b3c42d12c020a9e78fafd07e9ce7128bdab179dbbe06482bf4debdcc909a"),
        ("sf_pm", "sf_pm.rar", 21807, "ad5ca9daa04dbaec2ebd09b881485d0f9f04b7d257e6bf3f889c16372272de6c"),
        ("sf_sata_mode", "sf_sata_mode.rar", 21265, "e4a11f8a12985c2565bb81e7a6dcac96370c9684a3d22ee8c26a0779caeb54d4"),
        ("sf_upd_cfg", "sf_upd_cfg.rar", 23695, "474d5f33e345659ed175d7d95d9e449017fca922da36314d1d4857839eea5985"),
        ("sg_flash_id", "sg_flash_id.rar", 29699, "892fffd84049184a6ccf655923863eb520fddec804102a3f7167dce04e31a0e0"),
        ("smi_flash_id", "smi_flash_id.rar", 94123, "b9cc119c52f9dfe893b3388efe2663b9f8f78ab652b20981a6d6a68cbba7e034"),
        ("smi_nvme_drv", "smi_nvme_drv.rar", 143151, "8cddcd3d9772105ea11dab30e2f5f001fc00b8c27c09004a2725604a9d943aab"),
        ("smi_nvme_flash_id", "smi_nvme_flash_id.rar", 42198, "f20531cbba5ef1af83a62f8e50bf2c54d54888f2c8ba0a0b19b1e422ca3ee831"),
        ("smi_pssd_flash_id", "smi_pssd_flash_id.rar", 31071, "c5942408cb0b6e158fe7dc101fe0e2054c09df2ac8fb8317a49db23f864db5e1"),
        ("tenafe_nvme_flash_id", "tenafe_nvme_flash_id.rar", 38544, "3869962bf423ca1e6026b914d8c26e4c7560f43f95df51ad5e0daa9926997672"),
        ("trim_info", "trim_info.rar", 25570, "beb3f979b08686ada7e1d7899d16f29c62e23d92b059321f1d0f449e2e295e9d"),
    ]
}

fn ssid_tools_find<'a>(key: &str, catalog: &'a [(&'static str, &'static str, u64, &'static str)]) -> Option<&'a (&'static str, &'static str, u64, &'static str)> {
    catalog.iter().find(|entry| entry.0 == key)
}

fn ssid_tools_is_link_or_junction(path: &std::path::Path) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(path) else { return true };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.is_symlink() || (meta.file_attributes() & 0x400) != 0
    }
    #[cfg(not(windows))]
    {
        meta.is_symlink()
    }
}

fn ssid_tools_run_quiet(mut cmd: std::process::Command) -> Result<std::process::Output, String> {
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd.output().map_err(|_| "helper failed".to_string())
}

fn ssid_tools_hash(path: &std::path::Path) -> Result<String, String> {
    #[cfg(windows)]
    {
        let root = std::env::var("SystemRoot").map_err(|_| "invalid system root".to_string())?;
        let certutil = std::path::Path::new(&root).join("System32").join("certutil.exe");
        let mut cmd = Command::new(certutil);
        cmd.arg("-hashfile").arg(path).arg("SHA256");
        let out = ssid_tools_run_quiet(cmd)?;
        if !out.status.success() { return Err("hash failed".to_string()); }
        let text = String::from_utf8_lossy(&out.stdout);
        for token in text.split(|c: char| !c.is_ascii_hexdigit()) {
            if token.len() == 64 { return Ok(token.to_ascii_lowercase()); }
        }
        Err("hash failed".to_string())
    }
    #[cfg(not(windows))]
    {
        let mut cmd = Command::new("/usr/bin/sha256sum");
        cmd.arg(path);
        let out = ssid_tools_run_quiet(cmd)?;
        if !out.status.success() { return Err("hash failed".to_string()); }
        let text = String::from_utf8_lossy(&out.stdout);
        let digest = text.split_whitespace().next().ok_or_else(|| "hash failed".to_string())?;
        if digest.len() != 64 || !digest.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err("hash failed".to_string());
        }
        Ok(digest.to_ascii_lowercase())
    }
}

fn ssid_tools_status(dir: &std::path::Path, entry: &(&str, &str, u64, &str)) -> &'static str {
    let path = dir.join(entry.1);
    let Ok(meta) = std::fs::symlink_metadata(&path) else { return "absent"; };
    if ssid_tools_is_link_or_junction(&path) || !meta.is_file() { return "changed"; }
    if meta.len() != entry.2 { return "changed"; }
    match ssid_tools_hash(&path) {
        Ok(digest) if digest == entry.3 => "verified",
        _ => "changed",
    }
}

fn ssid_tools_curl_path() -> Result<std::path::PathBuf, String> {
    #[cfg(windows)]
    {
        let root = std::env::var("SystemRoot").map_err(|_| "invalid system root".to_string())?;
        let path = std::path::Path::new(&root).join("System32").join("curl.exe");
        if path.is_file() { Ok(path) } else { Err("curl unavailable".to_string()) }
    }
    #[cfg(not(windows))]
    {
        let path = std::path::PathBuf::from("/usr/bin/curl");
        if path.is_file() { Ok(path) } else { Err("curl unavailable".to_string()) }
    }
}

fn ssid_tools_fetch_chunk(curl: &std::path::Path, url: &str, start: u64, end: u64) -> Result<Vec<u8>, String> {
    let mut last_err = String::from("download failed");
    for _ in 0..8 {
        let mut cmd = Command::new(curl);
        cmd.arg("-q").arg("-fsS").arg("--max-filesize").arg("32000")
            .arg("--connect-timeout").arg("15").arg("--max-time").arg("25")
            .arg("--range").arg(format!("{start}-{end}")).arg("-o").arg("-").arg(url);
        let out = ssid_tools_run_quiet(cmd);
        match out {
            Ok(out) if out.status.success() && out.stdout.len() as u64 == end - start + 1 => return Ok(out.stdout),
            Ok(_) => last_err = "download failed".to_string(),
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}

/// Bytes fetched and total bytes of the running download. Both are zero when nothing is downloading.
static TOOL_PROGRESS: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];

#[tauri::command]
fn ssid_tool_progress() -> [u64; 2] {
    [TOOL_PROGRESS[0].load(Ordering::Relaxed), TOOL_PROGRESS[1].load(Ordering::Relaxed)]
}
fn ssid_tools_download(dir: &std::path::Path, entry: &(&str, &str, u64, &str)) -> Result<(), String> {
    if ssid_tools_status(dir, entry) == "verified" { return Ok(()); }
    if ssid_tools_status(dir, entry) == "changed" { return Err("existing file does not match reference".to_string()); }
    let curl = ssid_tools_curl_path()?;
    let final_path = dir.join(entry.1);
    if std::fs::symlink_metadata(&final_path).is_ok() { return Err("existing file does not match reference".to_string()); }
    let temp_path = dir.join(format!(
        ".{}.{}.{}.download.tmp",
        entry.0,
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0)
    ));
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&temp_path)
        .map_err(|_| "download failed".to_string())?;
    

    let url = format!("http://vlo.name:3000/tmph/{}", entry.1);
    let result: Result<(), String> = (|| {
        let mut start = 0u64;
        TOOL_PROGRESS[0].store(0, Ordering::Relaxed);
        TOOL_PROGRESS[1].store(entry.2, Ordering::Relaxed);
        while start < entry.2 {
            let end = std::cmp::min(start + 30000, entry.2) - 1;
            let chunk = ssid_tools_fetch_chunk(&curl, &url, start, end)?;
            use std::io::Write;
            file.write_all(&chunk).map_err(|_| "download failed".to_string())?;
            start = end + 1;
            TOOL_PROGRESS[0].store(start, Ordering::Relaxed);
        }
        Ok(())
    })();
    TOOL_PROGRESS[1].store(0, Ordering::Relaxed);
    drop(file);
    if result.is_err() { let _ = std::fs::remove_file(&temp_path); return result; }
    let Some(parent) = final_path.parent() else {
        if let Ok(m) = std::fs::symlink_metadata(&temp_path) {
            if m.is_file() && !m.file_type().is_symlink() {
                let _ = std::fs::remove_file(&temp_path);
            }
        }
        return Err("download verification failed".to_string());
    };
    if ssid_tools_is_link_or_junction(parent) || ssid_tools_is_link_or_junction(&temp_path) {
        if let Ok(m) = std::fs::symlink_metadata(&temp_path) {
            if m.is_file() && !m.file_type().is_symlink() {
                let _ = std::fs::remove_file(&temp_path);
            }
        }
        return Err("download verification failed".to_string());
    }
    let verified = match std::fs::symlink_metadata(&temp_path) {
        Ok(m) => m.is_file() && !m.file_type().is_symlink() && m.len() == entry.2,
        Err(_) => false,
    } && ssid_tools_hash(&temp_path).map(|d| d == entry.3).unwrap_or(false);
    if !verified {
        if let Ok(m) = std::fs::symlink_metadata(&temp_path) {
            if m.is_file() && !m.file_type().is_symlink() {
                let _ = std::fs::remove_file(&temp_path);
            }
        }
        return Err("download verification failed".to_string());
    }
    if ssid_tools_is_link_or_junction(parent) || ssid_tools_is_link_or_junction(&temp_path) {
        if let Ok(m) = std::fs::symlink_metadata(&temp_path) {
            if m.is_file() && !m.file_type().is_symlink() {
                let _ = std::fs::remove_file(&temp_path);
            }
        }
        return Err("publish failed".to_string());
    }
    if std::fs::hard_link(&temp_path, &final_path).is_err() {
        if let Ok(m) = std::fs::symlink_metadata(&temp_path) {
            if m.is_file() && !m.file_type().is_symlink() {
                let _ = std::fs::remove_file(&temp_path);
            }
        }
        return Err("publish failed".to_string());
    }
    if let Ok(m) = std::fs::symlink_metadata(&temp_path) {
        if m.is_file() && !m.file_type().is_symlink() {
            let _ = std::fs::remove_file(&temp_path);
        }
    }
    Ok(())
}

fn ssid_tools_open_folder(dir: &std::path::Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let root = std::env::var("SystemRoot").map_err(|_| "invalid system root".to_string())?;
        let explorer = std::path::Path::new(&root).join("explorer.exe");
        if !explorer.is_file() { return Err("folder open failed".to_string()); }
        let mut cmd = Command::new(explorer);
        cmd.arg(dir);
        cmd.creation_flags(0x08000000);
        let mut child = cmd.spawn().map_err(|_| "folder open failed".to_string())?;
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    }
    #[cfg(not(windows))]
    {
        if !std::path::Path::new("/usr/bin/xdg-open").is_file() { return Err("folder open failed".to_string()); }
        let mut child = Command::new("/usr/bin/xdg-open").arg(dir).spawn().map_err(|_| "folder open failed".to_string())?;
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    }
}

fn ssid_tools_unique_name(prefix: &str) -> String {
    let nanos = match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => d.as_nanos(),
        Err(_) => 0,
    };
    format!("{}-{}-{}", prefix, std::process::id(), nanos)
}
fn ssid_tools_restore_from_quarantine(quarantine_dir: &std::path::Path, moved_path: &std::path::Path, source: &std::path::Path) -> bool {
    if ssid_tools_is_link_or_junction(quarantine_dir) || ssid_tools_is_link_or_junction(moved_path) {
        return false;
    }
    if std::fs::symlink_metadata(source).is_ok() {
        return false;
    }
    match std::fs::symlink_metadata(moved_path) {
        Ok(m) if m.is_file() && !m.file_type().is_symlink() => {}
        _ => return false,
    }
    if std::fs::hard_link(moved_path, source).is_err() {
        return false;
    }
    if std::fs::remove_file(moved_path).is_err() {
        return false;
    }
    let _ = std::fs::remove_dir(quarantine_dir);
    true
}
fn ssid_tools_ensure_vlo_dir(base: &std::path::Path) -> Result<std::path::PathBuf, String> {
    if ssid_tools_is_link_or_junction(base) {
        return Err("tool folder unavailable".to_string());
    }
    match std::fs::symlink_metadata(base) {
        Ok(m) if m.is_dir() && !m.file_type().is_symlink() => {}
        _ => return Err("tool folder unavailable".to_string()),
    }
    let dir = base.join("vlo-tools");
    match std::fs::symlink_metadata(&dir) {
        Ok(m) => {
            if !m.is_dir() || m.file_type().is_symlink() || ssid_tools_is_link_or_junction(&dir) {
                return Err("tool folder unavailable".to_string());
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            std::fs::create_dir(&dir).map_err(|_| "tool folder unavailable".to_string())?;
            match std::fs::symlink_metadata(&dir) {
                Ok(m) if m.is_dir() && !m.file_type().is_symlink() && !ssid_tools_is_link_or_junction(&dir) => {}
                _ => return Err("tool folder unavailable".to_string()),
            }
        }
        Err(_) => return Err("tool folder unavailable".to_string()),
    }
    let canonical_base = std::fs::canonicalize(base).map_err(|_| "tool folder unavailable".to_string())?;
    let canonical_dir = std::fs::canonicalize(&dir).map_err(|_| "tool folder unavailable".to_string())?;
    if canonical_dir.parent() != Some(canonical_base.as_path()) || canonical_dir.file_name() != Some(std::ffi::OsStr::new("vlo-tools")) {
        return Err("tool folder unavailable".to_string());
    }
    Ok(dir)
}
/// True in the edition that neither downloads nor starts VLO's tools. It opens VLO's page and imports the reports people make themselves.
const VLO_PAGE_ONLY: bool = cfg!(feature = "vlo-page-only");
const VLO_PAGE_ONLY_NOTE: &str = "This edition of SSID opens VLO's page and does not download or start VLO's tools.";

#[tauri::command]
fn ssid_vlo_page_only() -> bool {
    VLO_PAGE_ONLY
}

fn ssid_tools_work(app: tauri::AppHandle, action: String, key: String) -> Result<Value, String> {
    if VLO_PAGE_ONLY && action == "download" { return Err(VLO_PAGE_ONLY_NOTE.to_string()); }
    use tauri::Manager;
    let base = app.path().app_local_data_dir().map_err(|_| "app data unavailable".to_string())?;
    let mut dir = ssid_tools_ensure_vlo_dir(&base)?;
    let capture = base.join("captures");
    let inbox = base.join("decode-inbox");
    let catalog = ssid_tools_catalog();
    match action.as_str() {
        "folder" => {
            if !key.is_empty() { return Err("invalid folder request".to_string()); }
            dir = ssid_tools_ensure_vlo_dir(&base)?;
            ssid_tools_open_folder(&dir)?;
        }
        "download" => {
            dir = ssid_tools_ensure_vlo_dir(&base)?;
            let Some(entry) = ssid_tools_find(&key, &catalog) else { return Err("unknown tool".to_string()); };
            ssid_tools_download(&dir, entry)?;
        }
        "remove" => {
            let Some(entry) = ssid_tools_find(&key, &catalog) else { return Err("unknown tool".to_string()); };
            dir = ssid_tools_ensure_vlo_dir(&base)?;
            if ssid_tools_status(&dir, entry) != "verified" { return Err("only a verified tool can be removed".to_string()); }
            if ssid_tools_is_link_or_junction(&dir) { return Err("remove failed".to_string()); }
            let source = dir.join(entry.1);
            match std::fs::symlink_metadata(&source) {
                Ok(m) if m.is_file() && !m.file_type().is_symlink() && !ssid_tools_is_link_or_junction(&source) => {}
                _ => return Err("remove failed".to_string()),
            }
            let mut quarantine_dir = dir.join(ssid_tools_unique_name("quarantine"));
            let mut created = false;
            for _ in 0..5 {
                if std::fs::create_dir(&quarantine_dir).is_ok() {
                    created = true;
                    break;
                }
                quarantine_dir = dir.join(ssid_tools_unique_name("quarantine"));
            }
            if !created { return Err("remove failed".to_string()); }
            if ssid_tools_is_link_or_junction(&quarantine_dir) {
                let _ = std::fs::remove_dir(&quarantine_dir);
                return Err("remove failed".to_string());
            }
            if std::fs::rename(&source, quarantine_dir.join(entry.1)).is_err() {
                let _ = std::fs::remove_dir(&quarantine_dir);
                return Err("remove failed".to_string());
            }
            let moved_path = quarantine_dir.join(entry.1);
            if ssid_tools_is_link_or_junction(&dir) || ssid_tools_is_link_or_junction(&quarantine_dir) || ssid_tools_status(&quarantine_dir, entry) != "verified" {
                if ssid_tools_restore_from_quarantine(&quarantine_dir, &moved_path, &source) {
                    return Err("tool changed during removal".to_string());
                }
                return Err("remove failed".to_string());
            }
            if std::fs::remove_file(&moved_path).is_err() {
                if ssid_tools_restore_from_quarantine(&quarantine_dir, &moved_path, &source) {
                    return Err("remove failed".to_string());
                }
                return Err("remove failed".to_string());
            }
            let _ = std::fs::remove_dir(&quarantine_dir);
        }
        "list" => {
            if !key.is_empty() { return Err("invalid list request".to_string()); }
            dir = ssid_tools_ensure_vlo_dir(&base)?;
        }
        _ => return Err("invalid action".to_string()),
    }
    dir = ssid_tools_ensure_vlo_dir(&base)?;
    let items: Vec<Value> = catalog.iter().map(|entry| {
        json!({
            "key": entry.0,
            "file": entry.1,
            "size": entry.2,
            "sha256": entry.3,
            "status": ssid_tools_status(&dir, entry),
        })
    }).collect();
    Ok(json!({
        "directory": dir.to_string_lossy(),
        "captureDirectory": capture.to_string_lossy(),
        "inboxDirectory": inbox.to_string_lossy(),
        "items": items,
    }))
}

#[tauri::command]
async fn ssid_tools(app: tauri::AppHandle, action: String, key: String) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        static LOCK: Mutex<()> = Mutex::new(());
        let _guard = LOCK.lock().map_err(|_| "tool operation busy".to_string())?;
        ssid_tools_work(app, action, key)
    }).await.map_err(|_| "tool operation failed".to_string())?
}

#[cfg(windows)]
#[link(name = "shell32")]
extern "system" {
    fn IsUserAnAdmin() -> i32;
    fn ShellExecuteW(window: *mut c_void, verb: *const u16, file: *const u16, parameters: *const u16, directory: *const u16, show: i32) -> isize;
}

#[tauri::command]
fn ssid_is_admin() -> bool {
    #[cfg(windows)]
    { unsafe { IsUserAnAdmin() != 0 } }
    #[cfg(target_os = "linux")]
    { linux_helper::is_running() || unsafe { libc::geteuid() == 0 } }
    #[cfg(all(not(windows), not(target_os = "linux")))]
    { false }
}

/// On Windows this starts a second copy of SSID as administrator and closes this one. On Linux this window stays, and a
/// helper gets the rights. The system asks first on both.
#[tauri::command]
async fn ssid_restart_as_admin(app: tauri::AppHandle) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let wide = |text: &std::ffi::OsStr| text.encode_wide().chain([0]).collect::<Vec<u16>>();
        let exe = env::current_exe().map_err(|_| "SSID could not restart.".to_string())?;
        let (verb, file) = (wide("runas".as_ref()), wide(exe.as_os_str()));
        let none = std::ptr::null();
        let started = unsafe { ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), file.as_ptr(), none, none, 1) };
        if started <= 32 { return Err("SSID was not restarted.".to_string()); }
        app.exit(0);
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        let _ = app;
        aside(linux_helper::start).await
    }
    #[cfg(all(not(windows), not(target_os = "linux")))]
    {
        let _ = app;
        Err("SSID cannot ask this system for administrator access.".to_string())
    }
}

/// The drive must still be the one that was chosen, and must not be the one Windows runs from.
#[cfg(windows)]
fn check_run_target(inventory: &Value, identity: &CachedIdentity) -> Result<(), String> {
    let disks = inventory.get("disks").and_then(Value::as_array).ok_or("Live inventory revalidation failed.")?;
    validate_snapshot(disks, identity)?;
    let row = disks.iter().find(|row| row_matches(row, identity)).ok_or("Live inventory revalidation failed.")?;
    if row.get("boot") != Some(&json!(false)) || row.get("system") != Some(&json!(false)) {
        return Err("Windows runs from this drive, so the tool is not used on it.".to_string());
    }
    Ok(())
}

#[cfg(windows)]
fn run_tool_on_drive(app: &tauri::AppHandle, token: &str, key: &str) -> Result<Value, String> {
    use tauri::Manager;
    let tool = tool_run::find(key).ok_or("SSID does not run this tool.")?;
    if !ssid_is_admin() { return Err("administrator-required".to_string()); }
    let _guard = READ_LOCK.lock().map_err(|_| "Another read is stuck. Restart SSID.".to_string())?;
    let identity = {
        let cache = token_cache().lock().map_err(|_| "Controller read is unavailable.".to_string())?;
        cache.get(token).cloned().ok_or("The drive list changed. Refresh drives and try again.")?
    };
    if !tool.reads(&identity.bus) { return Err("This tool is not used on this kind of drive.".to_string()); }
    let base = app.path().app_local_data_dir().map_err(|_| "app data unavailable".to_string())?;
    let tools = ssid_tools_ensure_vlo_dir(&base)?;
    let catalog = ssid_tools_catalog();
    let entry = ssid_tools_find(key, &catalog).ok_or("unknown tool")?;
    let (lock, dir) = tool_run::locked_folder(&tools.join(ssid_tools_unique_name(key)))?;
    // The archive is checked and unpacked inside the locked folder, so it cannot be swapped in between.
    let archive = dir.join(entry.1);
    let ready = tool_run::copy_verified(&tools.join(entry.1), &archive, entry.2, entry.3)
        .and_then(|_| tool_run::unpack(&archive, tool, &dir))
        .and_then(|_| std::fs::remove_file(&archive).map_err(|_| "The tool could not be unpacked.".to_string()))
        .and_then(|_| {
            if identity.bus != "NVMe" { return Ok(Vec::new()); }
            let (info, page) = read_identify_page(&identity)?;
            check_binding(&info, &identity).map(|_| page)
        })
        .and_then(|page| check_run_target(&run_fixed_identity_raw()?, &identity).map(|_| page));
    let page = match ready {
        Ok(page) => page,
        Err(error) => {
            drop(lock);
            let _ = std::fs::remove_dir_all(&dir);
            return Err(error);
        }
    };
    tool_run::launch(tool, &dir, identity.disk_number)?;
    let files = tool_run::collect(tool, &dir, &identity.model, &page)?;
    drop(lock);
    Ok(json!({"files": files, "readAt": captured_at_unix_seconds()}))
}

/// Unpacks a downloaded tool, runs it on the chosen drive and returns the files it saved.
#[tauri::command]
async fn ssid_tool_run(app: tauri::AppHandle, token: String, key: String) -> Result<Value, String> {
    if VLO_PAGE_ONLY { return Err(VLO_PAGE_ONLY_NOTE.to_string()); }
    #[cfg(windows)]
    {
        tauri::async_runtime::spawn_blocking(move || run_tool_on_drive(&app, &token, &key))
            .await
            .map_err(|_| "The tool run failed.".to_string())?
    }
    #[cfg(not(windows))]
    {
        let _ = (app, token, key);
        Err("VLO tools only run on Windows.".to_string())
    }
}

/// A PNG of this window's page as base64 text. The size may be taller than the window for a long page.
#[tauri::command]
async fn ssid_screenshot(window: tauri::WebviewWindow, width: u32, height: u32, whole: bool) -> Result<String, String> {
    #[cfg(windows)]
    {
        let _ = whole;
        use webview2_com::CallDevToolsProtocolMethodCompletedHandler;
        use windows_core::HSTRING;
        let failed = || "The picture could not be taken.".to_string();
        if !(200..=8000).contains(&width) || !(200..=20000).contains(&height) {
            return Err(failed());
        }
        let options = json!({"format": "png", "captureBeyondViewport": true, "clip": {"x": 0, "y": 0, "width": width, "height": height, "scale": 1}}).to_string();
        let (sender, receiver) = std::sync::mpsc::channel::<Option<String>>();
        window
            .with_webview(move |webview| {
                let done = sender.clone();
                let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |status, answer| {
                    let picture = status.ok().and_then(|_| serde_json::from_str::<Value>(&answer).ok()).and_then(|answer| answer["data"].as_str().map(str::to_string));
                    let _ = done.send(picture);
                    Ok(())
                }));
                let started = unsafe {
                    webview.controller().CoreWebView2().and_then(|page| page.CallDevToolsProtocolMethod(&HSTRING::from("Page.captureScreenshot"), &HSTRING::from(options), &handler))
                };
                if started.is_err() {
                    let _ = sender.send(None);
                }
            })
            .map_err(|_| failed())?;
        tauri::async_runtime::spawn_blocking(move || receiver.recv_timeout(std::time::Duration::from_secs(20)))
            .await
            .map_err(|_| failed())?
            .ok()
            .flatten()
            .ok_or_else(failed)
    }
    #[cfg(target_os = "linux")]
    {
        use base64::{engine::general_purpose::STANDARD, Engine};
        use webkit2gtk::{SnapshotOptions, SnapshotRegion, WebViewExt};
        let failed = || "The picture could not be taken.".to_string();
        if !(200..=8000).contains(&width) || !(200..=20000).contains(&height) {
            return Err(failed());
        }
        let (sender, receiver) = std::sync::mpsc::channel::<Option<Vec<u8>>>();
        window
            .with_webview(move |webview| {
                let region = if whole { SnapshotRegion::FullDocument } else { SnapshotRegion::Visible };
                webview.inner().snapshot(region, SnapshotOptions::NONE, None::<&webkit2gtk::gio::Cancellable>, move |picture| {
                    let mut png = Vec::new();
                    let written = picture.ok().and_then(|picture| picture.write_to_png(&mut png).ok());
                    let _ = sender.send(written.map(|_| png));
                });
            })
            .map_err(|_| failed())?;
        tauri::async_runtime::spawn_blocking(move || receiver.recv_timeout(std::time::Duration::from_secs(20)))
            .await
            .map_err(|_| failed())?
            .ok()
            .flatten()
            .map(|png| STANDARD.encode(png))
            .ok_or_else(failed)
    }
    #[cfg(all(not(windows), not(target_os = "linux")))]
    {
        let _ = (window, width, height, whole);
        Err("Pictures are taken on Windows and Linux only.".to_string())
    }
}

/// Where the picture was saved. The window on Windows saves pictures as a download of its own.
#[tauri::command]
fn ssid_save_picture(name: String, data: String, app: tauri::AppHandle) -> Result<String, String> {
    #[cfg(target_os = "linux")]
    {
        use base64::{engine::general_purpose::STANDARD, Engine};
        let png = STANDARD.decode(data).map_err(|_| "This is not a picture.".to_string())?;
        save_picture(&downloads_folder(&app)?, &name, &png).map(|path| path.to_string_lossy().into_owned())
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (name, data, app);
        Err("Picture saving is only available on Linux.".to_string())
    }
}

/// WebView2 cannot share its data folder between a normal and an administrator window,
/// so an administrator window keeps its own. The folder must stay writable for the user:
/// WebView2's browser process cannot use one that only administrators can change.
#[cfg(windows)]
fn separate_admin_webview_data(identifier: &str) {
    if !ssid_is_admin() { return; }
    if let Some(local) = env::var_os("LOCALAPPDATA") {
        env::set_var("WEBVIEW2_USER_DATA_FOLDER", std::path::Path::new(&local).join(identifier).join("webview-admin"));
    }
}

fn data_folder(app: &tauri::AppHandle) -> Result<std::path::PathBuf, String> {
    use tauri::Manager;
    app.path().app_local_data_dir().map_err(|_| "Unable to resolve the local application data directory.".to_string())
}

/// Runs work that touches files or waits for a server away from the window's own thread.
async fn aside<T: Send + 'static>(work: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work).await.map_err(|_| "SSID could not finish this.".to_string())?
}

/// When this copy was built, in seconds since 1970. Two builds can have the same version.
fn built_at() -> u64 {
    env!("SSID_BUILT").parse().unwrap_or(0)
}

#[tauri::command]
async fn ssid_settings(app: tauri::AppHandle) -> Result<Value, String> {
    let (dir, version) = (data_folder(&app)?, app.package_info().version.to_string());
    aside(move || Ok(json!({"settings": settings::load(&dir), "folder": dir.to_string_lossy(), "version": version, "built": built_at()}))).await
}

#[tauri::command]
async fn ssid_settings_change(app: tauri::AppHandle, changes: serde_json::Map<String, Value>) -> Result<Value, String> {
    let dir = data_folder(&app)?;
    aside(move || settings::change(&dir, &changes)).await
}

#[tauri::command]
async fn ssid_data_folder(app: tauri::AppHandle) -> Result<(), String> {
    let dir = data_folder(&app)?;
    aside(move || {
        let held = folder::hold(&dir)?;
        ssid_tools_open_folder(held.path())
    }).await
}

#[tauri::command]
async fn ssid_cell_servers(port: u16) -> Result<Value, String> {
    aside(move || Ok(cell::servers(port))).await
}

#[tauri::command]
async fn ssid_cell_send(app: tauri::AppHandle, id: String, server: String, port: u16, model: String, messages: Value, actions: bool) -> Result<(), String> {
    let dir = data_folder(&app)?;
    aside(move || cell::send(id, cell::Question { server, port, model, messages, actions }, settings::load(&dir), &dir)).await
}

/// The model files and llama.cpp programs on this computer, and what SSID's own server is doing.
#[tauri::command]
async fn ssid_cell_files(app: tauri::AppHandle) -> Result<Value, String> {
    let dir = data_folder(&app)?;
    aside(move || {
        let mut found = local::catalog(&local::places(&dir, settings::load(&dir)["cellFolder"].as_str().unwrap_or("")));
        found["program"] = json!(local::known_program(&dir));
        Ok(found)
    }).await
}

#[tauri::command]
fn ssid_cell_engine() -> Value {
    json!({"engine": engine::status(), "download": fetch::progress()})
}

#[tauri::command]
async fn ssid_cell_let_go() -> Result<(), String> {
    aside(|| { engine::let_go(); Ok(()) }).await
}

#[tauri::command]
async fn ssid_cell_download(app: tauri::AppHandle, which: String, url: String, program: bool) -> Result<(), String> {
    fetch::start(data_folder(&app)?, which, url, program)
}

#[tauri::command]
fn ssid_cell_download_cancel() {
    fetch::cancel();
}

/// Whether a cloud provider has a key, and where it comes from. The key itself is never sent to the page.
#[tauri::command]
async fn ssid_cell_key(app: tauri::AppHandle, provider: String) -> Result<Value, String> {
    let dir = data_folder(&app)?;
    aside(move || Ok(keys::status(&provider, settings::load(&dir)["cellUrl"].as_str().unwrap_or("")))).await
}

#[tauri::command]
async fn ssid_cell_key_set(app: tauri::AppHandle, provider: String, key: String, address: String) -> Result<Value, String> {
    let dir = data_folder(&app)?;
    aside(move || {
        // The key belongs to the address the person saw. It is refused when another one is saved by now.
        if provider == "custom" && cloud::origin(settings::load(&dir)["cellUrl"].as_str().unwrap_or(""))? != cloud::origin(&address)? {
            return Err("The address changed in the meantime. Save the key again.".to_string());
        }
        keys::set(&provider, &address, &key).map(|_| keys::status(&provider, &address))
    }).await
}

#[tauri::command]
async fn ssid_cell_cloud_models(app: tauri::AppHandle, provider: String) -> Result<Value, String> {
    let dir = data_folder(&app)?;
    aside(move || cloud::models(&provider, settings::load(&dir)["cellUrl"].as_str().unwrap_or(""))).await
}

/// Lets the person pick a model file, a llama.cpp program or a folder with models.
#[tauri::command]
async fn ssid_cell_pick(window: tauri::WebviewWindow, what: String) -> Result<Option<String>, String> {
    let dialog = rfd::AsyncFileDialog::new().set_parent(&window);
    let picked = match what.as_str() {
        "folder" => dialog.set_title("Folder with models").pick_folder().await,
        "program" => {
            let dialog = dialog.set_title("llama.cpp server program");
            if cfg!(windows) { dialog.add_filter("llama-server", &["exe"]) } else { dialog }.pick_file().await
        }
        "model" => dialog.set_title("Model file").add_filter("GGUF model", &["gguf"]).pick_file().await,
        _ => return Err("Nothing to pick.".to_string()),
    };
    let Some(path) = picked.map(|file| file.path().to_path_buf()) else { return Ok(None) };
    let fits = match what.as_str() { "folder" => true, "program" => local::is_program(&path), _ => local::is_model(&path) };
    if !local::on_a_local_disk(&path) {
        return Err("Pick something on a drive of this computer.".to_string());
    }
    if !fits {
        return Err(if what == "program" { "Pick the program named llama-server." } else { "This file cannot chat on its own. Pick a chat model." }.to_string());
    }
    Ok(Some(path.to_string_lossy().into_owned()))
}

/// Opens Cell in its own window, or brings it to the front.
#[tauri::command]
async fn ssid_cell_window(app: tauri::AppHandle, open: bool) -> Result<(), String> {
    use tauri::Manager;
    let failed = |_| "Cell's window could not be opened.".to_string();
    let window = match app.get_webview_window(desk::WINDOW) {
        Some(window) if !open => return window.close().map_err(failed),
        None if !open => return Ok(()),
        Some(window) => window,
        None => tauri::WebviewWindowBuilder::new(&app, desk::WINDOW, tauri::WebviewUrl::App("cell.html".into()))
            .title("Cell · SSID").inner_size(460.0, 720.0).min_inner_size(360.0, 480.0).build().map_err(failed)?,
    };
    let _ = window.unminimize();
    window.set_focus().map_err(failed)
}

/// Brings SSID's own window to the front, for a step the person approved in Cell's window.
#[tauri::command]
async fn ssid_cell_front(app: tauri::AppHandle) -> Result<(), String> {
    use tauri::Manager;
    let window = app.get_webview_window("main").ok_or("SSID's window is closed.")?;
    let _ = window.unminimize();
    window.set_focus().map_err(|_| "SSID's window did not come to the front.".to_string())
}

/// Hands something from one window to the other: what is on screen, the open chat, or a step the person approved.
#[tauri::command]
fn ssid_cell_put(name: String, value: Value) -> Result<(), String> {
    desk::put(&name, value)
}

#[tauri::command]
fn ssid_cell_take(app: tauri::AppHandle, name: String) -> Value {
    use tauri::Manager;
    json!({"value": desk::take(&name), "out": app.get_webview_window(desk::WINDOW).is_some()})
}

#[tauri::command]
fn ssid_cell_progress(id: String) -> Value {
    cell::progress(&id)
}

#[tauri::command]
fn ssid_cell_cancel() {
    cell::cancel();
}

#[tauri::command]
async fn ssid_cell_chats(app: tauri::AppHandle) -> Result<Value, String> {
    let dir = data_folder(&app)?;
    aside(move || Ok(settings::chats(&dir))).await
}

#[tauri::command]
async fn ssid_cell_save_chats(app: tauri::AppHandle, chats: Value) -> Result<(), String> {
    let dir = data_folder(&app)?;
    aside(move || settings::save_chats(&dir, &chats)).await
}

fn main() {
    // Before anything opens a window: this copy may have been started only to read for another one.
    #[cfg(target_os = "linux")]
    if env::args_os().nth(1).is_some_and(|argument| argument == linux_helper::ARGUMENT) {
        std::process::exit(linux_helper::run());
    }
    let context = tauri::generate_context!();
    #[cfg(windows)]
    separate_admin_webview_data(&context.config().identifier);
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            ssid_dispatch,
            ssid_tool_progress,
            ssid_live_inventory,
            ssid_health_now,
            ssid_ten_seconds,
            ssid_read_controller,
            ssid_read_on_press,
            makers::ssid_maker_reads,
            makers::ssid_maker_read,
            makers::ssid_save_maker_pages,
            makers::ssid_describe_file,
            ssid_check_progress,
            ssid_capture_controller,
            ssid_capture_inventory,
            ssid_save_report,
            ssid_save_picture,
            ssid_open_vlo_download,
            ssid_tools,
            ssid_is_admin,
            ssid_restart_as_admin,
            ssid_tool_run,
            ssid_vlo_page_only,
            ssid_screenshot,
            ssid_settings,
            ssid_settings_change,
            ssid_data_folder,
            ssid_cell_servers,
            ssid_cell_send,
            ssid_cell_progress,
            ssid_cell_cancel,
            ssid_cell_chats,
            ssid_cell_save_chats,
            ssid_cell_files,
            ssid_cell_engine,
            ssid_cell_let_go,
            ssid_cell_download,
            ssid_cell_download_cancel,
            ssid_cell_key,
            ssid_cell_key_set,
            ssid_cell_cloud_models,
            ssid_cell_pick,
            ssid_cell_window,
            ssid_cell_front,
            ssid_cell_put,
            ssid_cell_take
        ])
        .on_window_event(|window, event| {
            // Cell's own window has nothing to show without SSID, so it closes with it.
            if window.label() == "main" && matches!(event, tauri::WindowEvent::Destroyed) {
                tauri::Manager::app_handle(window).exit(0);
            }
        })
        .run(context)
        .expect("failed to run SSID desktop application");
}

#[cfg(test)]
mod tests {
    use super::phison::*;
    use super::*;
    use serde_json::json;

    fn row(private_id: &str, bus: &str) -> Value {
        json!({
            "diskNumber": 2, "model": "TEST NVME", "firmware": "FW1",
            "pciController": "1D97:144D", "health": "Healthy", "bus": bus,
            "sizeBytes": 1024, "driveLetters": ["C"], "boot": false,
            "system": false, "serialReported": false, "privateId": private_id, "privateSerial": "MADEUPSERIAL1"
        })
    }
    fn row_with_number(private_id: &str, bus: &str, disk_number: u64) -> Value {
        let mut value = row(private_id, bus);
        value["diskNumber"] = json!(disk_number);
        value
    }
    #[cfg(windows)]
    #[test]
    fn one_powershell_answers_every_query() {
        let ask = run_powershell_query_raw;
        assert_eq!(ask("[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)\n[pscustomobject]@{ name = [string][char]233; list = @(1, 2) } | ConvertTo-Json"), Ok(json!({"name": "\u{e9}", "list": [1, 2]})));
        assert!(ask("$ErrorActionPreference = 'Stop'\nGet-Item 'C:\\not here'").is_err());
        assert!(ask("$nothing = 1").is_err());
        assert_eq!(ask("$PID | ConvertTo-Json"), ask("$PID | ConvertTo-Json"));
        assert!(ask("exit 3").is_err());
        assert_eq!(ask("'back' | ConvertTo-Json"), Ok(json!("back")));
    }
    #[test]
    fn optional_features_are_only_asked_for_when_the_drive_has_them() {
        let mut page = vec![0u8; 4096];
        let ids = |page: &[u8]| detail_features(page).iter().map(|(id, _)| *id).collect::<Vec<_>>();
        assert_eq!(ids(&page), [1, 2, 4, 7, 8, 10, 11]);
        (page[525], page[265], page[272], page[520], page[322]) = (1, 1, 16, 0x40, 1);
        assert_eq!(ids(&page), [1, 2, 4, 6, 7, 8, 10, 11, 12, 13, 14, 16]);
        assert_eq!(detail_features(&page).iter().find(|(id, _)| *id == 12), Some(&(12, 256)));
    }
    #[cfg(windows)]
    #[test]
    fn a_tool_only_runs_on_the_chosen_drive_and_never_on_the_windows_drive() {
        let chosen = row("A", "NVMe");
        let (_, issued) = prepare_inventory(json!({"disks": [chosen.clone()]}), 1);
        let identity = issued.values().next().unwrap();
        assert!(check_run_target(&json!({"disks": [chosen.clone()]}), identity).is_ok());
        assert!(check_run_target(&json!({"disks": [row_with_number("A", "NVMe", 3)]}), identity).is_err());
        assert!(check_run_target(&json!({"disks": [row("B", "NVMe")]}), identity).is_err());
        assert!(check_run_target(&json!({"disks": []}), identity).is_err());
        for flag in ["boot", "system"] {
            for value in [json!(true), Value::Null] {
                let mut disk = chosen.clone();
                disk[flag] = value;
                assert!(check_run_target(&json!({"disks": [disk]}), identity).is_err());
            }
        }
    }
    fn synthetic_page() -> [u8; 4096] {
        let mut page = [0u8; 4096];
        page[0..2].copy_from_slice(&0x1D97u16.to_le_bytes());
        page[24..33].copy_from_slice(b"TEST NVME");
        page[64..67].copy_from_slice(b"FW1");
        page[78..80].copy_from_slice(&7u16.to_le_bytes());
        page[80..84].copy_from_slice(&0x0001_0203u32.to_le_bytes());
        page[261] = 0x02;
        page[263] = 3;
        page[272..276].copy_from_slice(&12u32.to_le_bytes());
        page[516..520].copy_from_slice(&2u32.to_le_bytes());
        page[3072] = 1;
        page[4095] = 9;
        page
    }
    macro_rules! page {
        ($name:literal) => {
            include_bytes!(concat!("../../../crates/drive-routes/fixtures/", $name, ".bin")).to_vec()
        };
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn two_parts_of_one_drive_get_their_own_disk_numbers() {
        assert_eq!(linux_nvme_disk_number("nvme1n1"), Some(1));
        assert_eq!(linux_nvme_disk_number("nvme1n2"), Some(1001));
        assert_eq!(linux_nvme_disk_number("nvme0n1"), Some(0));
        assert_eq!(linux_nvme_disk_number("sda"), None);
        assert_eq!(linux_nvme_disk_number("nvme1n0"), None);
        assert_eq!(linux_nsid(998_999), 999, "without the kernel's file the name decides");
    }

    #[test]
    fn linux_lists_a_disks_parts_as_windows_does() {
        let row = json!({"name": "nvme0n1", "type": "disk", "mountpoints": [null], "children": [
            {"name": "nvme0n1p1", "type": "part", "fstype": "vfat", "mountpoints": ["/boot/efi"]},
            {"name": "nvme0n1p2", "type": "part", "fstype": "crypto_LUKS", "fsver": "2", "mountpoints": [null], "children": [
                {"name": "root", "type": "crypt", "fstype": "ext4", "mountpoints": ["/", "/home", "/"]}]},
            {"name": "nvme0n1p3", "type": "part", "fstype": "BitLocker", "fsver": "2", "mountpoints": [null]}]});
        let mut parts = LinuxParts::default();
        linux_walk_node(&row, &mut parts);
        assert_eq!((parts.boot, parts.system, parts.mounts), (true, true, vec!["/boot/efi".to_string(), "/".into(), "/home".into()]));
        assert_eq!(json!(parts.encrypted), json!([{"volume": "nvme0n1p2", "kind": "LUKS2", "open": true}, {"volume": "nvme0n1p3", "kind": "BitLocker", "open": false}]));
        // The EFI partition alone makes a disk a system disk, but not the one Linux runs from.
        let mut parts = LinuxParts::default();
        linux_walk_node(&json!({"name": "sda", "children": [{"name": "sda1", "mountpoints": ["/efi"]}]}), &mut parts);
        assert_eq!((parts.boot, parts.system), (false, true));
        assert_eq!(["nvme", "sata", "usb", "sas", ""].map(linux_bus), ["NVMe", "SATA", "USB", "SAS", ""]);
    }
    #[test]
    fn mount_points_do_not_name_the_person() {
        for (path, shown) in [("/run/media/ann/Backup", "/run/media/…/Backup"), ("/run/media/ann", "/run/media/…"), ("/media/ann/My Disk/a", "/media/…/My Disk/a"), ("/home/ann", "/home/…"),
            ("/home/ann/data", "/home/…"), ("/home/COMPANY/ann", "/home/…"), ("/var/home/ann", "/var/home/…"), ("/var/run/media/ann/X", "/var/run/media/…/X"), ("/media/usb", "/media/usb"), ("/home", "/home"), ("/", "/"), ("/mnt/data", "/mnt/data"), ("[SWAP]", "[SWAP]")] {
            assert_eq!(linux_shown_mount(path), shown);
        }
    }
    #[test]
    fn a_report_is_saved_once_under_its_own_name() {
        let dir = folder::tests::scratch("reports");
        std::fs::create_dir_all(&dir).unwrap();
        let saved = save_report(&dir, "SSID-report-1.json", "{}").unwrap();
        assert_eq!((saved.clone(), std::fs::read_to_string(&saved).unwrap()), (dir.join("SSID-report-1.json"), "{}".to_string()));
        assert_eq!(save_report(&dir, "SSID-report-1.json", "other").unwrap_err(), "A file with this name is already there.");
        assert_eq!(std::fs::read_to_string(&saved).unwrap(), "{}");
        for name in ["report.json", "SSID-../a.json", "SSID-a/b.json", "SSID-a.exe", "SSID-a b.json"] {
            assert!(save_report(&dir, name, "").is_err(), "{name}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
    #[test]
    fn a_picture_is_saved_only_as_a_picture() {
        let dir = folder::tests::scratch("pictures");
        std::fs::create_dir_all(&dir).unwrap();
        let png = [0x89, b'P', b'N', b'G', 1, 2, 3];
        let saved = save_picture(&dir, "SSID-2026-12-25-120000.png", &png).unwrap();
        assert_eq!(std::fs::read(&saved).unwrap(), png);
        assert!(save_picture(&dir, "SSID-2026-12-25-120000.png", &png).is_err(), "never over one that is there");
        assert!(save_picture(&dir, "SSID-1.png", b"<html>").is_err());
        for name in ["SSID-.png", "SSID-../1.png", "SSID-1.png.sh", "a.png", "SSID-1.exe"] {
            assert!(save_picture(&dir, name, &png).is_err(), "{name}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn root_is_not_led_away_by_another_accounts_link() {
        let dir = std::fs::canonicalize(std::env::temp_dir()).unwrap().join(format!("ssid-steps-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("real/inner")).unwrap();
        std::os::unix::fs::symlink(dir.join("real"), dir.join("link")).unwrap();
        assert!(step_by_step(&dir.join("real/inner")).is_ok());
        if unsafe { libc::geteuid() } != 0 {
            assert!(step_by_step(&dir.join("link")).is_err() && step_by_step(&dir.join("link/inner")).is_err());
        }
        assert!(step_by_step(&dir.join("real/../real")).is_err() && step_by_step(&dir.join("none")).is_err());
        let folder = open_folder(&dir).unwrap();
        assert!(make_folder_in(&folder, "reports").is_ok() && make_folder_in(&folder, "reports").is_ok() && dir.join("reports").is_dir());
        assert!(make_folder_in(&folder, "link").is_err(), "a link in the folder's place is refused");
        std::fs::remove_dir_all(&dir).unwrap();
    }
    #[test]
    fn linux_health_comes_from_the_drives_own_page() {
        let mut page = vec![0u8; 512];
        (page[1], page[2], page[3]) = (0x37, 1, 100);
        let mut row = json!({"health": "Not checked"});
        linux_health(&mut row, page.clone());
        assert_eq!((&row["health"], &row["smart"]["temperatureC"]), (&json!("No critical warnings"), &json!(38)));
        page[0] = 4;
        linux_health(&mut row, page);
        assert_eq!(row["health"], json!("Critical warning"));
        let mut row = json!({"health": "Not checked"});
        linux_health(&mut row, vec![0; 512]);
        linux_health(&mut row, vec![0; 10]);
        assert_eq!(row, json!({"health": "Not checked"}));
    }

    /// What a made-up drive is asked for: page and length, in order.
    fn asked_logs(identify: &[u8], health: Result<Vec<u8>, String>) -> (Vec<(u32, usize)>, HashMap<&'static str, Result<Vec<u8>, String>>) {
        let mut asked = Vec::new();
        let logs = standard_logs(identify, |_| true, |id, length| {
            asked.push((id, length));
            if id == 2 { health.clone() } else { Ok(vec![id as u8; length]) }
        });
        (asked, logs.into_iter().collect())
    }
    #[test]
    fn the_error_log_is_read_only_as_far_as_the_drive_filled_it() {
        let identify = |slots: u8| { let mut page = vec![0u8; 4096]; page[262] = slots; page[261] = 0x0E; page };
        let health = |count: u128| { let mut page = vec![0u8; 512]; page[176..192].copy_from_slice(&count.to_le_bytes()); Ok(page) };
        let errors = |slots, count| asked_logs(&identify(slots), health(count)).0.into_iter().filter(|(id, _)| *id == 1).collect::<Vec<_>>();
        assert_eq!(errors(255, 0), [], "an empty log is not asked for");
        assert_eq!(errors(255, 1), [(1, 64)], "one entry of 256");
        assert_eq!(errors(3, 12_345), [(1, 256)], "the count runs on for the drive's whole life");
        assert_eq!((errors(255, 12_345), errors(255, u128::MAX)), (vec![(1, 4096)], vec![(1, 4096)]));
        let (asked, logs) = asked_logs(&identify(255), Err("refused".into()));
        assert!(asked.iter().all(|(id, _)| *id != 1) && logs["errors"].is_err(), "without its count nothing is assumed");
        assert_eq!(asked_logs(&identify(255), health(0)).1["errors"], Ok(vec![]));
    }
    #[test]
    fn only_a_drive_that_names_a_uuid_list_is_asked_for_it() {
        let mut page = vec![0u8; 4096];
        assert!(!has_uuid_list(&page));
        page[96..100].copy_from_slice(&(!(1u32 << 9)).to_le_bytes());
        assert!(!has_uuid_list(&page), "every other attribute is something else");
        page[96..100].copy_from_slice(&(1u32 << 9).to_le_bytes());
        assert!(has_uuid_list(&page));
    }
    #[test]
    fn every_log_is_one_command_from_its_start() {
        let mut identify = vec![0u8; 4096];
        (identify[256], identify[261], identify[262], identify[328]) = (0xFF, 0xFF, 0xFF, 7);
        let (asked, _) = asked_logs(&identify, Ok(vec![0xFF; 512]));
        assert_eq!(asked, [(2, 512), (1, 4096), (3, 512), (5, 4096), (6, 564), (0x81, 512), (0, 1024)]);
        for (id, length) in asked.into_iter().chain([(0xC6, 1024)]) {
            assert!(length <= 4096 && (id == 0xC6 || known_log(id, length)));
            let sent = drive_routes::Command::Log { id: id as u8, length }.submission();
            assert!(sent[44..64].iter().all(|byte| *byte == 0), "no offset for page {id:02X}h");
            assert_eq!(usize::from(u16::from_le_bytes([sent[42], sent[43]])) * 4 + 4, length);
        }
        assert!(!known_log(1, 0) && !known_log(1, 4160) && !known_log(7, 512) && !known_log(8, 512));
        assert!(drive_routes::frames::query_request(50, drive_routes::Command::Log { id: 1, length: 8192 }).is_none());
    }

    /// A drive with neither Sanitize nor the commands log is asked for neither, and offers no erase it does not have.
    #[test]
    fn the_fuzedrive_is_asked_only_for_what_it_has() {
        let identify = include_bytes!("../../../crates/drive-routes/fixtures/p200-identify.bin").to_vec();
        let logs: Vec<u32> = detail_logs(&identify).into_iter().map(|(_, id, _)| id).collect();
        assert_eq!(logs, [2, 3, 6]);
        let namespace = include_bytes!("../../../crates/drive-routes/fixtures/p200-namespace.bin").to_vec();
        let detail = ssid_service::dispatch_value(json!({"op": "nvme_detail", "identify": identify, "namespace": namespace}));
        let c = &detail["controller"];
        assert_eq!([&c["sanitizeCrypto"], &c["sanitizeBlock"], &c["sanitizeOverwrite"], &c["formatCrypto"], &c["formatAllNamespaces"]], [&json!(false); 5]);
        assert_eq!((&c["capacityBytes"], &c["unallocatedBytes"], &c["warningC"], &c["criticalC"]), (&json!("1550311612416"), &Value::Null, &json!(75), &json!(80)));
        assert_eq!(detail["namespace"]["sizeBlocks"], json!(3_027_952_368u64));
        assert_eq!(detail["namespace"]["readsAfterTrim"], "Zeroes");
    }

    #[test]
    fn a_page_gives_its_names_and_counts() {
        let info = parse_identify(&synthetic_page()).unwrap();
        assert_eq!((info.model.as_str(), info.firmware.as_str(), info.version.as_str()), ("TEST NVME", "FW1", "1.2.3"));
        assert_eq!((info.power_state_count, info.vendor_nonzero_byte_count, info.behind_controller), (4, 2, false));
        assert!(parse_identify(&[0; 512]).is_err());
    }
    /// The Samsung drive behind Intel RST: Windows puts "NVMe" in front of its name and lists the VMD controller's PCI ID.
    #[test]
    fn a_drive_behind_vmd_is_itself_in_the_list_and_in_the_check() {
        use drive_routes::{Driver, Route};
        let page = page!("980pro-identify");
        let mut listed = row_with_number("eui.0025380011223344", "NVMe", 0);
        for (key, value) in [("model", "NVMe Samsung SSD 980 PRO 2TB"), ("firmware", "5B2QGXA7"), ("pciController", "8086:9A0B")] {
            listed[key] = json!(value);
        }
        listed["currentLinkSpeed"] = json!(3);
        let (sanitized, cache) = prepare_inventory(json!({"disks": [listed]}), 3);
        let mut row = sanitized["disks"][0].clone();
        let identity = cache.values().next().unwrap();
        let mut info = parse_identify(&page).unwrap();
        assert!(check_binding(&info, identity).is_err(), "the PCI ID in front of the drive is only passed over when the driver hides the drive");
        info.behind_controller = true;
        assert!(check_binding(&info, identity).is_ok());
        info.model = "Samsung SSD 990 PRO 2TB".into();
        assert!(check_binding(&info, identity).is_err());

        let driver = Driver { service: "iaStorVD".into(), version: "19.2.0.1003".into(), pci: Some((0x8086, 0x9A0B)), hides_drive: true, ..Default::default() };
        describe_row(&mut row, &driver, Ok((Route::IntelRst, &page)), Some(Route::IntelRst));
        assert_eq!((&row["model"], &row["pciController"], &row["behindController"], &row["currentLinkSpeed"]), (&json!("Samsung SSD 980 PRO 2TB"), &Value::Null, &json!("8086:9A0B"), &Value::Null));
        assert_eq!((&row["driver"]["name"], &row["driver"]["route"], &row["driver"]["experimental"]), (&json!("Intel's RST driver"), &json!("Intel RST pass-through"), &json!(false)));
        let parts = ssid_service::dispatch_value(json!({"op": "components", "disk": row}));
        assert_eq!(parts["controller"], json!("Samsung (vendor-only evidence from the drive's own vendor ID 144D)"));

        // Without administrator rights the name is still right and the reason is there.
        row["model"] = json!("NVMe Samsung SSD 980 PRO 2TB");
        row["pciController"] = json!("8086:9A0B");
        describe_row(&mut row, &driver, Err("Intel's RST driver answers this only for an administrator."), Some(Route::DeviceQuery));
        assert_eq!((&row["model"], &row["driver"]["route"], &row["driver"]["reason"]), (&json!("Samsung SSD 980 PRO 2TB"), &json!("Windows storage query for the disk"), &json!("Intel's RST driver answers this only for an administrator.")));
    }
    /// The E18 in a Realtek enclosure: Windows shows the enclosure's name, a serial of zeros and firmware 1.00.
    fn enclosure_row() -> Value {
        let mut row = row_with_number("3000000000000004", "USB", 4);
        for (key, value) in [("model", json!("Sabrent SSD")), ("firmware", json!("1.00")), ("pciController", Value::Null), ("linuxDevice", json!("sdb"))] {
            row[key] = value;
        }
        row
    }
    #[test]
    fn a_drive_in_a_realtek_enclosure_is_checked_like_any_other() {
        use drive_routes::{bridge::Version, Driver, Route};
        let page = page!("rtl9210-identify");
        let driver = Driver { service: "UASPStor".into(), usb: Some((0x0BDA, 0x9210)), hides_drive: true, ..Default::default() };
        let list = |found: Result<(Route, &[u8]), &str>, version| {
            let (mut sanitized, mut issued) = prepare_inventory(json!({"disks": [enclosure_row()]}), 3);
            let row = &mut sanitized["disks"][0];
            describe_row(row, &driver, found, None);
            describe_bridge(row, &driver, found, version, "sdb".into(), &mut issued);
            (row.clone(), issued)
        };
        let (row, issued) = list(Ok((Route::RealtekFull, &page)), Some(Version(1, 32, 87)));
        assert_eq!((&row["model"], &row["firmware"], &row["runToken"]), (&json!("Example E18 2TB"), &json!("EXAMPLE1"), &Value::Null));
        assert_eq!(row["usbBridge"], json!({"maker": "Realtek", "firmware": "1.32.87", "completeCommands": true, "tooOld": false}));
        assert_eq!(row["driver"]["experimental"], json!(!cfg!(windows)));
        let identity = lookup_token(&issued, row["controllerToken"].as_str().unwrap()).unwrap();
        assert_eq!((identity.model.as_str(), identity.firmware.as_str()), ("Sabrent SSD", "1.00"), "the system's own names are kept to find the disk again");
        assert!(validate_snapshot(&[enclosure_row()], &identity).is_ok());
        let mut moved = enclosure_row();
        moved["linuxDevice"] = json!("sdc");
        assert!(validate_snapshot(&[moved], &identity).is_err(), "another device name is not this drive");
        assert_eq!(page_read_for(&identity), Some(PageRead::Phison));
        assert_eq!(health_logs(&issued, |_| true, |identity| { assert_eq!(identity.disk_number, 4); Ok(page!("rtl9210-health")) }).len(), 1);

        let info = parse_identify(&page).unwrap();
        assert!(check_binding(&info, &identity).is_ok());
        for change in [|info: &mut IdentifyInfo| info.serial = "55310000000000000002".into(), |info: &mut IdentifyInfo| info.firmware = "EXAMPLE9".into(), |info: &mut IdentifyInfo| info.vendor_id = 0x144D] {
            let mut other = info.clone();
            change(&mut other);
            assert!(check_binding(&other, &identity).is_err(), "another drive in the same enclosure");
        }

        // The short form gives name and health, but no way to the controller.
        let (row, issued) = list(Ok((Route::RealtekUsb, &page)), Some(Version(1, 25, 7)));
        assert_eq!((&row["model"], &row["usbBridge"]["firmware"], &row["usbBridge"]["completeCommands"], &row["usbBridge"]["tooOld"]), (&json!("Example E18 2TB"), &json!("1.25.7"), &json!(false), &json!(true)));
        assert!(row.get("controllerToken").is_none() && lookup_token(&issued, row["runToken"].as_str().unwrap()).is_none());
        let (row, _) = list(Ok((Route::RealtekFull, &page)), Some(Version(9, 34, 74)));
        assert_eq!(row["driver"]["experimental"], json!(true), "a newer chip was never tried");
        // A SATA drive in the same enclosure: the chip answers, no NVMe drive does.
        let (row, _) = list(Err("Microsoft's USB storage driver does not pass this request to the drive."), Some(Version(1, 32, 87)));
        assert_eq!((&row["firmware"], &row["driver"]["route"], &row["usbBridge"]["tooOld"]), (&json!("1.00"), &Value::Null, &json!(false)));
        assert!(row["runToken"].is_string());
        // An ASMedia gives the drive's own name and health, and no way to the controller.
        let driver = Driver { usb: Some((0x0781, 0x55A8)), ..driver.clone() };
        let (mut sanitized, mut issued) = prepare_inventory(json!({"disks": [enclosure_row()]}), 3);
        let row = &mut sanitized["disks"][0];
        describe_row(row, &driver, Ok((Route::AsmediaUsb, &page)), None);
        describe_bridge(row, &driver, Ok((Route::AsmediaUsb, &page)), None, "sdb".into(), &mut issued);
        assert_eq!(row["usbBridge"], json!({"maker": "ASMedia", "firmware": null, "completeCommands": false, "tooOld": false}));
        assert_eq!((&row["model"], row["controllerToken"].is_string(), row["driver"]["experimental"].as_bool()), (&json!("Example E18 2TB"), false, Some(!cfg!(windows))));
        let (row, _) = list(Err("Microsoft's USB storage driver answers this only for an administrator."), None);
        assert_eq!((&row["model"], &row["firmware"], &row["usbBridge"]["firmware"]), (&json!("Sabrent SSD"), &json!("1.00"), &Value::Null));
    }
    #[test]
    fn a_page_read_through_usb_goes_by_the_drives_own_maker() {
        let (_, issued) = prepare_inventory(json!({"disks": [enclosure_row()]}), 3);
        let mut identity = issued.into_values().next().unwrap();
        assert_eq!(page_read_for(&identity), None);
        for (vendor, read) in [(0x1987u16, Some(PageRead::Phison)), (0x126F, Some(PageRead::SiliconMotion)), (0x1DBE, None), (0x144D, None), (0x2646, None)] {
            let mut page = page!("rtl9210-identify");
            page[..2].copy_from_slice(&vendor.to_le_bytes());
            identity.inner = Some(InnerDrive::new(&page, String::new()));
            assert_eq!(page_read_for(&identity), read, "{vendor:04X}");
        }
    }
    #[test]
    fn the_flash_page_read_through_usb_decodes_as_in_a_slot() {
        let read = ssid_service::dispatch_value(json!({"op": "ps_system", "page": page!("rtl9210-phison-page"), "hostMemoryMB": 0, "driveFirmware": "EXAMPLE1"}));
        assert_eq!((&read["ok"], &read["channels"], &read["ces_per_channel"], &read["dies_per_ce"]), (&json!(true), &json!(8), &json!(4), &json!(1)));
        assert_eq!((&read["settings"]["dramSizeMB"], &read["settings"]["blocksPerCe"], &read["settings"]["cycleLimit"]), (&json!(1024), &json!(2208), &json!(2000)));
        assert!(read["experimental"] != json!(true));
    }
    #[test]
    fn the_board_names_the_controller_a_brand_does_not() {
        use drive_routes::{Driver, Route};
        let mut row = json!({"bus": "NVMe", "model": "PLEXTOR PX-1TM9PGN +", "pciController": "14A4:35F1"});
        let driver = Driver { service: "stornvme".into(), pci: Some((0x14A4, 0x35F1)), board: Some((0x1B4B, 0x1092)), ..Default::default() };
        describe_row(&mut row, &driver, Ok((Route::AdapterQuery, &page!("m9p-identify"))), Some(Route::AdapterQuery));
        assert_eq!((&row["model"], &row["pciController"]), (&json!("PLEXTOR PX-1TM9PGN +"), &json!("14A4:35F1")));
        assert_eq!(ssid_service::dispatch_value(json!({"op": "components", "disk": row}))["controller"], json!("Marvell 88SS1092"));
    }
    #[test]
    fn both_drives_decode_as_their_own_pages_say() {
        let detail = |identify: Vec<u8>, namespace: Vec<u8>, health: Vec<u8>, sanitize: Vec<u8>| ssid_service::dispatch_value(json!({"op": "nvme_detail", "identify": identify, "namespace": namespace, "health": health, "sanitize": sanitize,
            "features": [{"id": 1, "value": 0}, {"id": 7, "error": "refused"}]}));
        let plextor = detail(page!("m9p-identify"), page!("m9p-namespace"), page!("m9p-health"), page!("m9p-sanitize"));
        assert_eq!((&plextor["controller"]["unallocatedBytes"], &plextor["controller"]["capacityBytes"]), (&Value::Null, &json!("1024209543168")));
        assert_eq!((&plextor["controller"]["warningC"], &plextor["controller"]["criticalC"], &plextor["controller"]["ieeeOui"]), (&json!(83), &json!(85), &json!("00-23-03")));
        assert_eq!((&plextor["features"][0]["value"], &plextor["features"][1]["value"]), (&json!("1 command at a time"), &json!("Not passed on by the storage driver")));
        let samsung = detail(page!("980pro-identify"), page!("980pro-namespace"), page!("980pro-health"), page!("980pro-sanitize"));
        assert_eq!((&samsung["controller"]["warningC"], &samsung["controller"]["criticalC"], &samsung["controller"]["sanitizeCrypto"], &samsung["sanitize"]["status"]), (&json!(82), &json!(85), &json!(true), &json!("Never sanitized")));
        assert_eq!(samsung["health"]["sensors"].as_array().unwrap().len(), 2);
        for (text, id) in [(plextor.to_string(), "P00000000001"), (samsung.to_string(), "S0MADEUP000001A")] {
            assert!(!text.contains(&id.bytes().map(|byte| format!("{byte:02x}")).collect::<String>()));
        }
    }
    #[test]
    fn encryption_state_reads_from_both_drives_pages() {
        let samsung = parse_tcg_discovery(&page!("980pro-tcg")).unwrap();
        assert_eq!((samsung.locking_enabled, samsung.locked, samsung.media_encryption), (Some(false), Some(false), Some(true)));
        assert!(samsung.classes.iter().any(|class| class.contains("Opal")), "{:?}", samsung.classes);
        let plextor = parse_tcg_discovery(&page!("m9p-tcg")).unwrap();
        assert_eq!((plextor.locking_enabled, plextor.media_encryption), (Some(false), Some(false)));
        assert!(plextor.classes.iter().any(|class| class.contains("Pyrite")), "{:?}", plextor.classes);
    }
    #[test]
    fn linux_settings_are_read_from_the_text() {
        assert_eq!(linux_feature_value("get-feature:0x04 (Temperature Threshold), Current value:0x00000163"), Some(0x163));
        assert_eq!(linux_feature_value("get-feature:0x06 (Volatile Write Cache), Current value: 1"), Some(1));
        assert_eq!(linux_feature_value("NVMe status: INVALID_FIELD"), None);
    }
    #[test]
    fn binding_and_identity_swaps_are_rejected() {
        let (sanitized, cache) = prepare_inventory(json!({ "disks": [row("secret-one", "NVMe")] }), 9);
        let token = sanitized["disks"][0]["controllerToken"].as_str().unwrap().to_string();
        let identity = cache[&token].clone();
        assert!(validate_snapshot(&[row("secret-one", "NVMe")], &identity).is_ok());
        assert!(validate_snapshot(&[row("secret-other", "NVMe")], &identity).is_err());
        assert!(validate_snapshot(&[row("secret-one", "SATA")], &identity).is_err());
        assert!(!row_matches(&row("secret-one", "SATA"), &identity));
        let info = parse_identify(&synthetic_page()).unwrap();
        assert!(check_binding(&info, &identity).is_ok());
        let mut other = info.clone();
        other.vendor_id = 0x1234;
        assert!(check_binding(&other, &identity).is_err());
        other = info.clone();
        other.firmware = "OTHER".to_string();
        assert!(check_binding(&other, &identity).is_err());
        other = info.clone();
        other.model = "OTHER".to_string();
        assert!(check_binding(&other, &identity).is_err());
    }
    #[test]
    fn health_now_asks_listed_nvme_drives_only() {
        let (_, listed) = prepare_inventory(json!({ "disks": [
            row_with_number("one", "NVMe", 0), row_with_number("sata-id", "SATA", 1), row_with_number("swapped", "NVMe", 2), row_with_number("silent", "NVMe", 3)
        ]}), 4);
        let asked = std::cell::RefCell::new(Vec::new());
        let found = health_logs(&listed, |identity| identity.disk_number != 2, |identity| {
            asked.borrow_mut().push(identity.disk_number);
            if identity.disk_number == 3 {
                return Err("No answer.".to_string());
            }
            let mut log = vec![0u8; 512];
            log[1..3].copy_from_slice(&(273u16 + 47).to_le_bytes());
            Ok(log)
        });
        let mut asked = asked.into_inner();
        asked.sort();
        assert_eq!(asked, [0, 3]);
        assert_eq!(found.len(), 1);
        let (token, smart) = found.iter().next().unwrap();
        assert_eq!(listed[token].disk_number, 0);
        assert_eq!(smart["temperatureC"], json!(47));
    }
    #[test]
    fn a_sanitize_is_read_only_from_drives_that_have_the_command() {
        let (_, listed) = prepare_inventory(json!({ "disks": [
            row_with_number("has", "NVMe", 0), row_with_number("sata-id", "SATA", 1), row_with_number("has-not", "NVMe", 2), row_with_number("unknown", "NVMe", 3)
        ]}), 6);
        let (asked, checked, mut known) = (std::cell::RefCell::new(Vec::new()), std::cell::RefCell::new(Vec::new()), HashMap::from([("gone".to_string(), 3)]));
        let mut round = |known: &mut HashMap<String, u8>| sanitize_logs(&listed, known, |identity| {
            checked.borrow_mut().push(identity.disk_number);
            match identity.disk_number { 0 => Some(true), 2 => Some(false), _ => None }
        }, |identity| {
            asked.borrow_mut().push(identity.disk_number);
            let mut log = vec![0u8; 512];
            log[..8].copy_from_slice(&[0xBC, 0x02, 2, 0, 2, 0, 0, 0]);
            log[12..16].fill(0xFF);
            Ok(log)
        });
        let found = round(&mut known);
        round(&mut known);
        assert_eq!(asked.into_inner(), [0, 0]);
        let mut checked = checked.into_inner();
        checked.sort();
        assert_eq!(checked, [0, 2, 3, 3], "a known answer is not asked for again");
        assert!(!known.contains_key("gone"));
        let (token, state) = found.iter().next().unwrap();
        assert_eq!((found.len(), listed[token].disk_number), (1, 0));
        assert_eq!((&state["running"], &state["progress"], &state["estimateSeconds"]), (&json!(true), &json!(700), &Value::Null));
    }
    #[test]
    fn a_drive_that_refuses_the_sanitize_log_is_asked_three_times() {
        let (_, listed) = prepare_inventory(json!({ "disks": [row_with_number("has", "NVMe", 0)] }), 6);
        let (asked, mut known) = (std::cell::Cell::new(0), HashMap::new());
        for _ in 0..5 {
            let found = sanitize_logs(&listed, &mut known, |_| Some(true), |_| { asked.set(asked.get() + 1); Err("refused".to_string()) });
            assert!(found.is_empty());
        }
        assert_eq!(asked.get(), 3);
    }
    #[test]
    fn two_programs_never_give_the_same_name_to_a_drive() {
        let (one, two) = (next_generation(), next_generation());
        assert!(two > one && one >> 32 == u64::from(std::process::id()) && two >> 32 == one >> 32);
    }

    #[test]
    fn inventory_tokens_duplicates_buses_and_redaction() {
        let inventory = json!({ "disks": [
            row_with_number("dup", "NVMe", 0),
            row_with_number("dup", "NVMe", 1),
            row_with_number("sata-id", "SATA", 2),
            row_with_number("usb-id", "USB", 3),
            row_with_number("good", "NVMe", 4)
        ]});
        let (sanitized, cache) = prepare_inventory(inventory, 3);
        let text = sanitized.to_string();
        assert!(!text.contains("privateId") && !text.contains("privateSerial") && !text.contains("MADEUPSERIAL1"));
        for secret in ["dup", "sata-id", "usb-id", "good"] {
            assert!(!text.contains(secret));
        }
        assert!(sanitized["disks"][0].get("controllerToken").is_none());
        assert!(sanitized["disks"][1].get("controllerToken").is_none());
        assert!(sanitized["disks"][2].get("controllerToken").is_none());
        assert!(sanitized["disks"][3].get("controllerToken").is_none());
        assert_eq!(sanitized["disks"][2]["runToken"], "disk-3-1");
        assert_eq!(sanitized["disks"][3]["runToken"], "disk-3-2");
        assert!(sanitized["disks"][4].get("runToken").is_none());
        // No command SSID sends itself can reach a SATA or USB drive.
        assert!(cache.contains_key("disk-3-1") && lookup_token(&cache, "disk-3-1").is_none());
        assert_eq!(sanitized["disks"][4]["controllerToken"], "nvme-3-3");
        assert!(lookup_token(&cache, "nvme-999-1").is_none());
        assert!(lookup_token(&cache, "nvme-3-99").is_none());
        assert!(lookup_token(&cache, "nvme-3-3").is_some());
    }
    /// Made-up numbers in the table of the standard.
    #[test]
    fn sata_values_are_named_where_makers_agree() {
        let mut sector = vec![0u8; 512];
        for (index, (id, value, raw)) in [(5u8, 100u8, 3u64), (9, 98, 1000), (12, 99, 100), (177, 95, 42), (194, 65, 0x0028_0014_0023)].into_iter().enumerate() {
            let entry = &mut sector[2 + index * 12..14 + index * 12];
            (entry[0], entry[3], entry[4]) = (id, value, value);
            entry[5..11].copy_from_slice(&raw.to_le_bytes()[..6]);
        }
        assert_eq!(ata_values(&sector), None, "without its checksum the table is not believed");
        sector[511] = 0u8.wrapping_sub(sector.iter().fold(0u8, |sum, byte| sum.wrapping_add(*byte)));
        let read = ata_values(&sector).unwrap();
        assert_eq!((&read["temperatureC"], &read["powerOnHours"], &read["powerCycles"], &read["remapped"]), (&json!(35), &json!(1000), &json!(100), &json!(3)));
        assert_eq!((&read["attributes"][0], &read["attributes"][3]["name"]), (&json!({"id": 5, "name": "Remapped sectors", "value": 100, "worst": 100, "raw": 3}), &Value::Null));
        let mut row = json!({"bus": "SATA", "driver": {}});
        describe_ata(&mut row, Ok((drive_routes::Route::ScsiToAta, sector)));
        assert_eq!((&row["ata"]["powerOnHours"], &row["driver"]["experimental"]), (&json!(1000), &json!(true)));
        describe_ata(&mut row, Err(drive_routes::Refusal::AdapterSilent));
        let usb = drive_routes::Driver { usb: Some((0x0BDA, 0x9210)), ..Default::default() };
        assert!(on_sata(&row, &Default::default()) && !on_sata(&row, &usb) && !on_sata(&json!({"bus": "USB"}), &Default::default()));
    }
    /// Any change in what Windows says about the disk ends the reads, and a seal of another disk is never kept.
    #[test]
    fn a_seal_confirms_only_the_drive_it_was_made_for() {
        let place = r"SCSI\DISK&VEN_NVME&PROD_EXAMPLE\5&0&0&000000";
        let mut raw = row(&format!("eui.0011223344556677 {place}"), "NVMe");
        raw["sizeBytes"] = json!(1000);
        let (_, listed) = prepare_inventory(json!({"disks": [raw]}), 1);
        let identity = listed.into_values().next().unwrap();
        let seal = drive_routes::Seal { number: identity.disk_number as u32, listed: drive_routes::Listed { model: "Example".into(), serial: "MADEUP01".into(), firmware: "1".into(), bus: 17 }, bytes: 1000, instance: place.to_ascii_lowercase(), arrived: vec![1] };
        let sealed = |before: &[drive_routes::Seal], after: &[drive_routes::Seal]| identity.clone().sealed(before, after).seal;
        let one = std::slice::from_ref(&seal);
        assert_eq!(sealed(one, one), Some(seal.clone()), "Windows writes the place in either case");
        assert_eq!((sealed(&[], one), sealed(one, &[])), (None, None));
        let other = |change: fn(&mut drive_routes::Seal)| { let mut other = seal.clone(); change(&mut other); other };
        for wrong in [other(|s| s.number += 1), other(|s| s.bytes = 999), other(|s| s.instance = "5&0&0&000000".into()), other(|s| s.instance.clear())] {
            let wrong = std::slice::from_ref(&wrong);
            assert_eq!(sealed(wrong, wrong), None);
        }
        // A drive of the same kind put into the same place while the list was made, and the same one pulled out and put back.
        for swapped in [other(|s| s.listed.serial = "MADEUP02".into()), other(|s| s.arrived = vec![2])] {
            assert_eq!(sealed(&[swapped], one), None);
        }
        assert!(confirm_seal(&seal, Some(seal.clone())).is_ok());
        for now in [None, Some(other(|s| s.listed.serial = "MADEUP02".into())), Some(other(|s| s.listed.firmware = "2".into())), Some(other(|s| s.bytes += 512)), Some(other(|s| s.instance.push('1'))), Some(other(|s| s.arrived = vec![2]))] {
            assert!(confirm_seal(&seal, now).is_err());
        }
    }
    /// Two adapters of one kind can share a serial number. The place Windows gave each of them tells them apart, in the list and before every read.
    #[test]
    fn a_disk_is_named_the_same_way_in_both_questions() {
        let named = |query: &str| query.lines().find(|line| line.trim_start().starts_with("privateId = ")).map(|line| line.trim().to_string());
        let list = named(LIVE_INVENTORY_QUERY).unwrap();
        assert!(list.contains("$disk.UniqueId") && list.contains("$cimDisk.PNPDeviceID"));
        assert_eq!(named(LIVE_IDENTITY_QUERY), Some(list));
    }
    #[test]
    fn revalidation_rejects_duplicate_disk_numbers_and_private_ids() {
        let (sanitized, cache) = prepare_inventory(json!({ "disks": [row("only", "NVMe")] }), 5);
        let token = sanitized["disks"][0]["controllerToken"].as_str().unwrap().to_string();
        let identity = cache[&token].clone();
        let mut extra = row("other", "SATA");
        extra["diskNumber"] = json!(2);
        assert!(validate_snapshot(&[row("only", "NVMe"), extra], &identity).is_err());
        let mut extra2 = row("only", "SATA");
        extra2["diskNumber"] = json!(7);
        assert!(validate_snapshot(&[row("only", "NVMe"), extra2], &identity).is_err());
        assert!(validate_snapshot(&[], &identity).is_err());
    }

    #[test]
    fn a_page_read_goes_by_the_controllers_maker_and_never_to_another() {
        for pci in ["1987:5018", "1987:5027", "1987:5012", "1987:5026", "1987:9999"] {
            assert_eq!(page_read("NVMe", pci), Some(PageRead::Phison), "{pci}");
        }
        for pci in ["126F:2262", "126f:2263", "126F:9999", "8086:F1A5", "8086:f1a6", "8086:F1A8"] {
            assert_eq!(page_read("NVMe", pci), Some(PageRead::SiliconMotion), "{pci}");
        }
        assert_eq!(page_read("NVMe", "2646:5013"), Some(PageRead::Phison));
        assert_eq!(page_read("NVMe", "1bb1:5018"), Some(PageRead::Phison));
        assert_eq!(page_read("NVMe", "1C44:1100"), Some(PageRead::Phison));
        assert_eq!(page_read("NVMe", "2646:5017"), Some(PageRead::SiliconMotion), "the same brand uses both makers");
        for pci in ["8086:0975", "144D:A80A", "1E4B:1202", "10EC:5765", "15B7:5018", "2646:5018", "2646:5025", "1CC4:5012", "", "1987", "Unknown"] {
            assert_eq!(page_read("NVMe", pci), None, "{pci}");
        }
        assert_eq!(page_read("USB", "1987:5018"), None);
        let live = json!({"status": "live", "components": {}});
        assert_eq!(mark_rebranded(live.clone(), "2646:5013")["components"]["experimental"], json!(true));
        assert_eq!(mark_rebranded(live.clone(), "1987:5018"), live);
        assert_eq!(mark_rebranded(Value::Null, "2646:5013"), Value::Null);
    }

    #[test]
    fn a_page_that_is_refused_or_unknown_is_told_plainly() {
        assert_eq!(page_refusal("administrator-required"), "administrator-required");
        assert_eq!(page_refusal(LINUX_NVME_ACCESS), LINUX_NVME_ACCESS);
        assert_eq!(page_refusal("The controller refused the information page read."), "The drive did not share its controller page. The controller refused the information page read.");
        let mut page = vec![0u8; 4096];
        page[0x190..0x196].copy_from_slice(b"PS5099");
        let told = undecoded_page(&ssid_service::dispatch_value(json!({"op": "ps_system", "page": page})), &page);
        assert_eq!((&told["status"], &told["controller"]), (&json!("unknown-page"), &json!("PS5099")));
        assert_eq!(told["reason"], json!("SSID read the page but does not know this controller yet."));
        assert_eq!(told["page"].as_array().unwrap().len(), 4096);
    }

    #[test]
    fn only_known_security_requests_pass_the_last_check() {
        let known = |cdb: &[u8], send: Option<&[u8]>, length: usize| { let (buf, data_off) = spti_request(cdb, send, length); known_security_request(&buf, data_off) };
        let (steps, id) = (ps_steps(PsPage::Information), ps_steps(PsPage::FlashId));
        for step in steps.iter().chain(&id) {
            assert!(known(&step.cdb, step.send.as_deref(), step.length));
        }
        assert!(known(&security_in_cdb(0, 0, 512), None, 512) && known(&security_in_cdb(1, 1, 2048), None, 2048));
        for (protocol, spsp, length) in [(0, 1, 512), (1, 1, 512), (1, 2, 2048), (2, 1, 2048), (0xFE, 0xC1, 512), (0xFE, 0xC2, 512)] {
            assert!(!known(&security_in_cdb(protocol, spsp, length), None, usize::from(length)), "{protocol} {spsp} {length}");
        }
        // One changed byte anywhere in either command block, in the zeros or in the SCSI command is refused.
        for step in [&steps[0], &steps[3], &steps[1], &id[3]] {
            let sent = step.send.as_ref().unwrap();
            for at in 0..sent.len() {
                let mut other = sent.clone();
                other[at] ^= 1;
                assert!(!known(&step.cdb, Some(&other), step.length), "byte {at}");
            }
            for at in 0..12 {
                let mut other = step.cdb;
                other[at] ^= 1;
                assert!(!known(&other, Some(sent), step.length), "command byte {at}");
            }
        }
        // The right number with another function word, its check value worked out anew: still refused.
        let mut other = steps[0].send.clone().unwrap();
        other[48..52].copy_from_slice(&0x80FFu32.to_le_bytes());
        other[62..].fill(0);
        let sum = other.iter().fold(0u16, |sum, byte| (0..8).fold(sum ^ u16::from(*byte) << 8, |sum, _| if sum & 0x8000 != 0 { sum << 1 ^ 0x1021 } else { sum << 1 }));
        other[62..].copy_from_slice(&sum.to_be_bytes());
        assert!(!known(&steps[0].cdb, Some(&other), 64));
        // The other pages of the same kind, with their right check values, and the ID page from another place.
        for (page, offset, sum) in [(0xC5u32, 0u32, [0xD6, 0xBC]), (0xC6, 0, [0xD3, 0x23]), (0xFFC0, 0, [0x61, 0x16]), (0xC4, 0x1000, [0xD5, 0xC9])] {
            let mut other = id[3].send.clone().unwrap();
            other[52..56].copy_from_slice(&page.to_le_bytes());
            other[56..60].copy_from_slice(&offset.to_le_bytes());
            other[62..].copy_from_slice(&sum);
            assert!(!known(&id[3].cdb, Some(&other), 64), "{page:X} {offset:X}");
        }
        let (mut buf, data_off) = spti_request(&steps[0].cdb, steps[0].send.as_deref(), 64);
        buf[8] = 1;
        assert!(!known_security_request(&buf, data_off), "the direction belongs to it");
        assert!(!known_security_request(&buf[..40], data_off));
    }

    #[test]
    fn an_empty_health_page_replaces_nothing() {
        let (_, listed) = prepare_inventory(json!({ "disks": [row_with_number("one", "NVMe", 0)] }), 1);
        for page in [vec![0u8; 512], vec![0xFF; 512], vec![0; 64], Vec::new()] {
            assert_eq!(health_logs(&listed, |_| true, |_| Ok(page.clone())).len(), 0);
            let told = ssid_service::dispatch_value(json!({"op": "nvme_logs", "smart": log_or_reason("health", Ok(page))}));
            assert_ne!(told["smart"]["ok"], json!(true));
        }
        let good = page!("rtl9210-health");
        assert_eq!(health_logs(&listed, |_| true, |_| Ok(good.clone())).len(), 1);
        assert_eq!(ssid_service::dispatch_value(json!({"op": "nvme_logs", "smart": log_or_reason("health", Ok(good))}))["smart"]["ok"], json!(true));
        assert_eq!(log_or_reason("errors", Ok(vec![0; 64])), json!(vec![0; 64]), "an empty error log is a good answer");
        assert_eq!(log_or_reason("health", Err("No answer.".into())), json!({"error": "No answer."}));
    }

    #[test]
    fn ps_information_page_steps_match_the_recorded_requests() {
        let steps = ps_steps(PsPage::Information);
        let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
        assert_eq!(steps.iter().map(|s| hex(&s.cdb)).collect::<Vec<_>>(), [
            "b5fe00c00000000000400000", "b5fe00c10000000002000000", "a2fe00c30000000000100000",
            "b5fe00c00000000000400000", "a2fe00c20000000010000000", "a2fe00c30000000000100000",
        ]);
        let zeros = "0".repeat(80);
        assert_eq!(hex(steps[0].send.as_ref().unwrap()), format!("d0000000{}00000000{}6ffeeffa00000000000091d2", "0".repeat(72), "0".repeat(16)));
        assert_eq!(hex(steps[3].send.as_ref().unwrap()), format!("d2000000{}00040000000000008000000000000000000000000000{}", &zeros[..72], "7209"));
        assert!(steps[1].send.as_ref().unwrap().iter().all(|b| *b == 0));
        for step in &steps {
            assert!(step.send.as_ref().is_none_or(|data| data.len() == step.length));
            let (buf, data_off) = spti_request(&step.cdb, step.send.as_deref(), step.length);
            assert_eq!((buf[8], data_off, buf.len()), (u8::from(step.send.is_none()), 88, 88 + step.length));
            assert_eq!(buf[36..48], step.cdb);
        }
        let mut done = [0u8; 16];
        done[12] = 0x62;
        assert!(ps_completion_ok(&done));
        done[14..].copy_from_slice(&[0x84, 0x0F]);
        assert!(!ps_completion_ok(&done));
        assert!(!ps_completion_ok(&done[..8]));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_reads_send_the_same_command_words_as_windows() {
        assert_eq!(linux_smi_options(0x40, 2048).unwrap(), ["--opcode=0xc2", "--namespace-id=0", "--cdw10=512", "--cdw12=64", "--cdw13=1", "--data-len=2048", "--timeout=10000", "--read"]);
        assert_eq!(linux_smi_options(0x141, 4096).unwrap()[2..5], ["--cdw10=1024", "--cdw12=321", "--cdw13=0"]);
        assert_eq!(linux_smi_options(0x59, 32768).unwrap()[2..6], ["--cdw10=8192", "--cdw12=89", "--cdw13=0", "--data-len=32768"]);
        for (sub_function, length) in [(0x40, 4096), (0x52, 4096), (0x53, 4096), (0x5B, 4096), (0x58, 4096)] {
            assert!(linux_smi_options(sub_function, length).is_err(), "{sub_function:#x}");
        }
        let [request, read] = linux_ps_options(PsPage::Information);
        assert_eq!(request, ["--opcode=0xd0", "--cdw13=0xfaeffe6f", "--data-len=512", "--timeout=8000", "--write", "--input-file=/dev/zero", "--cdw15=0xd2910000"]);
        assert_eq!(read, ["--opcode=0xd2", "--cdw10=1024", "--cdw12=0x80", "--data-len=4096", "--timeout=8000", "--read", "--cdw15=0x09720000"]);
        // Every number is a field of the command blocks Windows sends, so the two can never drift apart.
        let steps = ps_steps(PsPage::Information);
        for (options, step) in linux_ps_options(PsPage::Information).iter().zip([&steps[0], &steps[3]]) {
            let block = step.send.as_ref().unwrap();
            let given = |name: &str| options.iter().find_map(|item| item.strip_prefix(&format!("--{name}="))).map_or(0, |text| {
                text.strip_prefix("0x").map_or_else(|| text.parse().unwrap(), |hex| u32::from_str_radix(hex, 16).unwrap())
            });
            assert_eq!(given("opcode"), u32::from(block[0]));
            for (name, offset) in [("cdw10", 40), ("cdw11", 44), ("cdw12", 48), ("cdw13", 52), ("cdw14", 56), ("cdw15", 60)] {
                assert_eq!(given(name), read_u32_le(block, offset).unwrap(), "{name}");
            }
        }
        assert_eq!(linux_log_options(0xC6, 1024), ["--log-id=198", "--log-len=1024", "--rae"]);
        assert!(read_nvme_log(0, 7, 512).is_err());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_security_receive_sends_only_the_two_reads() {
        assert_eq!(linux_security_options(0, 0, 512).unwrap(), ["--namespace-id=0", "--secp=0", "--spsp=0", "--size=512", "--al=512", "--timeout=10000"]);
        assert_eq!(linux_security_options(1, 1, 2048).unwrap(), ["--namespace-id=0", "--secp=1", "--spsp=1", "--size=2048", "--al=2048", "--timeout=10000"]);
        for (protocol, spsp, length) in [(0, 0, 2048), (1, 0, 2048), (1, 2, 2048), (1, 1, 512), (2, 0, 512), (0xEF, 0, 512)] {
            assert!(linux_security_options(protocol, spsp, length).is_err(), "{protocol} {spsp} {length}");
        }
        assert_eq!(linux_security_data(b"NVME Security Receive Command Success\n\x00\x0a\x01".to_vec()), [0, 10, 1]);
        assert_eq!(linux_security_data(vec![1, 10, 2]), [1, 10, 2]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_read_errors_separate_access_from_drive_failures() {
        for text in ["a password is required", "a terminal is required to read the password", "/usr/sbin/nvme: command not found", "the \"no new privileges\" flag is set"] {
            assert_eq!(linux_nvme_error(&format!("sudo: unable to resolve host box\nsudo: {text}\n")), LINUX_NVME_ACCESS, "{text}");
        }
        assert_eq!(linux_nvme_error("Sorry, user somebody is not allowed to execute '/usr/sbin/nvme' as root on box.\n"), LINUX_NVME_ACCESS);
        // A warning alone does not say that the tool never ran.
        assert_eq!(linux_nvme_error("sudo: unable to resolve host box\n"), "NVMe controller read failed (sudo: unable to resolve host box).");
        assert_eq!(linux_nvme_error("sudo: unable to resolve host box\npassthru: Connection timed out\n"), "NVMe controller read failed (passthru: Connection timed out).");
        assert_eq!(linux_nvme_error("/dev/nvme0: Permission denied\n"), LINUX_NVME_ACCESS);
        assert_eq!(linux_nvme_error("NVMe status: Invalid Command Opcode(0x1)\n"), "NVMe controller read failed (NVMe status: Invalid Command Opcode(0x1)).");
        assert_eq!(linux_nvme_error(""), "NVMe controller read failed.");
    }

    #[test]
    fn a_page_read_stops_at_the_first_step_that_fails() {
        {
            let run = |fail: usize, done: [u8; 2], length: usize| {
                let mut sent = 0;
                let read = ps_run(PsPage::FlashId, |step| {
                    sent += 1;
                    if sent == fail { return Err("Timed out.".to_string()); }
                    let mut end = vec![0u8; 16];
                    if sent == 3 { end[14..].copy_from_slice(&done); }
                    Ok(match step.length { 16 => end, 4096 => vec![7; length], _ => Vec::new() })
                });
                (sent, read)
            };
            assert_eq!(run(0, [0, 0], 4096), (6, Ok(vec![7; 4096])));
            for fail in 1..=6 {
                assert_eq!(run(fail, [0, 0], 4096), (fail, Err("Timed out.".to_string())));
            }
            let (sent, refused) = run(0, [0x84, 0x0F], 4096);
            assert!(sent == 3 && refused.unwrap_err().contains("refused the"), "a refused request is not followed by the read");
            assert!(run(0, [0, 0], 512).1.unwrap_err().contains("incomplete"));
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_pair_is_sent_once() {
        let run = |fail: usize, length: usize| {
            let mut sent = Vec::new();
            let read = ps_pair(linux_ps_options(PsPage::FlashId), |options| { sent.push(options[0].clone()); if sent.len() == fail { Err("Timed out.".to_string()) } else { Ok(vec![7; length]) } });
            (sent, read)
        };
        assert_eq!(run(0, 4096), (vec!["--opcode=0xd0".to_string(), "--opcode=0xd2".to_string()], Ok(vec![7; 4096])));
        assert_eq!(run(1, 4096), (vec!["--opcode=0xd0".to_string()], Err("Timed out.".to_string())));
        assert_eq!(run(2, 4096).0.len(), 2);
        assert!(run(0, 512).1.is_err());
    }

    #[test]
    fn a_controller_with_another_serial_number_is_another_drive() {
        let mut identity = CachedIdentity { disk_number: 1, model: String::new(), firmware: String::new(), pci_controller: String::new(), bus: "NVMe".into(), size_bytes: 1, drive_letters: vec![], private_id: String::new(), private_serial: String::new(), inner: None, adapter: None, seal: None };
        let mut page = vec![0u8; 4096];
        page[4..24].copy_from_slice(b"MADE UP-0001        ");
        let info = parse_identify(&page).expect("page");
        for (listed, same) in [("MADE UP-0001", true), ("MADE_UP-0001", true), ("eui.0000000000000001 MADE_UP-0001", true), ("nvme.1987-0001-0001-00000001 MADE UP-0001", true), ("Example_Drive_MADE_UP-0001", true),
            ("eui.0000000000000001 ", true), ("", true), ("MADE UP-0002", false), ("eui.0000000000000001 MADE UP-0002", false)] {
            identity.private_id = listed.into();
            assert_eq!(confirm_serial(&info, &identity).is_ok(), same, "{listed:?}");
        }
        page[4..24].fill(b' ');
        assert!(confirm_serial(&parse_identify(&page).expect("page"), &identity).is_err(), "a controller that names no serial number");
    }

    /// Every listed disk gets a seal, and the seal confirms it. Windows is asked, no drive is.
    #[cfg(windows)]
    #[test]
    #[ignore = "lists the drives of this computer"]
    fn live_seals() {
        let before = drive_routes::seals();
        let (_, listed) = prepare_inventory(run_fixed_inventory_raw().expect("inventory"), 1);
        let after = drive_routes::seals();
        for identity in listed.into_values() {
            let number = identity.disk_number as u32;
            let identity = identity.sealed(&before, &after);
            let began = std::time::Instant::now();
            let confirmed = revalidate_identity(&identity);
            println!("SEAL disk {number} {} sealed {} confirmed {} in {:?}", identity.model, identity.seal.is_some(), confirmed.is_ok(), began.elapsed());
        }
    }
    /// The list as the app makes it, with what each USB adapter gave.
    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    #[ignore = "lists the drives of this computer"]
    fn live_usb_rows() {
        let list = live_inventory_internal().expect("inventory");
        for row in list["disks"].as_array().unwrap().iter().filter(|row| row["bus"] == "USB") {
            println!("USB {}", json!([row["model"], row["firmware"], row["driver"]["route"], row["driver"]["reason"], row["usbBridge"], row["health"], row["smart"]["temperatureC"], row["smart"]["percentageUsed"]]));
        }
    }
    /// Prints the PCIe link of every drive, as the list shows it. The system's own list only, so no drive gets a command.
    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    #[ignore = "lists the drives of this computer"]
    fn live_links() {
        let (list, _) = prepare_inventory(run_fixed_inventory_raw().expect("inventory"), 1);
        for row in list["disks"].as_array().unwrap() {
            println!("LINK {}", json!([row["diskNumber"], row["model"], row["bus"], row["currentLinkSpeed"], row["currentLinkWidth"], row["maxLinkSpeed"], row["maxLinkWidth"]]));
        }
    }
    /// Times one check of a real drive, chosen by its model, with the direct question and with the system's list in its place.
    #[cfg(windows)]
    #[test]
    #[ignore = "reads a real drive"]
    fn live_check_time() {
        let model = std::env::var("SSID_LIVE_MODEL").expect("SSID_LIVE_MODEL");
        let before = drive_routes::seals();
        let (_, listed) = prepare_inventory(run_fixed_inventory_raw().expect("inventory"), 1);
        let after = drive_routes::seals();
        let mut hits = listed.into_iter().filter(|(_, identity)| identity.model.contains(&model));
        let (token, identity) = hits.next().expect("drive of this model");
        assert!(hits.next().is_none(), "more than one drive of this model");
        let sealed = identity.clone().sealed(&before, &after);
        assert!(sealed.seal.is_some(), "no seal");
        for (how, identity) in [("direct", sealed), ("list", identity)] {
            token_cache().lock().unwrap().insert(token.clone(), identity);
            let began = std::time::Instant::now();
            let result = check_controller(&token);
            println!("CHECK {how} {} in {:?}", result.as_ref().map_or_else(|error| error.clone(), |_| "ok".into()), began.elapsed());
        }
        token_cache().lock().unwrap().clear();
    }
    /// Reads one real drive, chosen by serial. Run with SSID_LIVE_SERIAL set and `--ignored`.
    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    #[ignore = "reads a real drive"]
    fn live_read() {
        let serial = std::env::var("SSID_LIVE_SERIAL").expect("SSID_LIVE_SERIAL");
        // The system's own list only, so no other drive gets a command.
        let (_, listed) = prepare_inventory(run_fixed_inventory_raw().expect("inventory"), 1);
        let identity = {
            let mut hits = listed.values().filter(|identity| identity.private_id.trim() == serial || identity.private_id.ends_with(&format!(" {serial}")));
            let identity = hits.next().expect("drive with this serial").clone();
            assert!(hits.next().is_none(), "more than one drive has this serial");
            identity
        };
        let (_, page) = read_and_revalidate(&identity).expect("identify");
        // The controller's own page needs its maker's read commands, so it is asked for by name.
        if std::env::var_os("SSID_LIVE_PAGE").is_some() {
            println!("{}", serde_json::to_string_pretty(&read_smi_components(&identity)).unwrap());
            return;
        }
        println!("{}", serde_json::to_string_pretty(&json!({"listed": {"model": identity.model, "firmware": identity.firmware, "pci": identity.pci_controller, "bytes": identity.size_bytes, "disk": identity.disk_number}, "encryption": read_hardware_encryption(&identity, &page), "detail": read_nvme_detail(&identity, &page)})).unwrap());
    }
}
