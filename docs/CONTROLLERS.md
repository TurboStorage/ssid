# Controllers

SSID can also open some files that were saved from a flash chip or a drive: flash parameter pages, Phison firmware files and saved SandForce settings.

Every NVMe drive shows its standard data: identity, health, temperatures, error log, firmware slots, features, power states, encryption support, Sanitize state and host memory.

What more it shows depends on the controller. "SSID" means it reads this without another tool. On a Phison drive it does that only after you [press the button for it](LIMITS.md#what-ssid-sends-to-a-drive). "Report" means you run a Windows tool by VLO and open the file it saves in SSID. "Experimental" means SSID has had too little testing on that controller, so its values can still be wrong. It shows only values that pass its checks. "With its own button" means the card "Flash read with the maker's own commands": a line beside each button says what goes to the drive before you press it, and none of these reads starts by itself. "Made-up drives only" means that SSID sends the same commands as VLO's tool for that controller and finds the same values in the same answers, but that nobody has tried it on a real drive.

| Controller | Read by SSID | From a VLO report | Tested |
|---|---|---|---|
| Phison E18, E27T | After you press the button: controller, firmware, flash maker, cell type and layout counts, flash ID with a second button (E18 on Linux; experimental on Windows and on the E27T), the flash generation from the ID, or else matched from the layout counts, clocks, cycle limit, DRAM (E18) | The ID of every flash chip, bad blocks, erase counts | E18 and E27T drives on Windows and Linux |
| Phison NVMe, other | After you press the button, experimental: controller, firmware, flash maker, channels, dies, clocks, and the flash ID with a second button (not through a USB adapter). With a button of its own, for controllers that are not locked, from the E7 to the E31: every flash ID, bad blocks, erase counts, health values | Flash, bad blocks, erase counts | One E21 drive in a USB enclosure, on Windows. Reports from E12, E13, E16, E21 and E26 drives |
| Phison SATA S5, S8, S9, S10 and S11 | With its own button, experimental: flash IDs, layout, firmware, and on the S10 counters of wear and bad blocks | Flash, where the report has a known layout | Made-up drives only |
| Phison USB sticks and portable SSDs (PS22xx, U17, U18, U21) | With its own button, experimental: flash IDs, and on the U17, U18 and U21 layout and health values | Flash, where the report has a known layout | Made-up drives only |
| Silicon Motion SM2262 | Flash IDs, erase counts, bad block maps, extended health, DRAM type and maker | The same | Intel 760p, on Windows and Linux |
| Silicon Motion SM2263 and SM2265 in the flash half of an Intel H10 or H20 | With its own button: controller, flash IDs, layout, the erase count of every block group and the maker's health counters. Experimental on Windows. The Optane half is not read this way | Flash | One Intel H10 and one Intel H20, on Linux |
| Silicon Motion NVMe, other | Experimental: controller, firmware, flash IDs, channels. With its own button also erase counts, bad blocks and the system block | Flash | Saved reports |
| Silicon Motion SM2320, SM2322 and SM2324 (portable SSDs and USB sticks) | With its own button, experimental: flash IDs and layout | Flash | Made-up drives only |
| Phison SATA S12, S13 and S17, Silicon Motion SATA | SMART values. No read of the flash | Flash, where the report has a known layout | Made-up drives only |
| Maxio NVMe | With its own button, experimental: flash IDs, layout, erase counts, bad blocks | Flash | Made-up drives only. One saved report |
| Realtek NVMe and SATA | With its own button, experimental: flash IDs, firmware names, layout; SATA also bad blocks and erase counts | Flash | Made-up drives only. Four saved reports |
| InnoGrit | With its own button, experimental: flash information, bad block counts, health values | Flash | Made-up drives only. Three saved reports |
| JMicron and older Maxio SATA | With its own button, experimental: controller, flash name and parameters, firmware text, flash IDs on some | Flash | Made-up drives only. VLO's sample reports |
| TenaFe, Marvell 88NV1120 and 88NV1160, Yeestor, Indilinx, SandForce | With its own button, experimental: flash IDs and layout, and what else the controller gives. A locked Marvell or SandForce drive stays locked and shows little | Flash, where the report has a known layout | Made-up drives only |
| ASMedia and JMicron USB adapters | With its own button, experimental: the adapter's firmware version and a copy of its firmware; JMicron also the chip name | No | Made-up adapters only |
| Every SATA drive | With its own button, experimental: what the drive says about TRIM | No | Made-up drives only |
| Marvell 88SS1092 | Standard data only. Its flash cannot be read yet | No tool | Plextor M9P Plus, on Windows |
| SanDisk and WD | Standard data only. Their flash cannot be read yet | No tool | |

It does not matter who sells the drive. SSID goes by the controller's PCI ID, and knows the Seagate, Kingston, Longsys, Shichuangyi, Intel and Enmotus drives whose Phison or Silicon Motion controller is publicly listed. If a drive shares a page SSID does not know, SSID says so and lets you save the page.

On Linux, SSID has read a Phison E18, a Phison E27T, an Intel H10 and an Intel H20 with its own code. The Intel 760p was read on Linux through nvme-cli only.

## VLO's tools

The tools are by VLO (Vadim Ochkin): <http://vlo.name:3000/ssdtool/>. SSID opens that page and imports the reports. It contains none of VLO's files and is not affiliated with VLO or with any drive or controller maker.

- They run on Windows only.
- Some of them unlock a controller or load a program into it while they run, and some change or erase drives. Read VLO's notes first and use them only on a drive you have a backup of.
