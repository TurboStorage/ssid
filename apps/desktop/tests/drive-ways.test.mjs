// Run with: node --test apps/desktop/tests/drive-ways.test.mjs
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import test from "node:test";
const Ways = createRequire(import.meta.url)("../ui/drive-ways.js");

const usb = (laneMbps, lanes, name) => ({ bus: "USB", linkReason: "The USB adapter hides the drive's own link.", cable: { kind: "USB", name, laneMbps, lanes, ends: null, reason: laneMbps ? null : "Windows does not tell the speed of this cable." } });
const gen3 = { currentLinkSpeed: 3, currentLinkWidth: 4, maxLinkSpeed: 4, maxLinkWidth: 4 };
const thunderbolt = (laneMbps, lanes) => ({ bus: "NVMe", ...gen3, cable: { kind: "Thunderbolt", name: "Thunderbolt 3", laneMbps, lanes, ends: { enclosure: "Thunderbolt 3", port: "Thunderbolt 4 or USB4" }, reason: laneMbps ? null : "Windows does not tell the speed of this cable." } });

test("each link is named with its speed and lanes", () => {
  assert.equal(Ways.cable(usb(10000, 1, "USB 3.2 Gen 2")), "USB 3.2 Gen 2, 10 Gb/s, 1 lane");
  assert.equal(Ways.cable(usb(10000, 2, "USB 3.2 Gen 2x2")), "USB 3.2 Gen 2x2, 20 Gb/s, 2 lanes");
  assert.equal(Ways.cable(usb(480, 1, "USB 2.0")), "USB 2.0, 480 Mb/s, 1 lane");
  assert.equal(Ways.cable(thunderbolt(20000, 2)), "Thunderbolt 3, 40 Gb/s, 2 lanes, plugged into Thunderbolt 4 or USB4");
  assert.equal(Ways.cable(thunderbolt(null, null)), "Thunderbolt 3, plugged into Thunderbolt 4 or USB4. Windows does not tell the speed of this cable.");
  assert.equal(Ways.cable({ bus: "NVMe", ...gen3 }), "");
  assert.equal(Ways.inside(thunderbolt(null, null)), "PCIe 3.0 x4 now, PCIe 4.0 x4 at most");
  assert.equal(Ways.inside(usb(10000, 1, "USB 3.2 Gen 2")), "Not reported. The USB adapter hides the drive's own link.");
});

test("the slowest known link is the limit, and a link that is not told is said so", () => {
  assert.equal(Ways.limit(usb(10000, 1, "USB 3.2 Gen 2")), "The cable, 10 Gb/s, of what SSID can see. The link inside is not told.");
  assert.equal(Ways.limit(thunderbolt(20000, 2)), "The PCIe link inside, 31.5 Gb/s");
  assert.equal(Ways.limit(thunderbolt(10000, 2)), "The cable, 20 Gb/s");
  assert.equal(Ways.limit(thunderbolt(null, null)), "The PCIe link inside, 31.5 Gb/s, of what SSID can see. The cable's speed is not told.");
  assert.equal(Ways.limit(usb(null, null, "USB")), "Not known, because neither link is told");
  const link = (now, most) => ({ bus: "NVMe", currentLinkSpeed: now, currentLinkWidth: 4, maxLinkSpeed: most, maxLinkWidth: 4 });
  assert.equal(Ways.inside(link(5, 6)), "PCIe 5.0 x4 now, PCIe 6.0 x4 at most");
  assert.equal(Ways.limit(link(6, 6)), "PCIe 6.0 x4, 242 Gb/s");
  assert.equal(Ways.inside(link(8, 9)), "PCIe 8.0 x4 now, PCIe 9.0 x4 at most", "a generation without a known speed still has its name");
  assert.equal(Ways.limit(link(8, 9)), "");
});

test("rates after the line code", () => {
  const near = (disk, value) => assert.ok(Math.abs(Ways.cableRate(disk).gbs - value) < 0.001, String(Ways.cableRate(disk).gbs));
  near(usb(10000, 1, ""), 1.2121);
  near(usb(5000, 1, ""), 0.5);
  near(usb(480, 1, ""), 0.06);
  near(thunderbolt(20000, 2), 5);
  assert.equal(Ways.cableRate({ bus: "NVMe" }), null);
});

