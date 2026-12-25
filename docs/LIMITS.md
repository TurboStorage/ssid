# Limits

**All systems**

- A drive that does not share its flash layout shows only the standard data.
- Values come from the drive. SSID does not measure speed or clocks.
- SATA drives show their SMART values. No real SATA drive has been read yet: this was tested with made-up data and with one emulated drive on Linux, where smartctl 7.5 gave the same values. What a raw value means is up to the maker, so SSID names only the ones that makers share and gives no verdict of its own. When only Windows calls such a drive healthy, SSID says so: "Healthy, says Windows". A SATA drive in a USB enclosure shows what the system reports.
- When a drive stops answering, SSID keeps its last health values and marks them as old. It also refuses answers that are empty or hold one repeated byte. Both were tested with made-up data only.
- SSID can answer questions about a drive with a language model that you set up yourself. Without one, nothing is sent.

## What SSID sends to a drive

A check asks a drive only for data. What it sends:

- Standard questions: Identify, log pages, settings as they are now, the list of security protocols and TCG Level 0 Discovery. For SATA drives: Identify and SMART values.
- **Silicon Motion:** the maker's command that reads a page from the controller.
- **USB enclosures:** the adapter maker's commands that pass these questions on to the drive, and one that asks the adapter for its firmware version.

**Phison drives: only when you press "Read the flash layout"**

- The controller gives out its information page only right after one fixed request that has no public documentation. What that request does inside the drive is not known. It carries none of your data and no address.
- One press sends the request once and then reads the page once. Nothing is repeated, also when the drive refuses or does not answer. It is the same on Windows and Linux.
- For a drive inside the computer, 512 zero bytes go with the request. Through a USB enclosure no data goes with it.
- The pages the controller keeps locked are still locked afterwards.
- If your computer runs from that drive, save your work first: the PC may freeze.
- Phison controllers that SSID was not tested with get the same two commands. They are marked "Experimental".
- Earlier builds of SSID read E18 and E27T drives with the same two commands. The button itself was tested with made-up drives only.
- 0.1.0, and 0.1.1 built before 2026-12-25 20:41 UTC, send this request in every check, without asking first. On Linux those versions could send it again and also tried a second form of it. Download SSID again. The new 0.1.1 shows when it was built under Settings, About.

A drive can refuse a command. It counts that in its own error log, so its error counter can go up after a check.

## By system

**Windows**

- SSID shows the PCIe speed and lanes that Windows reports. HWiNFO 8.70 gave the same numbers as SSID 0.1.1 for one drive, a Plextor M9P Plus: PCIe 3.0 x4 now and at most, at rest and right after a read. A drive that runs below its full link has not been compared.
- Windows does not tell the speed of a Thunderbolt cable, only the generation of both ends.
- Filters at the file system, such as virus scanners, are not listed.

**Linux**

- SSID has read a Phison E18 and a Phison E27T drive with its own code. The Intel 760p was read on Linux through nvme-cli only.
- The Linux views for driver, connection, host memory, and filter drivers ran on those two drives, which have no filter drivers. The same views for USB, Thunderbolt, and SATA drives, and for layers such as encryption or RAID, were tested only with made-up data.
- On Linux, `lspci` 3.14.0 gave the same PCIe speed and lanes as SSID 0.1.0 for one drive, a Phison E18: PCIe 4.0 x4 now and at most, at rest and right after a read.
