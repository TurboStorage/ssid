# SSID

SSID shows what is inside an SSD: the controller, the flash and how it is laid out, health, temperature, wear and settings, on one screen. It runs on Windows and Linux.

SSID itself only reads. It has no command that writes to a drive, erases it or changes a setting.

## What it reads

Every NVMe drive: identity, health, temperatures over time, error log, firmware slots, features, power states, encryption support and Sanitize state, and how much of the computer's memory it asks for (host memory), whether that is on, and how much it got.

Every drive, NVMe or not:

- **Storage driver:** its name, version and maker, and the way a read takes, such as classic or native NVMe on Windows.
- **Connection:** each link of an external drive on its own, USB or Thunderbolt outside and PCIe inside, with the slowest one named. What a system does not tell is said so.
- **Filter drivers:** what sits on the disk and its volumes, such as encryption, snapshots, volume groups or RAID.

SATA drives show what the system reports about them.

### Drives in USB enclosures

SSID goes by the chip in the enclosure.

| Chip | What SSID reads | Tested |
|---|---|---|
| Realtek RTL9210 | Everything a slot would show, except the PCIe link | Two enclosures on Windows. Experimental on Linux |
| ASMedia ASM236x | Name and health | Two enclosures on Windows, one of them on Linux |
| JMicron | Experimental: name, health and standard pages | Not tested |
| Other | What the system reports | |

The flash layout also depends on the controller of the drive inside, as below. An adapter that stops answering is sent nothing more until it is plugged in again or SSID is restarted.

### Flash and controller

What more it shows depends on the controller. "SSID" means it reads this by itself. "Report" means you run a Windows tool by VLO and open the file it saves in SSID. "Experimental" means SSID was never tested with that controller: it shows only values that pass its checks, and they can still be wrong.

| Controller | Read by SSID | From a VLO report | Tested |
|---|---|---|---|
| Phison E18, E27T | Controller, firmware, flash maker and layout, clocks, cycle limit, DRAM (E18) | Flash IDs, bad blocks, erase counts | E18 and E27T drives on Windows and Linux |
| Phison NVMe, other | Experimental: controller, firmware, flash maker, channels, dies, clocks | Flash, bad blocks, erase counts | One E21 drive in a USB enclosure, on Windows. Reports from E12, E13, E16, E21 and E26 drives |
| Silicon Motion SM2262 | Flash IDs, erase counts, bad block maps, extended health, DRAM type and maker | The same | Intel 760p, on Windows and Linux |
| Silicon Motion NVMe, other | Experimental: controller, firmware, flash IDs, channels | Flash | Saved reports |
| Maxio MAP1602 | | Flash | One saved report. SSID does not name the controller |
| Realtek RL6447 | | Flash | Four saved reports |
| InnoGrit | | Flash | Three saved reports |
| JMicron | | Flash | VLO's sample reports only |
| Phison SATA, TenaFe, Marvell | | Flash, where the report has a known layout | Not tested |

It does not matter who sells the drive. SSID goes by the controller's PCI ID, and knows the Seagate, Kingston, Longsys, Shichuangyi, Intel and Enmotus drives whose Phison or Silicon Motion controller is publicly listed. If a drive shares a page SSID does not know, SSID says so and lets you save the page.

The drive your computer runs from can be read too. Save your work first, as with any tool that talks to a drive directly.

Erase counts are explained next to the numbers. A Sanitize that stands still is called out with how long it has stood there.

## Start it

Check the download against `SHA256SUMS.txt`.

**Windows 11, 64-bit.** There is no installer. Unzip and open `SSID.exe`. The file is not signed, so Windows SmartScreen warns the first time. Reading the controller and flash needs administrator rights, and SSID offers to restart with them.

**Linux, 64-bit.** Built on Ubuntu 24.04. It needs that or newer, or another system with glibc 2.39 and WebKitGTK 4.1:

```sh
sudo apt install libwebkit2gtk-4.1-0 pkexec
tar xzf SSID-0.1.0-linux-x64.tar.gz
cd SSID-0.1.0-linux-x64
sudo ./install.sh
```

Then open SSID from the menu. Reading inside a drive needs administrator rights: SSID offers to ask, and your system shows its own password window. The window of SSID keeps your own rights, and a helper without a window does the reading. Only the installed copy gets these rights, because nobody but root can change it. `sudo ./install.sh --remove` takes SSID off again.

You can also start `./ssid` without installing it. Then it shows the drive list, drivers and links.

## Limits

- A drive that does not share its flash layout shows only the standard data.
- Windows does not tell the speed of a Thunderbolt cable, only the generation of both ends. Filters at the file system, such as virus scanners, are not listed.
- On Linux, version 0.1.0 has read a Phison E18 and a Phison E27T drive with its own code. The Intel 760p was read on Linux through nvme-cli only.
- The Linux views for driver, connection, host memory, and filter drivers ran on those two drives, which have no filter drivers. The same views for USB, Thunderbolt, and SATA drives, and for layers such as encryption or RAID, were tested only with made-up data.
- On Linux there is no screenshot button.
- SATA drives show no SMART details.
- Values come from the drive. SSID does not measure speed or clocks.
- VLO's tools run on Windows only.
- Some of VLO's tools unlock a controller or load a program into it while they run, and some change or erase drives. Read VLO's notes first and use them only on a drive you have a backup of.
- SSID can answer questions about a drive with a language model that you set up yourself. Without one, nothing is sent.

## VLO's tools

The tools are by VLO (Vadim Ochkin): <http://vlo.name:3000/ssdtool/>. SSID opens that page and imports the reports. It contains none of VLO's files and is not affiliated with VLO or with any drive or controller maker.

## Build

Install [Rust](https://rustup.rs). On Linux also install `libwebkit2gtk-4.1-dev`, `libgtk-3-dev` and `libdbus-1-dev`.

```sh
cargo build --release --locked -p ssid-desktop --features vlo-page-only
cargo test --workspace --locked
node --test "apps/desktop/tests/*.test.mjs"
```

Without `--features vlo-page-only` the Windows build can also download VLO's reading tools and start them for you.

## License

MIT, see [LICENSE](LICENSE). Libraries, fonts and icons have their own licenses: [THIRD-PARTY.md](THIRD-PARTY.md) and [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt).
