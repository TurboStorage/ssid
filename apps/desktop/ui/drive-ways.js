"use strict";
/* How the computer reaches a drive, in words: the drivers, each link on its own with the slowest one named, and the computer memory a drive borrows. */
const DriveWays = (() => {
  // GB/s of one PCIe lane by generation, after its line code.
  const LANE = [0, 0.25, 0.5, 0.985, 1.969, 3.938, 7.563, 15.125];
  const number = (value) => Number(value.toFixed(1)).toLocaleString("en-US");
  const pcie = (speed, width) => Number(speed) && Number(width) ? { text: "PCIe " + speed + ".0 x" + width, gbs: LANE[speed] ? LANE[speed] * width : null } : null;
  const now = (disk) => pcie(disk.currentLinkSpeed, disk.currentLinkWidth), best = (disk) => pcie(disk.maxLinkSpeed, disk.maxLinkWidth);

  /* ---- Links ---- */
  /* What the cable carries: the rate on the wire, and GB/s after the line code (8b/10b up to 5 Gb/s, 128b/132b above; Thunderbolt's rate is already the net one). */
  function cableRate(disk) {
    const cable = disk.cable, mbps = Number(cable?.laneMbps) * Number(cable?.lanes);
    if (!mbps) return null;
    const code = cable.kind === "Thunderbolt" ? 1 : cable.laneMbps > 5000 ? 128 / 132 : cable.laneMbps === 5000 ? 0.8 : 1;
    return { wire: mbps >= 1000 ? number(mbps / 1000) + " Gb/s" : mbps + " Mb/s", gbs: mbps * code / 8000 };
  }
  const lanes = (count) => count + (count === 1 ? " lane" : " lanes");
  function cable(disk) {
    if (!disk.cable) return "";
    const rate = cableRate(disk), ends = disk.cable.ends;
    const other = ends?.port && ends.port !== ends.enclosure ? ", plugged into " + ends.port : "";
    return rate ? disk.cable.name + ", " + rate.wire + ", " + lanes(disk.cable.lanes) + other : disk.cable.name + other + ". " + (disk.cable.reason || "Its speed is not known.");
  }
  function inside(disk) {
    if (disk.linkReason) return "Not told. " + disk.linkReason;
    const link = now(disk), most = best(disk);
    return !link ? "Not told by the system" : link.text + (most && (most.gbs && link.gbs ? most.gbs > link.gbs * 1.01 : most.text !== link.text) ? " now, " + most.text + " at most" : most ? ", the most this drive can do" : "");
  }
  /* The slowest link SSID can see. A link that is not told is said so, because it could be slower still. */
  function limit(disk) {
    const told = now(disk), link = told?.gbs ? told : null, rate = cableRate(disk), gigabits = (step) => number(step.gbs * 8) + " Gb/s";
    if (!disk.cable) return link ? link.text + ", " + gigabits(link) : "";
    if (rate && link) return rate.gbs < link.gbs ? "The cable, " + rate.wire : "The PCIe link inside, " + gigabits(link);
    if (rate) return "The cable, " + rate.wire + ", of what SSID can see. The link inside is not told.";
    if (link) return "The PCIe link inside, " + gigabits(link) + ", of what SSID can see. The cable's speed is not told.";
    return "Not known, because neither link is told";
  }
  /* One or two words for the cards and the drawing. */
  function short(disk) {
    const rate = cableRate(disk);
    if (disk.cable?.kind === "USB") return rate ? "USB " + rate.wire : "USB";
    return String(disk.cable?.name || "").replace("Thunderbolt 4 or USB4", "USB4 or TB4");
  }

  /* ---- Drivers ---- */
  const file = (service) => /^(disk|nvmedisk)$/i.test(service) ? service.toLowerCase() + ".sys" : service;
  const said = (part) => [file(part.service), part.version].filter(Boolean).join(" ") + (part.maker ? ", " + part.maker : "");
  function driver(disk) {
    const d = disk.driver;
    if (!d) return { name: "Not known", path: "The system did not say which driver serves this drive.", detail: "" };
    const same = d.disk && d.disk.service === d.service;
    return { name: d.short || d.name, path: d.path || "", detail: !d.service ? "" : "Controller: " + said(d) + "." + (same ? " It serves the disk too." : d.disk?.service ? " Disk: " + said(d.disk) + "." : " Disk: no driver listed.") };
  }

  /* ---- Filter drivers and layers ---- */
  const known = (list) => Array.isArray(list) ? list : [];
  const named = (list) => list.map((f) => f.service + (f.builtIn ? "" : " (" + (f.maker || "maker not named") + ")")).join(", ");
  function filters(disk) {
    if (!disk.filters) return { name: "Not known", note: "The system did not list what sits on this drive.", foreign: 0 };
    const own = known(disk.filters.disk), volumes = known(disk.filters.volumes), all = [...own, ...volumes], foreign = all.filter((f, i) => !f.builtIn && all.findIndex((other) => other.service === f.service) === i);
    const note = [own.length && "On the disk: " + named(own) + ".", volumes.length ? "On its volumes: " + named(volumes) + "." : own.length && "On its volumes: none found."].filter(Boolean).join(" ");
    if (!all.length) return { name: "None", note: "No filter sits on the disk or its volumes.", foreign: 0 };
    return { name: foreign.length ? foreign.map((f) => f.service).slice(0, 2).join(", ") + (foreign.length > 2 ? " and " + (foreign.length - 2) + " more" : "") : disk.linuxDevice ? [...new Set(all.map((f) => f.service))].slice(0, 2).join(", ") : "Only Windows' own", note, foreign: foreign.length };
  }
  /* One line for the table: every filter with what it is, its maker and version. */
  const filterList = (list) => known(list).map((f) => f.service + " (" + [f.description, f.maker, f.version].filter(Boolean).join(", ") + ")").join("; ") || "None";

  /* ---- Host memory ---- */
  const size = (kib) => kib >= 1024 ? number(kib / 1024) + " MB" : kib + " KB";
  /* Four facts: what the drive asks for, what it needs at least, whether it is switched on, and how much it got. `result` is a check of this drive. */
  function hostMemory(disk, result) {
    const usb = disk.cable?.kind === "USB" || disk.bus === "USB", c = result?.nvmeDetail?.controller, got = result?.nvmeDetail?.hostMemory;
    const wanted = c?.hostMemoryPreferredKiB ?? disk.hostMemory?.wantedKiB, least = c?.hostMemoryMinimumKiB ?? disk.hostMemory?.leastKiB;
    if (wanted == null) return { name: "Not known", state: null, asks: "", note: /administrator/i.test(disk.driver?.reason || "") ? "Reading it needs administrator rights." : usb ? "This USB adapter does not pass on the drive's own page." : /nvme/i.test(disk.bus || "") ? "The drive's own page was not read." : "Only NVMe drives can borrow computer memory." };
    if (!wanted) return { name: "Not used", state: false, asks: "", note: "The drive asks for no computer memory." };
    const asks = "Asks for " + size(wanted) + (least ? least === wanted ? " and needs all of it." : ", needs at least " + size(least) + "." : "."), design = " Over USB a drive has no way to the computer's memory.";
    if (got?.on === true) return { name: got.gotKiB ? "On, " + size(got.gotKiB) : "On", state: true, asks, note: asks + (got.gotKiB ? " It got " + size(got.gotKiB) + (got.pieces > 1 ? " in " + got.pieces + " pieces" : "") + ", by the drive's own answer." : got.source === "system" ? " Linux says the drive took it, but not how much." : " The drive did not say how much it got.") };
    if (got?.on === false) return { name: "Off", state: false, asks, note: asks + (got.source === "system" ? " Linux did not switch it on." : " The drive says it is off.") + (usb ? design : "") };
    if (!result) return { name: disk.controllerToken ? "Not read yet" : "Not known", state: null, asks, note: asks + (disk.controllerToken ? " Check SSD reads whether it gets any." : usb ? " This adapter does not pass on the setting." + design : " The setting was not read.") };
    return { name: "Not known", state: null, asks, note: asks + " The storage driver did not pass on the setting." + (usb ? design : "") };
  }

  /* ---- BitLocker ---- */
  const CIPHERS = { Aes128: "AES 128", Aes256: "AES 256", XtsAes128: "XTS-AES 128", XtsAes256: "XTS-AES 256", Hardware: "by the drive itself" };
  /* One volume in plain words. Windows gives its state, protection, lock, progress and cipher as separate names. */
  function bitlockerVolume(v) {
    const status = v.volumeStatus || "", share = v.encryptionPercentage == null ? "" : ", " + v.encryptionPercentage + "% encrypted", cipher = CIPHERS[v.encryptionMethod] ? ", " + CIPHERS[v.encryptionMethod] : "";
    const guard = v.protectionStatus === "On" ? ", protection on" : v.protectionStatus === "Off" ? ", protection off" : "";
    const words = v.reason === "administrator-required" ? "Needs administrator rights"
      : v.lockStatus === "Locked" ? "Encrypted and locked"
      : status === "FullyDecrypted" ? "Not encrypted"
      : status.startsWith("FullyEncrypted") ? "Encrypted" + guard + cipher
      : /^(En|De)cryptionInProgress$/.test(status) ? (status[0] === "E" ? "Being encrypted" : "Being decrypted") + share + guard
      : /^(En|De)cryptionPaused$/.test(status) ? (status[0] === "E" ? "Encryption paused" : "Decryption paused") + share + guard
      : "Unknown";
    return (v.mountPoint ? v.mountPoint + " " : "") + words;
  }
  const bitlocker = (disk) => !disk.driveLetters?.length ? "No volume with a drive letter" : known(disk.bitlockerVolumes).map(bitlockerVolume).join("; ") || "Unknown";
  // SanDisk and WD controllers and Marvell's 88SS1092 and 88SS1093: neither SSID nor VLO's tools have a flash read for them.
  // A drive maker can put its own number on the controller; the board's number then names the chip.
  function noFlashRead(disk) {
    return [disk.pciController, disk.boardController].some((id) => /^(15b7:|1b4b:109[23]$)/i.test(id || ""));
  }

  function bitlockerTone(text) {
    if (/protection off|Being |paused/.test(text)) return "warn";
    return /: Encrypted/.test(text) ? "on" : /Not encrypted/.test(text) ? "no" : "none";
  }

  const hostMemoryLine = (disk, result) => { const { name, note } = hostMemory(disk, result); return name + ". " + note; };
  /* The rows of a drive's details are drawn with the drive list. A check brings the answer later, so the row that waited for it is written again. */
  function tellHostMemory(rows, disk, result) {
    for (const row of rows) if (row.firstChild.textContent === "Host memory") row.lastChild.textContent = hostMemoryLine(disk, result);
  }

  return { cable, cableRate, inside, limit, short, driver, filters, filterList, hostMemory, hostMemoryLine, tellHostMemory, bitlocker, bitlockerTone, noFlashRead, now, best };
})();
if (typeof module !== "undefined") module.exports = DriveWays;
