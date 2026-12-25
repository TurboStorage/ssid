# SSID

SSID shows what is inside an SSD: the controller, the flash and how it is laid out, health, wear, links and drivers, on one screen. It only reads.

![SSID with an example drive: board drawing, flash layout, health, driver and connection](docs/images/overview.webp)

## Download

| System | File |
|---|---|
| Windows 11, 64-bit | [SSID-0.1.0-windows-x64.zip](https://github.com/TurboStorage/ssid/releases/download/v0.1.0/SSID-0.1.0-windows-x64.zip) |
| Linux, 64-bit Intel or AMD | [SSID-0.1.0-linux-x64.tar.gz](https://github.com/TurboStorage/ssid/releases/download/v0.1.0/SSID-0.1.0-linux-x64.tar.gz) |

[All releases and checksums](https://github.com/TurboStorage/ssid/releases) · [Website](https://eyesonflash.com/software/ssid/)

The Windows file is not signed, so Windows shows a SmartScreen warning the first time. Compare the file with `SHA256SUMS.txt` first.

## What it does

**All your drives at a glance.** Health, temperature over time, life used, data written and read, and which drive runs below its full link speed.

![Six example drives in one table, with charts for data moved, link speed, flash speed and hours](docs/images/all-drives.webp)

**How each drive is connected.** The storage driver with its version, every link of an external drive on its own with the slowest one named, borrowed host memory, and the filter drivers on top.

![An example Thunderbolt drive with its driver, both links, host memory and filter drivers](docs/images/connection.webp)

**How worn the flash is.** Flash IDs, bad blocks and the erase count of every block, explained next to the numbers. Silicon Motion SM2262 drives give these to SSID directly. For Phison and other drives they come from a [report by VLO's tools](docs/CONTROLLERS.md#vlos-tools) that you open in SSID.

![Erase counts and bad blocks of an example report, as a chart and a block map](docs/images/wear.webp)

**Your colors.** Dark, medium and light themes, 5 accent colors and 16 metal tones.

![The same screen in four of the looks: Petrol, Cobalt, Jade and Crimson](docs/images/looks.webp)

The pictures show made-up drives.

## What it does not do

- **It never changes a drive.** SSID has no command that writes to a drive, erases it or changes a setting.
- **It does not show the flash layout of every drive.** It reads Phison E18 and E27T and Silicon Motion SM2262 drives. Other Phison and Silicon Motion NVMe controllers are marked "Experimental", and their values can be wrong.
- **It does not measure speed.** Clocks and flash speed are settings that the controller reports.
- **It shows no SMART details for SATA drives.**
- **The PCIe numbers on Windows have no second source yet.** SSID shows what Windows reports, and we have not confirmed it with an independent tool.
- **Linux is less tested than Windows.** Version 0.1.0 has read a Phison E18 and a Phison E27T drive there with its own code.

More: [controllers and what was tested](docs/CONTROLLERS.md) · [USB enclosures](docs/USB-ENCLOSURES.md) · [all limits](docs/LIMITS.md)

## Start

**Windows** needs no installer. Unzip and open `SSID.exe`. Reading the controller and flash needs administrator rights, and SSID offers to restart with them.

**Linux** needs glibc 2.39 (Ubuntu 24.04 or newer) and WebKitGTK 4.1:

```sh
sudo apt install libwebkit2gtk-4.1-0 pkexec
tar xzf SSID-0.1.0-linux-x64.tar.gz
cd SSID-0.1.0-linux-x64
sudo ./install.sh
```

Then open SSID from the menu. When it reads inside a drive, your system asks for your password. A helper without a window does the reading, and the window keeps your own rights. `sudo ./install.sh --remove` takes SSID off again.

You can also start `./ssid` without installing it. Then it shows the drive list, drivers and links.

The drive your computer runs from can be read too. Save your work first, as with any tool that talks to a drive directly.

## Build and test

Install [Rust](https://rustup.rs) and, for the page tests, Node.js. On Linux also install `libwebkit2gtk-4.1-dev`, `libgtk-3-dev` and `libdbus-1-dev`.

```sh
cargo build --release --locked -p ssid-desktop --features vlo-page-only
cargo test --workspace --locked
node --test "apps/desktop/tests/*.test.mjs"
```

Without `--features vlo-page-only` the Windows build can also download VLO's reading tools and start them for you.

| Folder | What is in it |
|---|---|
| `apps/desktop` | The app: window, drive reads, page and its tests |
| `apps/cli` | The same decoding without a window: one JSON request per line |
| `crates` | Shared parts: ways to reach a drive, page decoding, VLO reports |
| `packaging/linux` | Installer and menu entry |
| `docs` | Controllers, enclosures, limits and pictures |

## License

MIT, see [LICENSE](LICENSE). Libraries, fonts and icons have their own licenses: [THIRD-PARTY.md](THIRD-PARTY.md) and [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt).