const checked = (hostMemory, wanted = 65536, least = 16384) => ({ nvmeDetail: { controller: { hostMemoryPreferredKiB: wanted, hostMemoryMinimumKiB: least }, hostMemory } });
test("host memory says what is asked, whether it is on, and how much came", () => {
  const drive = { bus: "NVMe", controllerToken: "t" };
  assert.deepEqual([Ways.hostMemory(drive, checked({ on: true, gotKiB: 65536, pieces: 1, source: "drive" })).name, Ways.hostMemory(drive, checked({ on: true, gotKiB: 65536, pieces: 1, source: "drive" })).note],
    ["On, 64 MB", "Asks for 64 MB, needs at least 16 MB. It got 64 MB, by the drive's own answer."]);
  assert.equal(Ways.hostMemory(drive, checked({ on: true, gotKiB: 32768, pieces: 4, source: "drive" })).note, "Asks for 64 MB, needs at least 16 MB. It got 32 MB in 4 pieces, by the drive's own answer.");
  assert.equal(Ways.hostMemory(drive, checked({ on: true, gotKiB: null, source: "system" })).note, "Asks for 64 MB, needs at least 16 MB. Linux says the drive took it, but not how much.");
  assert.equal(Ways.hostMemory(drive, checked({ on: false, source: "drive" })).name, "Off");
  assert.equal(Ways.hostMemory(drive, checked(undefined)).note, "Asks for 64 MB, needs at least 16 MB. The storage driver did not pass on the setting.");
  assert.equal(Ways.hostMemory({ ...drive, hostMemory: { wantedKiB: 65536, leastKiB: 65536 } }).note, "Asks for 64 MB and needs all of it. Check SSD reads whether it gets any.");
  assert.equal(Ways.hostMemory(drive, checked({ on: false, source: "drive" }, 0, 0)).name, "Not used");
});

test("BitLocker in plain words", () => {
  const disk = (...volumes) => ({ driveLetters: ["C"], bitlockerVolumes: volumes.map((v) => ({ mountPoint: "C:", ...v })) }), one = (v) => Ways.bitlocker(disk(v));
  const done = { volumeStatus: "FullyEncrypted", protectionStatus: "On", lockStatus: "Unlocked", encryptionPercentage: 100, encryptionMethod: "XtsAes128" };
  for (const [volume, words, tone] of [
    [done, "C: Encrypted, protection on, XTS-AES 128", "on"],
    [{ ...done, protectionStatus: "Off" }, "C: Encrypted, protection off, XTS-AES 128", "warn"],
    [{ ...done, encryptionMethod: "Hardware" }, "C: Encrypted, protection on, by the drive itself", "on"],
    [{ volumeStatus: "FullyDecrypted", protectionStatus: "Off", lockStatus: "Unlocked", encryptionPercentage: 0, encryptionMethod: "None" }, "C: Not encrypted", "no"],
    [{ ...done, volumeStatus: "EncryptionInProgress", protectionStatus: "Off", encryptionPercentage: 45 }, "C: Being encrypted, 45% encrypted, protection off", "warn"],
    [{ ...done, volumeStatus: "DecryptionPaused", protectionStatus: "Off", encryptionPercentage: 45 }, "C: Decryption paused, 45% encrypted, protection off", "warn"],
    [{ volumeStatus: "", protectionStatus: "Unknown", lockStatus: "Locked", encryptionPercentage: null, encryptionMethod: "" }, "C: Encrypted and locked", "on"],
    [{ volumeStatus: "Unknown", reason: "administrator-required" }, "C: Needs administrator rights", "none"],
    [{ volumeStatus: "Unknown", reason: "unknown" }, "C: Unknown", "none"],
  ]) assert.deepEqual([one(volume), Ways.bitlockerTone(one(volume))], [words, tone]);
  assert.equal(Ways.bitlocker({ driveLetters: ["C", "D"], bitlockerVolumes: [{ mountPoint: "C:", ...done }, { mountPoint: "D:", volumeStatus: "FullyDecrypted" }] }), "C: Encrypted, protection on, XTS-AES 128; D: Not encrypted");
  assert.equal(Ways.bitlocker({ driveLetters: [], bitlockerVolumes: [] }), "No volume with a drive letter");
  assert.equal(Ways.bitlockerTone("No volume with a drive letter"), "none");
});

