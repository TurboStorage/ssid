# Controllers

Every NVMe drive shows its standard data: identity, health, temperatures, error log, firmware slots, features, power states, encryption support, Sanitize state and host memory.

What more it shows depends on the controller. "SSID" means it reads this without another tool. On a Phison drive it does that only after you [press the button for it](LIMITS.md#what-ssid-sends-to-a-drive). "Report" means you run a Windows tool by VLO and open the file it saves in SSID. "Experimental" means SSID has had too little testing on that controller, so its values can still be wrong. It shows only values that pass its checks.

| Controller | Read by SSID | From a VLO report | Tested |
|---|---|---|---|
| Phison E18, E27T | After you press the button: controller, firmware, flash maker and layout, clocks, cycle limit, DRAM (E18) | Flash IDs, bad blocks, erase counts | E18 and E27T drives on Windows and Linux |
| Phison NVMe, other | After you press the button, experimental: controller, firmware, flash maker, channels, dies, clocks | Flash, bad blocks, erase counts | One E21 drive in a USB enclosure, on Windows. Reports from E12, E13, E16, E21 and E26 drives |
| Silicon Motion SM2262 | Flash IDs, erase counts, bad block maps, extended health, DRAM type and maker | The same | Intel 760p, on Windows and Linux |
| Silicon Motion NVMe, other | Experimental: controller, firmware, flash IDs, channels | Flash | Saved reports |
| Maxio MAP1602 | | Flash | One saved report. SSID does not name the controller |
| Realtek RL6447 | | Flash | Four saved reports |
| InnoGrit | | Flash | Three saved reports |
| JMicron | | Flash | VLO's sample reports only |
| Phison SATA, TenaFe, Marvell 88NV1120 and 88NV1160 | | Flash, where the report has a known layout | Not tested |
| Marvell 88SS1092 | Standard data only. Its flash cannot be read yet | No tool | Plextor M9P Plus, on Windows |
| SanDisk and WD | Standard data only. Their flash cannot be read yet | No tool | |

It does not matter who sells the drive. SSID goes by the controller's PCI ID, and knows the Seagate, Kingston, Longsys, Shichuangyi, Intel and Enmotus drives whose Phison or Silicon Motion controller is publicly listed. If a drive shares a page SSID does not know, SSID says so and lets you save the page.

On Linux, SSID has read a Phison E18 and a Phison E27T drive with its own code. The Intel 760p was read on Linux through nvme-cli only.

## VLO's tools

The tools are by VLO (Vadim Ochkin): <http://vlo.name:3000/ssdtool/>. SSID opens that page and imports the reports. It contains none of VLO's files and is not affiliated with VLO or with any drive or controller maker.

- They run on Windows only.
- Some of them unlock a controller or load a program into it while they run, and some change or erase drives. Read VLO's notes first and use them only on a drive you have a backup of.
