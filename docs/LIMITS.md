# Limits

**All systems**

- A drive that does not share its flash layout shows only the standard data.
- Values come from the drive. SSID does not measure speed or clocks.
- SATA drives show what the system reports about them, and no SMART details.
- SSID can answer questions about a drive with a language model that you set up yourself. Without one, nothing is sent.

**Windows**

- The PCIe numbers have no second source yet. SSID shows what Windows reports, and we have not confirmed it with an independent tool.
- Windows does not tell the speed of a Thunderbolt cable, only the generation of both ends.
- Filters at the file system, such as virus scanners, are not listed.

**Linux**

- Version 0.1.0 has read a Phison E18 and a Phison E27T drive with its own code. The Intel 760p was read on Linux through nvme-cli only.
- The Linux views for driver, connection, host memory, and filter drivers ran on those two drives, which have no filter drivers. The same views for USB, Thunderbolt, and SATA drives, and for layers such as encryption or RAID, were tested only with made-up data.
- In version 0.1.0 the part "Drive details from Linux" keeps saying "Host memory: Not read yet" after a check. The Host memory view above it shows the right answer.
- There is no screenshot button.