test("the row in the drive's details follows the check", () => {
  const row = (name, text) => ({ firstChild: { textContent: name }, lastChild: { textContent: text } });
  const disk = { bus: "NVMe", controllerToken: "a", linuxDevice: "/dev/nvme0n1", hostMemory: { wantedKiB: 65536, leastKiB: 16384 } };
  const rows = [row("Storage driver", "nvme"), row("Host memory", Ways.hostMemoryLine(disk)), row("Health", "Healthy")];
  assert.ok(rows[1].lastChild.textContent.startsWith("Not read yet. "));
  Ways.tellHostMemory(rows, disk, { nvmeDetail: { controller: { hostMemoryPreferredKiB: 65536, hostMemoryMinimumKiB: 16384 }, hostMemory: { on: true, gotKiB: 65536, pieces: 1, source: "drive" } } });
  assert.deepEqual(rows.map((r) => r.lastChild.textContent), ["nvme", "On, 64 MB. Asks for 64 MB, needs at least 16 MB. It got 64 MB, by the drive's own answer.", "Healthy"]);
  Ways.tellHostMemory(rows, disk, { nvmeDetail: { controller: { hostMemoryPreferredKiB: 0 } } });
  assert.equal(rows[1].lastChild.textContent, "Not used. The drive asks for no computer memory.");
});

test("over USB the drive's answer and what USB cannot do are kept apart", () => {
  const drive = { ...usb(10000, 1, "USB 3.2 Gen 2"), controllerToken: "t" };
  assert.equal(Ways.hostMemory(drive, checked({ on: false, source: "drive" })).note, "Asks for 64 MB, needs at least 16 MB. The drive says it is off. Over USB a drive has no way to the computer's memory.");
  const short = { ...usb(10000, 1, "USB 3.2 Gen 2"), hostMemory: { wantedKiB: 65536, leastKiB: 16384 } };
  assert.deepEqual([Ways.hostMemory(short).name, Ways.hostMemory(short).note], ["Not known", "Asks for 64 MB, needs at least 16 MB. This adapter does not pass on the setting. Over USB a drive has no way to the computer's memory."]);
  assert.equal(Ways.hostMemory({ bus: "SATA" }).note, "Only NVMe drives can borrow computer memory.");
});

test("filters from other makers stand out, and the system's own are listed quietly", () => {
  const own = (service) => ({ service, description: service + " driver", maker: "Microsoft Corporation", version: "10.0", builtIn: true }), other = { service: "snapfilter", description: "Snapshot filter", maker: "Example Backup", version: "3.1", builtIn: false };
  assert.deepEqual(Ways.filters({ filters: { disk: [own("partmgr")], volumes: [own("volsnap"), own("fvevol")] } }), { name: "Only Windows' own", note: "On the disk: partmgr. On its volumes: volsnap, fvevol.", foreign: 0 });
  assert.deepEqual(Ways.filters({ filters: { disk: [own("partmgr"), other], volumes: [other] } }), { name: "snapfilter", note: "On the disk: partmgr, snapfilter (Example Backup). On its volumes: snapfilter (Example Backup).", foreign: 1 });
  assert.equal(Ways.filters({ linuxDevice: "sda", filters: { disk: [], volumes: [{ service: "dm-crypt", description: "encryption", maker: "Linux kernel", builtIn: true }] } }).name, "dm-crypt");
  assert.equal(Ways.filters({ filters: { disk: [], volumes: [] } }).name, "None");
  assert.equal(Ways.filters({ filters: { disk: [own("partmgr")], volumes: [] } }).note, "On the disk: partmgr. On its volumes: none found.");
  assert.equal(Ways.filters({}).name, "Not known");
  assert.equal(Ways.filterList([other]), "snapfilter (Snapshot filter, Example Backup, 3.1)");
  assert.equal(Ways.filterList([]), "None");
});

