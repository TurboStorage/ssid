# SSID

SSID shows what is inside an SSD: the controller, the flash and how it is laid out, health, wear, links and drivers, on one screen.

![SSID with an example drive: board drawing, flash layout, health, driver and connection](docs/images/overview.webp)

## Download

| System | File |
|---|---|
| Windows 11, 64-bit | [SSID-0.1.2-windows-x64.zip](https://github.com/TurboStorage/ssid/releases/download/v0.1.2/SSID-0.1.2-windows-x64.zip) |
| Linux, 64-bit Intel or AMD | [SSID-0.1.2-linux-x64.tar.gz](https://github.com/TurboStorage/ssid/releases/download/v0.1.2/SSID-0.1.2-linux-x64.tar.gz) |

[All releases and checksums](https://github.com/TurboStorage/ssid/releases) · [Website](https://eyesonflash.com/software/ssid/)

The Windows file is not signed, so Windows shows a SmartScreen warning the first time. Compare the file with `SHA256SUMS.txt` first.

**Got SSID before?** Version 0.1.0, and 0.1.1 built before 2026-12-25 20:41 UTC, send Phison drives a request whose effect is not known, in every check and without asking first. Please update.

## What it does

**All your drives at a glance.** Health, temperature over time, life used, data written and read, and which drive runs below its full link speed.

![Six example drives in one table, with charts for data moved, link speed, flash speed and hours](docs/images/all-drives.webp)

**How each drive is connected.** The storage driver with its version, every link of an external drive on its own with the slowest one named, borrowed host memory, and the filter drivers on top.

![An example Thunderbolt drive with its driver, both links, host memory and filter drivers](docs/images/connection.webp)

**How worn the flash is.** Flash IDs, bad blocks and the erase count of every block, explained next to the numbers. Silicon Motion SM2262 drives give these to SSID directly. A Phison drive in a slot can give its flash ID, after you press the button for it: proven on a Phison E18 on Linux, experimental on Windows and on other Phison controllers. For many other controllers, NVMe, SATA and USB, SSID has reads with the maker's own commands, each behind its own button and [all experimental](docs/LIMITS.md#what-ssid-sends-to-a-drive): most were tested with made-up drives only. The rest comes from a [report by VLO's tools](docs/CONTROLLERS.md#vlos-tools) that you open in SSID.

![Erase counts and bad blocks of an example report, as a chart and a block map](docs/images/wear.webp)

**Your colors.** Dark, medium and light themes, 5 accent colors and 16 metal tones.

![The same screen in four of the looks: Petrol, Cobalt, Jade and Crimson](docs/images/looks.webp)

The pictures show made-up drives. On a real Phison drive, the flash layout appears after you press the button for it.

## What it does not do

- **It does not read the flash of a Phison drive by itself.** For that it first has to send the drive [a request whose effect is not known](docs/LIMITS.md#what-ssid-sends-to-a-drive), so it waits until you press the button for it. If your computer runs from that drive, save your work first: the PC may freeze.
- **It does not show the flash layout of every drive.** Phison E18 and E27T and Silicon Motion SM2262 drives were read for real, and so were an Intel H10 and an Intel H20 on Linux and one Phison E21 in a USB enclosure on Windows. Everything but the first three is experimental, and some of those reads send the controller a request or change a setting of the drive: read the line beside the button and save your files first. SSID opens the lock of no controller, so a locked one shows less. On a Phison drive the flash generation comes from the flash ID where SSID can read it and knows it. Without that, an E18 or E27T is named by comparing its block and page counts with drives whose flash ID is known, marked "matched from the layout", and where the counts match none, SSID says what it read. Other Phison and Silicon Motion NVMe controllers are marked "Experimental": SSID has had too little testing on them, so their values can still be wrong.
- **It has no command that writes, erases or trims sectors,** the places where your files are. What some reads send to the controller instead is [listed here](docs/LIMITS.md#what-ssid-sends-to-a-drive).
- **It does not measure speed.** Clocks and flash speed are settings that the controller reports.
- **SMART values of SATA drives are new.** No real SATA drive has been read yet, only made-up data and one emulated drive on Linux.
- **PCIe speed and lanes were compared with a second tool on two drives only,** one on Windows and one on Linux. Both agreed.
- **Linux is less tested than Windows.** There SSID has read a Phison E18, a Phison E27T, an Intel H10 and an Intel H20 with its own code, and name and health through one ASMedia USB enclosure. The views for driver, connection, host memory and filters ran on these four drives. For USB, Thunderbolt and SATA drives these views were tested only with made-up data.

More: [controllers and what was tested](docs/CONTROLLERS.md) · [USB enclosures](docs/USB-ENCLOSURES.md) · [all limits](docs/LIMITS.md)

## Start

**Windows** needs no installer. Unzip and open `SSID.exe`. Reading the controller and flash needs administrator rights, and SSID offers to restart with them.

**Linux** needs glibc 2.39 (Ubuntu 24.04 or newer) and WebKitGTK 4.1:

```sh
sudo apt install libwebkit2gtk-4.1-0 pkexec
tar xzf SSID-0.1.2-linux-x64.tar.gz
cd SSID-0.1.2-linux-x64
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

Without `--features vlo-page-only` the Windows build can also download VLO's tools and start some of them for you. The tools that write their requests to a sector are not among those it starts.

| Folder | What is in it |
|---|---|
| `apps/desktop` | The app: window, drive reads, page and its tests |
| `apps/cli` | The same decoding without a window: one JSON request per line |
| `crates` | Shared parts: ways to reach a drive, the commands of each controller maker, page decoding, VLO reports |
| `packaging/linux` | Installer and menu entry |
| `docs` | Controllers, enclosures, limits and pictures |

## License

MIT, see [LICENSE](LICENSE). Libraries, fonts and icons have their own licenses: [THIRD-PARTY.md](THIRD-PARTY.md) and [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt).
