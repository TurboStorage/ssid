# Drives in USB enclosures

SSID goes by the chip in the enclosure. "Experimental" means SSID has had too little testing on that chip, so its values can still be wrong.

| Chip | What SSID reads | Tested |
|---|---|---|
| Realtek RTL9210 | Everything a slot would show, except the PCIe link | Two enclosures on Windows. Experimental on Linux |
| ASMedia ASM236x | Name and health | Two enclosures on Windows, one of them on Linux |
| JMicron | Experimental: name, health and standard pages | Not tested |
| Other | What the system reports | |

The flash layout also depends on the [controller](CONTROLLERS.md) of the drive inside. An adapter that stops answering is sent nothing more until it is plugged in again or SSID is restarted.