test("both drivers are named with version and maker", () => {
  const drive = { driver: { short: "StorNVMe, classic", path: "Classic.", service: "stornvme", version: "10.0.1", maker: "Microsoft", disk: { service: "disk", version: "10.0.2", maker: "Microsoft" } } };
  assert.deepEqual(Ways.driver(drive), { name: "StorNVMe, classic", path: "Classic.", detail: "Controller: stornvme 10.0.1, Microsoft. Disk: disk.sys 10.0.2, Microsoft." });
  const linux = { driver: { short: "nvme", path: "NVMe.", service: "nvme", version: "kernel 6.18", maker: "Linux kernel", disk: { service: "nvme", version: "kernel 6.18", maker: "Linux kernel" } } };
  assert.equal(Ways.driver(linux).detail, "Controller: nvme kernel 6.18, Linux kernel. It serves the disk too.");
  assert.equal(Ways.driver({}).name, "Not known");
});

test("a drive whose flash a check does not read is shown the reads there are", () => {
  assert.match(Ways.noFlashYet({ pciController: "8086:0975" }, true), /^The Flash tab has a read made for this controller/);
  assert.match(Ways.noFlashYet({ pciController: "144D:A80A" }, false), /^SSID has no read made for this controller/);
  assert.match(Ways.noFlashYet({ pciController: "144D:A80A" }, undefined), /^The Flash tab shows the reads there are/);
  assert.match(Ways.noFlashYet({ pciController: "15B7:5030" }, false), /^No read is known/);
});

test("a link the system does not name is not one that runs at its best", () => {
  assert.equal(Ways.linkShown({ currentLinkSpeed: 3 }), true);
  assert.equal(Ways.linkShown({ currentLinkSpeed: "4" }), true);
  for (const speed of [undefined, null, 0, "Unknown", ""]) assert.equal(Ways.linkShown({ currentLinkSpeed: speed }), false);
});

test("an open flash value says whether the check asked for it", () => {
  const word = (smiComponents) => Ways.flashMissing({ smiComponents });
  assert.equal(Ways.flashMissing(undefined), "Not checked");
  assert.equal(word(null), "Not in the check");
  assert.equal(word({ status: "live" }), "Not reported");
  assert.equal(word({ status: "unknown-page" }), "Not known");
  for (const status of ["offer", "unavailable"]) assert.equal(word({ status }), "Not read");
});

test("the bar counts only drives whose flash came back", () => {
  const drives = [
    [{ controllerToken: "a" }, { result: { smiComponents: null } }],
    [{ controllerToken: "b" }, { result: { smiComponents: { status: "unavailable", reason: "administrator-required" } } }],
    [{ controllerToken: "c" }, { result: { smiComponents: { status: "unavailable", reason: "The drive refused this command." } } }],
    [{ controllerToken: "d" }, { result: { smiComponents: { status: "unknown-page" } } }],
    [{ controllerToken: "e" }, { result: { smiComponents: { status: "offer", flashId: { offer: true } } } }],
    [{ controllerToken: "f" }, {}],
    [{ bus: "USB" }, {}],
  ];
  const count = (list) => Ways.flashCount(list.map(([disk]) => disk), (disk) => list.find(([one]) => one === disk)[1]);
  assert.equal(count(drives.slice(0, 1)), "0 of 1", "a check that did not ask for the flash");
  assert.equal(count(drives), "0 of 6");
  drives.push([{ controllerToken: "g" }, { result: { smiComponents: { status: "live" } } }]);
  assert.equal(count(drives), "1 of 7", "the check read it");
  drives.push([{ controllerToken: "h" }, { result: { smiComponents: { status: "offer", flashId: { ok: true } } } }]);
  assert.equal(count(drives), "2 of 8", "a button of the page read it");
  drives.push([{ runToken: "i" }, { byMaker: true }], [{ controllerToken: "j" }, { result: { smiComponents: null }, byMaker: true }]);
  assert.equal(count(drives), "4 of 10", "a maker's read found it");
  assert.equal(count([]), "0 of 0");
});

test("a controller nobody has a flash read for is not sent to a tool", () => {
  for (const disk of [{ pciController: "15B7:5030" }, { pciController: "14A4:35F1", boardController: "1B4B:1092" }, { pciController: "1b4b:1093" }]) assert.equal(Ways.noFlashRead(disk), true, JSON.stringify(disk));
  for (const disk of [{}, { pciController: "1B4B:1160" }, { pciController: "1987:5018" }, { pciController: "8086:F1A6", boardController: "126F:2262" }]) assert.equal(Ways.noFlashRead(disk), false, JSON.stringify(disk));
});
