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
- **Silicon Motion NVMe:** the maker's command that reads a page from the controller.
- **USB enclosures:** the adapter maker's commands that pass these questions on to the drive, and one that asks the adapter for its firmware version.

**Phison drives: only when you press "Read the flash layout" or "Read the flash ID"**

- The controller gives out its information page only right after one fixed request that has no public documentation. What that request does inside the drive is not known. It carries none of your data and no address.
- There are two pages, the information page and the flash ID page. Each has its own button, and each press sends the same fixed request before its page.
- The flash ID read ran on one E18 drive, on Linux. On Windows and on every other Phison controller it is experimental: it was not tried on a real drive. SSID does not read it through a USB adapter.
- One press sends the request once and then reads the page once. Nothing is repeated, also when the drive refuses or does not answer. It is the same on Windows and Linux.
- For a drive inside the computer, 512 zero bytes go with the request. Through a USB enclosure no data goes with it.
- The pages the controller keeps locked are still locked afterwards.
- If your computer runs from that drive, save your work first: the PC may freeze.
- Phison controllers that SSID was not tested with get the same two commands. They are marked "Experimental".
- Earlier builds of SSID read E18 and E27T drives with the same two commands. The button itself was tested with made-up drives only.
- 0.1.0, and 0.1.1 built before 2026-12-25 20:41 UTC, send this request in every check, without asking first. On Linux those versions could send it again and also tried a second form of it. Download SSID again. The new 0.1.1 shows when it was built under Settings, About.

**Reads with a maker's own commands: only when you press the button of one**

The card "Flash read with the maker's own commands" has one button for each kind of controller. Nothing in it starts by itself, and the line beside each button says what goes to the drive.

- **All of them are experimental.** Most were tested with made-up drives only. On real drives SSID ran three of them: the Silicon Motion read on an Intel 760p, and on Linux on an Intel H10 and an Intel H20; the flash ID and four logs of one locked Phison E18, on Linux; and on that E18 the start of the longer Phison read, which stops at a locked controller. What a maker's command changes inside a drive is often not known. Save your files first.
- **Some reads are left out on purpose.** The notes to VLO's tools say that a few pages halted drives or may do so: the telemetry log on Phison E13, E21 and E27 controllers, one flash page on the E21, and the flash IDs behind the first four of a Maxio MAP1602. SSID does not ask for these, and like VLO's tool it does not ask an E26 for the maker's health log. It asks for the list of commands and the telemetry log only where the drive says that it has them.
- **No read writes, erases or trims a sector.** SSID has no such command, and it checks every command of a maker's read against that before the command goes out.
- **Some reads send something to the controller.** The line beside the button says so. Maxio, TenaFe and Marvell controllers get requests of 512 bytes or 4 KB that say which page to read. JMicron controllers get such requests too, and a setting that opens the maker's read commands. That setting cannot be read, so SSID cannot set it back, and nobody knows whether it stays after power off. SandForce controllers get their requests in SMART log E0h, which is their command channel. Phison and Realtek controllers get a command without data of yours whose effect is not known. Some reads turn SMART on. If it was off before, SSID turns it off again and checks it. If the drive does not say whether it was on, SSID leaves it on and tells you.
- **No read for these:** Phison SATA controllers from the S12 on, and the lists of bad blocks and erase counts of the older ones, Silicon Motion SATA controllers, their older USB controllers, and SD and CompactFlash cards. For those you can open a VLO report, where SSID knows its layout.
- The commands of one maker can do something else in a controller of another one. If the drive does not say that it has a controller of that maker, SSID sends nothing, says which controller it found and what would go out, and asks you a second time. It also asks again before it sends data to a drive the computer is using or runs from.
- The reads for ASMedia and JMicron USB adapters ask the adapter, not the drive in it. SSID knows the adapter's maker by its USB number. It does not offer the read for an adapter of another maker, and if the number is not known, it asks a second time. The saved copy of the adapter's firmware can hold its serial number.
- **Locks.** SSID opens the lock of no controller, so a locked Phison, Marvell, SandForce or Maxio controller shows less or nothing. It sends no command that loads firmware or a program. JMicron drives get a setting that makes them take the maker's read commands, and a JMF670 also a request for it.
- Through a USB adapter these reads work for NVMe drives with a Realtek or JMicron chip in the adapter, for pages of up to 4 KB, and never with data to the drive.
- The raw answers can be saved. They can hold the drive's serial number, so look at them before you share them.

A drive can refuse a command. It counts that in its own error log, so its error counter can go up after a check.

## By system

**Windows**

- SSID shows the PCIe speed and lanes that Windows reports. HWiNFO 8.70 gave the same numbers as SSID 0.1.1 for one drive, a Plextor M9P Plus: PCIe 3.0 x4 now and at most, at rest and right after a read. A drive that runs below its full link has not been compared.
- Windows does not tell the speed of a Thunderbolt cable, only the generation of both ends.
- Filters at the file system, such as virus scanners, are not listed.

**Linux**

- SSID has read a Phison E18, a Phison E27T, an Intel H10 and an Intel H20 with its own code. Of the H10 and the H20 it read the flash half only; the Optane half was not connected. The Intel 760p was read on Linux through nvme-cli only.
- The Linux views for driver, connection, host memory, and filter drivers ran on these four drives, which have no filter drivers. The same views for USB, Thunderbolt, and SATA drives, and for layers such as encryption or RAID, were tested only with made-up data.
- On Linux, `lspci` 3.14.0 gave the same PCIe speed and lanes as SSID 0.1.0 for one drive, a Phison E18: PCIe 4.0 x4 now and at most, at rest and right after a read.
