"use strict";
// Explanations, color codes, charts and low-level tables for one drive.
const DriveDetail = (() => {
  // Plain explanations, by the label they belong to.
  const TIPS = {
    "Life used": "How much of the maker's rated wear is gone. 100% means the rating is used up, not that the drive stops.",
    "Rated life used": "How much of the maker's rated wear is gone. It can pass 100%.",
    "Most life used": "The drive that has used the most of its rated wear.",
    "Temperature": "The drive's own combined temperature. A triangle appears at the drive's warning point and a red square at its critical point.",
    "Hottest": "The warmest drive right now.",
    "Spare flash": "Extra blocks kept to replace worn ones. The drive warns when it falls below its own limit.",
    "Spare left": "Extra blocks kept to replace worn ones. The drive warns at the limit shown.",
    "Hours on": "Total time the drive has had power.",
    "Hours powered on": "Total time the drive has had power.",
    "Written": "Everything the computer has sent to the drive. Wear inside the flash is higher, because the drive also moves data around.",
    "Read": "Everything the computer has read from the drive.",
    "Host data written": "Everything the computer has sent to the drive.",
    "Host data read": "Everything the computer has read from the drive.",
    "Power cycles": "How many times the drive was switched on.",
    "Unsafe shutdowns": "Times power went away before the drive was told to stop. A few hundred over years is common on a desktop PC.",
    "Media errors": "Data the drive could not read back correctly. This should be 0.",
    "Critical warnings": "The drive's own alarm bits: low spare, too hot, unreliable, read-only or failed backup power.",
    "Time over limit": "Minutes spent above the warning and critical temperatures.",
    "Saved error entries": "Commands the drive refused or failed. Many are harmless requests for something it does not support.",
    "Active firmware": "The slot and version of the firmware running now.",
    "Firmware slots used": "Firmware versions stored in the drive.",
    "Last self-test": "The result of the newest test the drive ran on itself.",
    "Vendor commands listed": "Command numbers the maker added. What they do is not public.",
    "Below full link speed": "Drives running slower than they could, usually because of the slot they sit in.",
    "Healthy": "Drives whose health log was read, with no warning of their own and none from the system. A drive that is too hot counts as needing attention, even if nothing in it is failing.",
    "Controller": "The chip that runs the drive: it talks to the computer and manages the flash.",
    "Controller firmware": "The controller maker's own version number. The drive brand often shows a different one.",
    "NAND maker": "The company that made the flash chips.",
    "Flash family": "The generation of the flash, such as BiCS5 or B47R.",
    "Cell type": "Bits stored in each cell. SLC 1, MLC 2, TLC 3, QLC 4. More bits cost less but are slower and wear sooner.",
    "Blocks per chip enable": "A block is the smallest piece of flash that can be erased.",
    "Pages per block": "A page is the smallest piece that can be written. A block is erased as a whole.",
    "CPU clock": "Speed of the processor cores in the controller. This is a setting, not a measurement.",
    "Flash speed": "How fast each flash channel transfers data, in million transfers per second. One transfer is one byte.",
    "Flash clock": "Clock of the flash bus. Data moves twice per clock.",
    "DRAM type": "Working memory of the controller, mostly used for the map of where data sits.",
    "DRAM size": "About 1 GB per TB of flash holds the full map.",
    "DRAM clock": "Transfer speed setting of the working memory.",
    "Dies": "A die is one piece of flash silicon. More dies can work at the same time.",
    "Erase cycle limit": "Times each block may be erased, as set in the controller.",
    "Chip enables": "Select lines. The controller picks which flash chip to talk to with them.",
    "Channels": "Separate flash buses. Each moves data on its own, so more channels mean more speed.",
    "Chip enables per channel": "How many chips share one channel.",
    "NVMe version": "The version of the NVMe rules the controller says it follows.",
    "PCI vendor ID": "The controller company's registered number.",
    "PCI controller ID": "Registered numbers of the controller company and model.",
    "Namespaces": "Separate storage areas the drive can offer. Consumer drives use one.",
    "HMB preferred (in 4KiB units)": "Computer memory the drive would like to borrow. Above zero usually means it has no DRAM of its own.",
    "Power states": "Steps between full speed and deep sleep.",
    "Command effects log support": "Whether the drive can list the commands it supports.",
    "TCG classes": "The self-encryption standards the drive follows, such as Opal.",
    "Locking supported": "The drive can lock itself with a password.",
    "Locking enabled": "Whether the lock has been set up.",
    "Currently locked": "A locked drive returns no data until it is unlocked.",
    "Media encryption (device-reported flag)": "The drive says it encrypts everything it stores.",
    "Hardware media encryption": "The drive says it encrypts everything it stores, whatever the computer does.",
    "BitLocker": "Windows' own encryption of the volume.",
    "Volatile write cache": "New data waits in memory before it reaches the flash. Faster, but it can be lost if power goes away without a flush.",
    "Automatic power saving": "The drive goes to sleep by itself after a short idle time.",
    "Host memory buffer": "The drive borrows computer memory for its map.",
    "Drive clock": "The time the drive uses in its own logs.",
    "Command arbitration": "How many commands the drive takes from one queue before it turns to the next.",
    "Power state now": "State 0 is full speed. Higher numbers use less power.",
    "Temperature alarm": "Temperature at which the drive tells the computer it is too hot.",
    "I/O queues": "Command lines between computer and drive. Usually one per processor core.",
    "Interrupt grouping": "Whether the drive waits to report several finished commands at once.",
    "Atomic writes limited to power loss": "Off means small writes are never mixed with each other while the drive runs.",
    "Health alerts to the host": "The drive may report health problems by itself.",
    "Host thermal limits": "Temperatures at which the computer asked the drive to slow down.",
    "Largest single transfer": "Most data one command can move.",
    "Reads after TRIM": "What the drive returns for space that was deleted.",
    "Space in use": "Blocks that hold data right now. Deleting files lowers this once TRIM has run.",
    "Best write size": "Write size the drive says suits its flash.",
    "Atomic write": "Largest write that is either stored completely or not at all.",
    "After power loss": "Largest write that survives a sudden power cut completely or not at all.",
    "Warning temperature": "From here the drive slows itself down.",
    "Critical temperature": "From here the drive may switch itself off.",
    "Longest self-test": "Time the drive needs for its full test.",
    "Remapped sectors": "Places the drive replaced with spare ones because they were worn or bad.",
    "SD Express Speed Class": "This memory card says it can keep up a promised minimum speed over PCIe.",
    "Flash speed limit": "Fastest flash bus the controller maker lists for this chip.",
    "Average read": "Data read divided by the number of read commands. Small values mean many small files or random access.",
    "Average write": "Data written divided by the number of write commands.",
    "Busy time": "Share of the powered-on time the controller spent on commands.",
    "Light slowdowns": "Times the drive slowed a little to cool down.",
    "Heavy slowdowns": "Times the drive slowed a lot to cool down.",
    "Last sanitize": "Sanitize is the drive's own erase of everything it holds.",
    "Speed path": "The top speed of each step data passes through. The shortest bar sets the limit. Bus speeds before any overhead.",
    "Flash space": "All flash cells in the drive against the space you can use. The rest replaces worn blocks and keeps writes fast. Worked out from dies, blocks and pages, with 16 KB pages unless the drive reports another size.",
    "Flash wear budget": "Rated erases times all flash. Everything you write uses this up, plus what the drive moves by itself.",
    "Power steps": "Most power the drive may use in each state, and how long it takes to wake up again.",
    "Heat": "Where the drive is now. The first mark is where it slows down, the red one is where it may switch off.",
    "Command map": "Every command number the drive could have. Filled squares are supported, outlined ones are the maker's own. Point at one for its name.",
    "Work pattern": "What the drive has been used for so far.",
    "Switches": "A lit dot is on or supported. A red square is off. A hollow ring was not reported.",
    "Temperatures": "What every NVMe drive reported while SSID was open, for a day at most. SSID asks every 10 seconds and skips a turn while a drive is being checked. The lines are smoothed because drives report whole degrees; a real peak keeps its height and a time without readings stays blank. Point at the lines to see the real readings.",
    "Data moved": "Total written and read, drive by drive.",
    "PCIe limit": "The most the connection can carry now, against what the drive could use in a faster slot.",
    "Temperature now": "The drive's own combined temperature.",
    "Health": "What the system says about the drive.",
    "Firmware": "The version of the software inside the drive.",
    "Size": "The space you can use.",
    "Connection": "The link the drive uses to talk to the computer.",
    "Drive firmware": "The version of the software inside the drive.",
    "Storage driver": "The programs Windows or Linux uses to talk to this drive: one for its controller and one for the disk.",
    "Path to the drive": "How a read or write gets from Windows or Linux to the drive.",
    "Cable link": "The speed the port and the drive agreed on, as the system tells it.",
    "PCIe link inside": "The drive's own link inside the enclosure.",
    "Slowest link known": "No read or write can be faster than the slowest link it passes.",
    "Connection now": "The links between the computer and this drive, each on its own.",
    "Host memory": "Drives without DRAM can borrow a little computer memory for their map. Without it they get slower with small reads.",
    "Filter drivers": "Drivers that sit on the disk or its volumes and see what is read and written, such as encryption or snapshots. Virus scanners and many backup programs work higher up, at the file system, and are not listed here. The maker is the one named in the driver's file.",
    "Filters on the disk": "Drivers that sit on the whole disk.",
    "Filters on its volumes": "Drivers that sit on the volumes on this disk.",
    "Read through": "The way SSID reached the drive. Some drivers only answer their own kind of request.",
    "Negotiated PCIe link": "The speed and number of lanes in use now.",
    "Endpoint maximum PCIe link": "The fastest link the drive supports. The slot may offer less.",
    "Byte capacity": "The exact size. Makers count 1 GB as 1,000,000,000 bytes.",
    "TLC erase cycles": "How often the main blocks have been erased so far.",
    "SLC erase cycles": "How often the fast cache blocks have been erased. They last much longer than the main blocks.",
    "Good super blocks": "A super block is one block from every die, used together.",
    "Bad super blocks": "Groups that contain a bad block and are not used.",
    "Marked at the factory": "Every flash chip leaves the factory with some bad blocks. That is normal.",
    "Marked now": "Factory bad blocks plus those that failed since.",
    "Went bad in use": "Blocks that failed after the drive was made. A steady rise is a warning.",
    "Spare blocks": "Good blocks waiting to replace worn ones.",
    "Reallocated": "Blocks that were replaced by spare ones.",
    "Program failures": "Writes to the flash that failed. The drive writes the data somewhere else.",
    "Erase failures": "Blocks that could not be erased and were taken out of use.",
    "Uncorrectable": "Data that error correction could not repair. This should be 0.",
    "Read retries": "Reads that needed a second try with other settings. Normal as flash ages.",
    "Soft decodes": "Reads that needed the slower, stronger error correction.",
    "Link errors": "Damaged packets on the PCIe link. They are sent again.",
    "Memory bit errors": "Flipped bits found in the controller's memory.",
    "Throttle events": "Times the drive slowed down to cool off.",
    "Throttle time": "Time spent slowed down.",
    "Security Send and Receive": "Commands used for passwords and self-encryption.",
    "Format NVM": "Erases the drive and can change its sector size.",
    "Firmware update": "The drive accepts new firmware with the standard command.",
    "Namespace management": "The drive can be split into separate storage areas.",
    "Device self-test": "The drive can test itself.",
    "Directives": "Hints that keep data with the same lifetime together.",
    "NVMe-MI send and receive": "Management commands used in servers.",
    "Virtualization": "Sharing one drive between virtual machines. A server feature.",
    "Doorbell buffer": "Makes the drive faster inside virtual machines.",
    "Get LBA status": "Lists sectors that may not be readable.",
    "Command lockdown": "The computer can forbid certain commands. A server feature.",
    "Compare": "The drive compares stored data with new data by itself.",
    "Write Uncorrectable": "Marks sectors as unreadable. Used for testing.",
    "Dataset Management (TRIM)": "Tells the drive which data was deleted, so it can clean up early.",
    "Write Zeroes": "Clears a range without sending the zeros.",
    "Save and Select in features": "Settings can be kept after a restart.",
    "Reservations": "Several computers can share the drive. A server feature.",
    "Timestamp": "The drive can be told the time for its logs.",
    "Verify": "The drive checks stored data without sending it.",
    "Copy": "The drive copies data inside itself.",
    "Sanitize, new key": "Throws away the encryption key, so all old data becomes unreadable. Takes seconds.",
    "Sanitize, erase blocks": "Erases every flash block, including spare ones.",
    "Sanitize, overwrite": "Writes over everything. Slow, and wears the flash.",
    "Format with a new key": "A format that also throws away the encryption key.",
    "Host memory wanted": "Computer memory the drive would like to borrow. Above zero usually means it has no DRAM of its own.",
    "Error log size": "How many failed commands the drive remembers.",
    "Slot 1 is factory only": "The first firmware slot cannot be overwritten, so there is always one to fall back on.",
    "Firmware update without restart": "New firmware can start without restarting the computer.",
    "TRIM unit": "Smallest deleted range the drive can clean up.",
    "Sector size now": "The smallest piece the computer reads or writes. 4,096 is slightly faster than 512 on many drives.",
    "Controller busy": "Time the controller spent working on commands.",
    "Host can set heat limits": "The computer can tell the drive at which temperature to slow down.",
    "Time powered on": "Hours with power since the drive was new.",
    "Typical board": "Drawn from a real M.2 board to show what each part does. Your drive's own board can differ. The dies below it are in channel order, because drives do not say where each one sits.",
  };

  const el = (tag, className, text) => {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text != null) node.textContent = text;
    return node;
  };
  const whole = (value) => Number(value).toLocaleString("en-US");
  const bytes = (value) => {
    const n = Number(value);
    for (const [size, unit] of [[1e15, "PB"], [1e12, "TB"], [1e9, "GB"], [1e6, "MB"], [1e3, "KB"]]) if (n >= size) return (n / size).toFixed(1) + " " + unit;
    return whole(n) + " B";
  };

  /* ---- Explanation popup: one for the whole page, shown on hover and focus, kept open by a click ---- */
  let popup = null, owner = null, pinned = false, waiting = 0, pressedAt = "";
  const spot = (event) => Math.floor(event.clientX) + "," + Math.floor(event.clientY);
  function hideTip() {
    clearTimeout(waiting);
    if (popup) { if (popup.matches("[popover]") && popup.showPopover && popup.matches(":popover-open")) popup.hidePopover(); popup.hidden = true; }
    owner?.removeAttribute("aria-describedby");
    owner = null;
    pinned = false;
  }
  function showTip(target) {
    const title = target.dataset.tipTitle || target.dataset.tip || "", text = target.dataset.tipText || TIPS[target.dataset.tip];
    if (!text) return;
    if (!popup) {
      popup = el("div", "tip-popup ui-float");
      popup.id = "tip-popup";
      popup.setAttribute("role", "tooltip");
      popup.setAttribute("popover", "manual");
    }
    // Shown in the top layer. Where that is not known, it goes into the open window.
    const layered = typeof popup.showPopover === "function", home = layered ? document.body : target.closest("dialog") || document.body;
    if (popup.parentNode !== home) home.append(popup);
    popup.replaceChildren(el("strong", "", title));
    for (const line of text.split("\n")) popup.append(el("p", "", Settings.warm(line)));
    popup.hidden = false;
    if (layered) { if (popup.matches(":popover-open")) popup.hidePopover(); popup.showPopover(); }
    owner = target;
    target.setAttribute("aria-describedby", popup.id);
    const box = target.getBoundingClientRect(), w = popup.offsetWidth, h = popup.offsetHeight, side = target.dataset.tipSide === "right";
    const left = side ? box.right + 12 : box.left + Math.min(box.width, 240) / 2 - w / 2, above = box.top - h - 8;
    popup.style.left = Math.round(Math.max(8, Math.min(left, innerWidth - w - 8))) + "px";
    popup.style.top = Math.round(Math.max(8, Math.min(side ? box.top + box.height / 2 - h / 2 : above >= 8 ? above : box.bottom + 8, innerHeight - h - 8))) + "px";
  }
  const tipOf = (event) => event.target.closest?.("[data-tip], [data-tip-text]");
  document.addEventListener("pointerover", (event) => { const target = tipOf(event); 
    if (pinned || target === owner || document.documentElement.classList.contains("no-tips")) return;
    clearTimeout(waiting);
    if (!target) return hideTip();
    // A button that was just pressed keeps quiet until the pointer moves.
    if (spot(event) === pressedAt) return;
    if (owner) showTip(target); else waiting = setTimeout(() => { if (target.isConnected) showTip(target); }, 350);
  });
  document.addEventListener("focusin", (event) => { const target = tipOf(event); if (target && target.matches(":focus-visible")) showTip(target); });
  document.addEventListener("focusout", () => { if (!pinned) hideTip(); });
  document.addEventListener("click", (event) => {
    pressedAt = spot(event);
    const target = event.target.closest?.(".tip-icon");
    if (target) { event.preventDefault(); event.stopPropagation(); const again = pinned && owner === target; hideTip(); if (!again) { showTip(target); pinned = true; } }
    else hideTip();
  }, true);
  document.addEventListener("keydown", (event) => { if (event.key === "Escape" && owner) { hideTip(); event.stopPropagation(); } }, true);
  document.addEventListener("scroll", () => hideTip(), true);
  addEventListener("blur", hideTip);

  function describe(node, label) {
    if (TIPS[label]) { node.dataset.tip = label; node.classList.add("has-tip"); node.setAttribute("aria-description", TIPS[label]); }
    return node;
  }
  function tipIcon(label) {
    const button = el("button", "tip-icon ui-tip");
    button.append(glyph("info"));
    button.type = "button";
    button.dataset.tip = label;
    button.setAttribute("aria-label", "About " + label.toLowerCase());
    return button;
  }

  /* ---- Color codes: on and good, off and bad, needs attention, not known ---- */
  const PLAIN = new Set(["Hardware encryption reason", "Slot 1 is factory only", "Thin provisioning", "Atomic writes limited to power loss", "Drive clock", "Vendor commands listed", "Interrupt grouping"]);
  function tone(label, value) {
    const text = String(value ?? "").trim();
    if (/edia encryption/.test(label) && /^Not reported/.test(text)) return "no";
    if (label === "BitLocker") return DriveWays.bitlockerTone(text);
    if (/^(Unknown|Unavailable|Not reported|Not returned|Not tracked|Not read|Not checked|Not known|No verdict|Unconfirmed|Needs administrator|None recorded)/i.test(text) || /Run as administrator/.test(text)) return "none";
    if (PLAIN.has(label)) return "";
    const number = Number(text.replace(/[^\d.]/g, "").replace(/\.$/, ""));
    if (/^(Media errors|Uncorrectable|Went bad in use|Bad in use|Heavy slowdowns)$/.test(label)) return /[1-9]/.test(text) ? "bad" : "on";
    if (/^(Critical warnings)$/.test(label)) return text === "None" ? "on" : "bad";
    if (label === "Light slowdowns") return number ? "warn" : "on";
    if (label === "Saved error entries") return text.startsWith("0 ") ? "on" : "warn";
    if (label === "Time over limit") return /[1-9]/.test(text) ? "warn" : "on";
    if (label === "Rated life used") return number >= 100 ? "bad" : number >= 80 ? "warn" : "on";
    if (label === "Currently locked") return text === "Locked" ? "warn" : "on";
    if (label === "Write protected") return text === "Yes" ? "bad" : "on";
    if (label === "Health" && /says healthy$/.test(text)) return "";
    if (label === "Health") return /^(Healthy|No critical warnings)$/.test(text) ? "on" : "bad";
    if (label === "Last self-test") return /Passed/.test(text) ? "on" : /Failed/.test(text) ? "bad" : "warn";
    if (label === "Last sanitize") return /^Finished/.test(text) ? "on" : /Failed/.test(text) ? "bad" : text === "Running" ? "warn" : "";
    if (/^(Supported|Enabled|Yes|On(,.*)?|Present|Set|Reported|Reported by drive)$/.test(text)) return "on";
    if (/^(Off|Disabled)$/.test(text)) return "off";
    if (/^(Not supported|Not enabled|No|Not present|Clear|Not reported by drive)$/.test(text)) return "no";
    return "";
  }

  /* ---- What the controller makers list for their chips ---- */
  const E18 = "HotHardware's Phison PS5018-E18 preview", SM = "Silicon Motion SM2262EN product brief";
  const SPECS = [
    [/E18/, { limit: 1600, source: E18, rows: [["Flash speed limit", "1,600 MT/s"], ["Most channels", "8, with 32 chip enables"], ["Processor cores", "3 Arm Cortex-R5"], ["Made on", "TSMC 12 nm"], ["Error correction", "4th generation LDPC, RAID ECC"], ["Host link", "PCIe 4.0 x4"]] }],
    [/E26/, { limit: 2400, source: "Phison PS5026-E26 brochure and HWCooling", rows: [["Flash speed limit", "2,400 MT/s"], ["Most channels", "8, with 32 chip enables"], ["Processor cores", "2 Arm Cortex-R5"], ["Made on", "TSMC 12 nm"], ["Host link", "PCIe 5.0 x4"]] }],
    [/E27/, { source: "Phison PS5027-E27T product page", rows: [["Host link", "PCIe 4.0 x4"], ["Rated top read speed", "7,400 MB/s"], ["Working temperature", "0 to 70 °C"], ["DRAM bus", "None, borrows computer memory"]] }],
    [/E16/, { limit: 800, source: "Phison PS5016-E16 product brief and HWCooling", rows: [["Flash speed limit", "800 MT/s"], ["Host link", "PCIe 4.0 x4"]] }],
    [/SM2262EN/, { limit: 800, source: SM, rows: [["Flash speed limit", "800 MT/s"], ["Most channels", "8, with 4 chip enables each"], ["Processor cores", "2 Arm Cortex"], ["Error correction", "LDPC, 2 KB codewords"], ["Host link", "PCIe 3.0 x4"]] }],
  ];
  const specOf = (controller) => SPECS.find(([name]) => name.test(String(controller || "")))?.[1] || null;

  /* The flash facts of one checked drive, whichever source they came from. */
  function flashFacts(disk, result) {
    const live = result?.smiComponents?.status === "live" ? result.smiComponents : null, saved = result?.savedComponents;
    const c = live?.components || {}, st = c.settings || {}, positive = (value) => Number(value) > 0 ? Number(value) : null;
    const facts = live ? {
      controller: c.controller, channels: positive(c.channels), chipEnables: positive(c.channels * c.ces_per_channel), diesPerCe: positive(c.dies_per_ce),
      mts: positive(st.flashMTs) || (positive(st.flashMHz) && st.flashMHz * 2), doubled: !positive(st.flashMTs) && !!positive(st.flashMHz),
      dramMts: positive(st.dramMHz), blocksPerCe: positive(st.blocksPerCe), pagesPerBlock: positive(st.pagesPerBlock), cycles: positive(st.cycleLimit), cell: st.cellType,
    } : saved ? {
      controller: saved.controller, channels: positive(saved.channels), chipEnables: positive(saved.chipEnables), diesPerCe: positive(saved.diesPerCe), mts: positive(saved.flashReadMtS), dramMts: positive(saved.dramClockMhz),
      blocksPerCe: positive(saved.blocksPerCe), pagesPerBlock: positive(saved.pagesPerBlock), cycles: positive(saved.peLimit), cell: saved.cellType, pageBytes: positive(saved.pageBytes),
    } : {};
    facts.spec = specOf(facts.controller);
    facts.busGbs = facts.channels && facts.mts ? facts.channels * facts.mts / 1000 : null;
    const page = facts.pageBytes || 16384, raw = facts.chipEnables && facts.blocksPerCe && facts.pagesPerBlock ? facts.chipEnables * facts.blocksPerCe * facts.pagesPerBlock * page : null;
    // A result far from the drive's size means the page size or the counts do not fit this drive, so nothing is shown.
    facts.rawBytes = raw && disk?.sizeBytes && raw / disk.sizeBytes >= 1 && raw / disk.sizeBytes < 1.6 ? raw : null;
    return facts;
  }

  /* ---- Charts ---- */
  function chart(title, note, color) {
    const box = el("section", "box chart" + (color ? " in-" + color : "")), head = el("div", "chart-head");
    box.dataset.export = "exclude";
    head.append(el("h3", "", title), tipIcon(title));
    if (note) head.append(el("span", "chart-note", note));
    box.append(head);
    return box;
  }
  function bar(label, share, text, color) {
    const row = el("div", "chart-row"), track = el("i", "track"), fill = el("b", "k-" + (color || "ctrl"));
    fill.style.setProperty("--v", Math.min(100, Math.max(0, share || 0)));
    track.append(fill);
    row.append(el("span", "chart-label", label), track, el("span", "chart-value", text));
    return row;
  }
  const say = (box, text, mood) => { box.append(el("p", "chart-say" + (mood ? " mark-" + mood : ""), Settings.warm(text))); return box; };

  const LANE = [0, 0.25, 0.5, 0.985, 1.969, 3.938, 7.563, 15.125];
  function speedPath(disk, facts) {
    const now = (LANE[disk.currentLinkSpeed] || 0) * (Number(disk.currentLinkWidth) || 0), can = (LANE[disk.maxLinkSpeed] || 0) * (Number(disk.maxLinkWidth) || 0);
    const steps = [];
    if (facts.busGbs) steps.push(["Flash, " + facts.channels + " channels", facts.busGbs, "flash"]);
    const cable = DriveWays.cableRate(disk);
    if (cable) steps.push([disk.cable.kind + " cable", cable.gbs, "link"]);
    if (now) steps.push([disk.cable ? "PCIe inside" : "PCIe now", now, "link"]);
    if (can > now * 1.01) steps.push([disk.cable ? "PCIe, drive's best" : "PCIe, faster slot", can, "soft"]);
    if (!steps.some((step) => step[2] === "flash" || step[2] === "link")) return null;
    const box = chart("Speed path", "GB/s"), top = Math.max(...steps.map((step) => step[1])), real = steps.filter((step) => step[2] !== "soft" && step[2] !== "mem"), least = real.reduce((a, b) => b[1] < a[1] ? b : a);
    for (const [label, value, color] of steps) box.append(bar(label, value / top * 100, value < 1 ? value.toFixed(2) : value.toFixed(1), color));
    if (disk.cable) return say(box, (least[2] === "flash" ? "The flash is the limit." : "The slowest link: " + DriveWays.limit(disk).replace(/^The/, "the").replace(/\.$/, "") + ".") + (cable ? "" : " " + (disk.cable.reason || "")));
    if (can > now * 1.01) return say(box, "This slot holds the drive back. A PCIe " + disk.maxLinkSpeed + ".0 slot would raise the limit to " + can.toFixed(1) + " GB/s.", "warn");
    return real.length < 2 ? say(box, real[0]?.[2] === "link" ? "The flash speed is not known, so only the link is shown." : disk.usbBridge ? "The USB adapter hides the drive's link, so only the flash is shown." : "The link was not reported, so only the flash is shown.") : say(box, least[2] === "link" ? "The PCIe link is the limit. The flash can deliver more." : "The flash is the limit. The link has room to spare.");
  }

  function flashSpeed(facts) {
    if (!facts.mts) return null;
    const limit = facts.spec?.limit, box = chart("Flash speed", "MT/s on each channel", "flash"), steps = [0, 400, 800, 1200, 1600, 2400, 3600], most = steps.find((step) => step >= Math.max(facts.mts, limit || 0)) || 3600;
    const scale = el("div", "speed-scale"), fill = el("b");
    fill.style.setProperty("--v", facts.mts / most * 100);
    scale.append(fill);
    if (limit) { const mark = el("i", "speed-limit"); mark.style.setProperty("--v", limit / most * 100); scale.append(mark); }
    const ticks = el("div", "speed-ticks");
    for (const step of steps.filter((step) => step <= most)) { const tick = el("span", "", whole(step)); tick.style.setProperty("--v", step / most * 100); ticks.append(tick); }
    const value = el("p", "chart-big", whole(facts.mts));
    value.append(el("small", "", " MT/s" + (limit ? " of " + whole(limit) : "")));
    box.append(value, scale, ticks);
    const share = limit ? Math.round(facts.mts / limit * 100) : null;
    return say(box, (share == null ? "The maker does not list a limit for this controller." : share >= 98 ? "Running at the controller's limit." : "Runs at " + share + "% of what the controller can do. Makers set this to suit the flash.") + (facts.doubled ? " Worked out from the flash clock, two transfers per clock." : ""));
  }

  function flashSpace(disk, facts) {
    if (!facts.rawBytes) return null;
    const box = chart("Flash space", "", "flash"), spare = facts.rawBytes - disk.sizeBytes, stack = el("div", "stack"), part = (share, color) => { const piece = el("b", "k-" + color); piece.style.flexGrow = share; stack.append(piece); };
    part(disk.sizeBytes, "flash"); part(spare, "ctrl");
    const value = el("p", "chart-big", bytes(facts.rawBytes));
    value.append(el("small", "", " of flash inside"));
    const key = el("p", "chart-key");
    for (const [color, text] of [["flash", bytes(disk.sizeBytes) + " for you"], ["ctrl", bytes(spare) + " kept as spare"]]) key.append(el("i", "ui-key k-" + color), el("span", "", text));
    box.append(value, stack, key);
    return say(box, (spare / disk.sizeBytes * 100).toFixed(0) + "% extra. Part of it runs as fast cache and part replaces worn blocks.");
  }

  function wearBudget(disk, facts, result) {
    // Without a health log or the controller's erase counts there is nothing to hold against the budget.
    const known = disk.smart?.ok === true;
    if (!facts.rawBytes || !facts.cycles || !known && !(Number(result.smiComponents?.wear?.tlc?.average) > 0)) return null;
    const budget = facts.rawBytes * facts.cycles, written = Number(disk.smart?.hostWrittenBytes) || 0, average = Number(result.smiComponents?.wear?.tlc?.average) || 0;
    const box = chart("Flash wear budget", "", "flash"), used = Number(disk.smart?.percentageUsed);
    const value = el("p", "chart-big", bytes(budget));
    value.append(el("small", "", " can be written to the flash"));
    box.append(value);
    if (known) box.append(bar("You wrote", written / budget * 100, bytes(written), "write"));
    if (average) box.append(bar("Flash took", average / facts.cycles * 100, bytes(average * facts.rawBytes), "flash"));
    if (known) box.append(bar("Drive says used", used, Number.isFinite(used) ? used + "%" : "", used >= 100 ? "bad" : used >= 80 ? "warn" : "ctrl"));
    return say(box, whole(facts.cycles) + " erases for each block, times " + bytes(facts.rawBytes) + " of flash.");
  }

  const tempTone = DriveHealth.tempTone;
  function heat(disk, detail) {
    const c = detail.controller || {}, sensors = detail.health?.sensors || [], now = disk.smart?.temperatureC;
    if (now == null && !sensors.length) return null;
    const warning = c.warningC, critical = c.criticalC, top = Math.max(100, (critical || 0) + 10), box = chart("Heat", warning ? Settings.warm("slows at " + warning + " °C" + (critical ? ", stops at " + critical + " °C" : "")) : "no limits reported");
    // The limits are for the drive as a whole. One warm spot inside a cool drive is worth a look, not an alarm.
    const state = DriveHealth.heat(disk.smart, c), hot = state === "hot";
    const row = (label, value, sensor) => {
      const line = el("div", "chart-row"), track = el("i", "track"), reach = sensor ? tempTone(value, warning, critical) : DriveHealth.heatTone(disk.smart, c), tone = sensor && !hot && reach === "bad" ? "warn" : reach, fill = el("b", "k-" + (tone === "on" ? "ctrl" : tone));
      fill.style.setProperty("--v", value / top * 100);
      track.append(fill);
      for (const limit of [warning, critical]) if (limit) { const mark = el("i", "limit"); mark.style.setProperty("--v", limit / top * 100); track.append(mark); }
      line.append(el("span", "chart-label", label), track, el("span", "chart-value" + (tone === "on" ? "" : " mark-" + tone), Settings.warm(value + " °C")));
      box.append(line);
    };
    if (now != null) row("Drive", now);
    for (const sensor of sensors) row("Sensor " + sensor.sensor, sensor.celsius, true);
    return warning && now != null ? say(box, now >= warning ? "Too hot. The drive is slowing itself down." : hot || state === "cold" ? "The drive gives a temperature warning of its own." : warning - now + " °C below the point where it slows down.", hot || state === "cold" ? "bad" : "") : box;
  }

  const time = (us) => us >= 12e7 ? whole(Math.round(us / 6e7)) + " min" : us >= 1e7 ? whole(Math.round(us / 1e6)) + " s" : us >= 1e6 ? (us / 1e6).toFixed(1) + " s" : us >= 1000 ? (us / 1000).toFixed(us < 1e4 ? 1 : 0) + " ms" : us + " µs";
  const watts = (value) => value >= 0.1 ? value.toFixed(2) + " W" : (value * 1000).toFixed(value < 0.01 ? 1 : 0) + " mW";
  function powerSteps(detail) {
    const states = detail.powerStates || [], most = Math.max(...states.map((state) => state.maxWatts), 0);
    if (!most) return null;
    const box = chart("Power steps", "most power, wake-up time"), current = Number(/\d+/.exec(detail.features?.find((f) => f.id === 2)?.value || "")?.[0] ?? NaN);
    for (const state of states) {
      const row = bar("State " + state.state + (state.state === current ? ", now" : ""), state.maxWatts / most * 100, watts(state.maxWatts) + (state.exitUs ? ", " + time(state.exitUs) : ""), state.sleeps ? "ctrl" : "link");
      if (state.state === current) row.classList.add("is-now");
      box.append(row);
    }
    const key = el("p", "chart-key");
    for (const [color, text] of [["link", "Working"], ["ctrl", "Asleep"]]) key.append(el("i", "ui-key k-" + color), el("span", "", text));
    box.append(key);
    return box;
  }

  function workPattern(disk, detail) {
    const h = detail.health, s = disk.smart;
    if (!h || !s || !Number(h.readCommands) && !Number(h.writeCommands)) return null;
    const read = Number(s.hostReadBytes) / Math.max(1, Number(h.readCommands)), write = Number(s.hostWrittenBytes) / Math.max(1, Number(h.writeCommands)), busy = Number(h.busyMinutes) / 60 / Math.max(1, Number(s.powerOnHours)) * 100, most = Math.max(read, write, 1);
    const box = chart("Work pattern", "since new"), kb = (value) => (value / 1024).toFixed(0) + " KiB";
    box.append(bar("Average read", read / most * 100, kb(read), "read"), bar("Average write", write / most * 100, kb(write), "write"), bar("Busy time", busy, busy.toFixed(1) + "%", "ctrl"));
    return say(box, whole(h.readCommands) + " reads and " + whole(h.writeCommands) + " writes so far.");
  }

  const ADMIN = { 0x00: "Delete submission queue", 0x01: "Create submission queue", 0x02: "Get log page", 0x04: "Delete completion queue", 0x05: "Create completion queue", 0x06: "Identify", 0x08: "Abort", 0x09: "Set features", 0x0A: "Get features", 0x0C: "Asynchronous event", 0x0D: "Namespace management", 0x10: "Firmware commit", 0x11: "Firmware download", 0x14: "Self-test", 0x15: "Namespace attach", 0x18: "Keep alive", 0x19: "Directive send", 0x1A: "Directive receive", 0x1C: "Virtualization", 0x1D: "NVMe-MI send", 0x1E: "NVMe-MI receive", 0x24: "Lockdown", 0x7C: "Doorbell buffer", 0x80: "Format", 0x81: "Security send", 0x82: "Security receive", 0x84: "Sanitize", 0x86: "Get LBA status" };
  const IO = { 0x00: "Flush", 0x01: "Write", 0x02: "Read", 0x04: "Write uncorrectable", 0x05: "Compare", 0x08: "Write zeroes", 0x09: "TRIM", 0x0C: "Verify", 0x0D: "Reservation register", 0x0E: "Reservation report", 0x11: "Reservation acquire", 0x15: "Reservation release", 0x19: "Copy" };
  function commandMap(effects) {
    if (effects?.ok !== true) return null;
    const box = chart("Command map", effects.admin.length + effects.io.length + " commands", "ctrl"), grids = el("div", "command-grids");
    for (const [title, list, names, vendor] of [["Control commands", effects.admin, ADMIN, 0xC0], ["Data commands", effects.io, IO, 0x80]]) {
      const side = el("div"), grid = el("div", "command-grid"), has = new Set(list);
      for (let code = 0; code < 256; code++) {
        const cell = el("i", has.has(code) ? code >= vendor ? "own" : "yes" : "");
        const hex = code.toString(16).toUpperCase().padStart(2, "0") + "h";
        cell.dataset.tipTitle = hex + (names[code] ? " " + names[code] : code >= vendor ? " Maker's own" : "");
        cell.dataset.tipText = has.has(code) ? "Supported" : "Not supported";
        grid.append(cell);
      }
      side.append(el("h4", "", title), grid);
      grids.append(side);
    }
    const key = el("p", "chart-key");
    for (const [kind, text] of [["yes", "Standard"], ["own", "Maker's own"], ["no", "Not supported"]]) key.append(el("i", "ui-key key-" + kind), el("span", "", text));
    box.append(grids, key);
    return box;
  }

  function switches(result, detail) {
    const c = detail.controller || {}, he = result.hardwareEncryption || {}, setting = (id) => detail.features?.find((f) => f.id === id)?.on;
    const list = [
      ["Volatile write cache", setting(6) ?? (c.writeCache === false ? false : null), "Write cache"], ["Automatic power saving", setting(12) ?? (c.autoPowerStates === false ? false : null), "Auto sleep"], ["Host memory buffer", detail.hostMemory?.on ?? setting(13) ?? (c.hostMemoryPreferredKiB === 0 ? false : null), "Host memory"],
      ["Health alerts to the host", setting(11), "Health alerts"], ["", c.ioCommands?.[2]?.on, "TRIM"], ["", c.adminCommands?.[4]?.on, "Self-test"],
      ["", c.adminCommands?.[1]?.on, "Format"], ["", c.sanitizeCrypto, "Crypto erase"], ["", c.sanitizeBlock, "Block erase"], ["", c.sanitizeOverwrite, "Overwrite erase"],
      ["Media encryption (device-reported flag)", he.mediaEncryption, "Encrypts itself"], ["Locking enabled", he.lockingEnabled, "Lock set up"], ["", c.activateWithoutReset, "Live update"], ["", c.hostThermal, "Heat control"],
    ];
    const box = chart("Switches", list.filter((entry) => entry[1] === true).length + " of " + list.length + " on");
    const grid = el("div", "switch-grid");
    for (const [tip, on, name] of list) {
      const item = el("span", "switch"), word = el("span", "", name);
      const value = el("b", "mark-" + (on === true ? "ok" : on === false ? "bad" : "off"), on === true ? "On" : on === false ? "Off" : "?");
      if (value.textContent === "?") { value.setAttribute("aria-label", "Unknown"); value.dataset.tipTitle = "Unknown"; value.dataset.tipText = "The drive or its driver did not say."; }
      item.append(word, value);
      if (TIPS[tip]) { word.dataset.tip = tip; word.classList.add("has-tip"); }
      grid.append(item);
    }
    box.append(grid);
    return box;
  }

  /* ---- Tables that are also saved with the report ---- */
  function section(title, area, color, open) {
    const fold = el("details", "fold in-" + color);
    fold.open = open !== false;
    fold.dataset.area = area;
    fold.append(el("summary", "", title));
    return fold;
  }
  function table(columns, rows, mark) {
    const node = el("table", "detail-table"), head = el("thead"), line = el("tr"), body = el("tbody");
    for (const name of columns) { const th = el("th", "", name); th.scope = "col"; line.append(th); }
    head.append(line);
    rows.forEach((row, i) => { const tr = el("tr", mark?.(i) ? "in-use" : ""); row.forEach((value) => tr.append(el("td", "", String(value)))); body.append(tr); });
    node.append(head, body);
    return node;
  }

  function hexView(page) {
    const fold = section(page.title, "raw", "none", false), note = el("p", "muted", page.id + ", " + whole(page.hex.length / 2) + " bytes"), pre = el("pre", "hex-page");
    fold.dataset.export = "exclude";
    fold.append(note, pre);
    fold.addEventListener("toggle", () => {
      if (!fold.open || pre.childNodes.length) return;
      const size = page.hex.length / 2, kind = (byte) => byte === 0 ? "h0" : byte === 255 ? "hf" : byte >= 32 && byte < 127 ? "ht" : "hx";
      for (let at = 0; at < size; at += 16) {
        pre.append(el("span", "h-at", at.toString(16).toUpperCase().padStart(4, "0") + "  "));
        let run = "", last = "", text = "";
        const flush = () => { if (run) pre.append(el("span", last, run)); run = ""; };
        for (let i = 0; i < 16; i++) {
          const pair = page.hex.slice((at + i) * 2, (at + i) * 2 + 2);
          if (!pair) { run += "   "; continue; }
          const byte = parseInt(pair, 16), now = kind(byte);
          if (now !== last) { flush(); last = now; }
          run += pair.toUpperCase() + (i === 7 ? "  " : " ");
          text += now === "ht" ? String.fromCharCode(byte) : "·";
        }
        flush();
        pre.append(el("span", "h-text", " " + text + "\n"));
      }
    });
    return fold;
  }

  // Everything below the outline for a checked drive. kv(container, pairs) writes label and value rows.
  function build(disk, result, kv) {
    const detail = result.nvmeDetail?.ok === true ? result.nvmeDetail : {}, facts = flashFacts(disk, result), c = detail.controller, n = detail.namespace, h = detail.health;
    const charts = { overview: [speedPath(disk, facts), flashSpeed(facts) || heat(disk, detail), flashSpace(disk, facts) || workPattern(disk, detail), detail.controller && switches(result, detail)],
      flash: [flashSpeed(facts), flashSpace(disk, facts), wearBudget(disk, facts, result)], controller: [commandMap(result.nvmeLogs?.effects)], power: [heat(disk, detail), powerSteps(detail)], health: [workPattern(disk, detail)] };
    const groups = Object.entries(charts).map(([area, list]) => [area, list.filter(Boolean)]).filter(([, list]) => list.length).map(([area, list]) => {
      const row = el("div", "charts charts-" + area);
      row.dataset.area = area;
      row.dataset.export = "exclude";
      row.append(...list);
      return row;
    });
    const sections = [], add = (title, area, color, pairs) => { const fold = section(title, area, color), box = el("div"); kv(box, pairs); fold.append(box); sections.push(fold); return fold; };
    if (facts.spec) add("What the controller can do", "flash controller overview", "ctrl", facts.spec.rows).append(el("p", "muted", "Source: " + facts.spec.source + "."));
    if (c) {
      const size = (kib) => kib >= 1024 ? whole(kib / 1024) + " MiB" : whole(kib) + " KiB", known = (value, unit) => value == null || value === 0 ? "Not reported" : whole(value) + unit;
      add("Limits and layout", "controller", "ctrl", [
        ["Largest single transfer", c.maxTransferKiB == null ? "No limit" : size(c.maxTransferKiB)], ["Firmware slots", whole(c.firmwareSlots)], ["Slot 1 is factory only", c.slot1ReadOnly ? "Yes" : "No"], ["Firmware update without restart", c.activateWithoutReset ? "Supported" : "Not supported"],
        ["Error log size", whole(c.errorLogEntries) + " entries"], ["Total flash space offered", bytes(c.capacityBytes)], ["Space not assigned", c.unallocatedBytes == null ? "Does not apply" : Number(c.unallocatedBytes) ? bytes(c.unallocatedBytes) : "None"],
        ["Host memory wanted", c.hostMemoryPreferredKiB ? size(c.hostMemoryPreferredKiB) : "None"], ["Host memory minimum", c.hostMemoryMinimumKiB ? size(c.hostMemoryMinimumKiB) : "None"], ["Longest self-test", known(c.selfTestMinutes, " minutes")],
        ...(detail.sdExpressSpeedClass ? [["SD Express Speed Class", "Supported"]] : []), ["Board vendor ID", c.boardVendorId], ["Company ID (OUI)", c.ieeeOui], ["Atomic write", c.atomicWriteBlocks >= 65536 ? "Any size" : whole(c.atomicWriteBlocks) + " blocks"], ["After power loss", whole(c.atomicWritePowerFailBlocks) + (c.atomicWritePowerFailBlocks === 1 ? " block" : " blocks")],
      ]);
      add("Optional commands", "controller", "ctrl", [...c.adminCommands, ...c.ioCommands].map((item) => [item.name, item.on ? "Supported" : "Not supported"]));
      add("Temperature limits", "power", "link", [["Warning temperature", c.warningC == null ? "Not reported" : c.warningC + " °C"], ["Critical temperature", c.criticalC == null ? "Not reported" : c.criticalC + " °C"], ["Host can set heat limits", c.hostThermal ? "Supported" : "Not supported"],
        ...(c.hostThermal ? [["Range it accepts", c.hostThermalMinC + " to " + c.hostThermalMaxC + " °C"]] : []), ...(h ? [["Light slowdowns", whole(h.lightThrottles) + (h.lightThrottles ? ", " + whole(h.lightThrottleSeconds) + " s" : "")], ["Heavy slowdowns", whole(h.heavyThrottles) + (h.heavyThrottles ? ", " + whole(h.heavyThrottleSeconds) + " s" : "")]] : [])]);
      const erase = add("Built-in erase", "security", "sec", [["Sanitize, new key", c.sanitizeCrypto ? "Supported" : "Not supported"], ["Sanitize, erase blocks", c.sanitizeBlock ? "Supported" : "Not supported"], ["Sanitize, overwrite", c.sanitizeOverwrite ? "Supported" : "Not supported"], ["Format command", c.adminCommands[1].on ? "Supported" : "Not supported"], ["Format with a new key", c.formatCrypto ? "Supported" : "Not supported"],
        ...(detail.sanitize ? [["Last sanitize", detail.sanitize.status], ...(/^Finished/.test(detail.sanitize.status) ? [["Written to since then", detail.sanitize.nothingWrittenSince ? "Nothing" : "New data"]] : []), ["Time to erase blocks", detail.sanitize.blockSeconds == null ? "Not reported" : time(detail.sanitize.blockSeconds * 1e6)], ["Time to overwrite", detail.sanitize.overwriteSeconds == null ? "Not reported" : time(detail.sanitize.overwriteSeconds * 1e6)]] : [])]);
      erase.append(el("p", "muted", "What the drive offers. SSID itself has no erase button."));
    }
    if (detail.features?.length) add("Settings now", "controller", "ctrl", detail.features.map((f) => [f.name, f.value]));
    if (n) {
      const block = n.formats.find((f) => f.inUse)?.bytes || 512, fold = add("Sectors and space", "controller", "ctrl", [
        ["Sector size now", whole(block) + " bytes"], ["Space in use", n.usedBlocks >= n.sizeBlocks ? "Not tracked by this drive" : bytes(n.usedBlocks * block) + " of " + bytes(n.sizeBlocks * block)], ["Reads after TRIM", n.readsAfterTrim], ["Thin provisioning", n.thinProvisioned ? "Yes" : "No"], ["Write protected", n.writeProtected ? "Yes" : "No"],
        ["Best write size", n.optimalWrite ? bytes(n.optimalWrite * block) : "Not reported"], ["TRIM unit", n.trimGranularity ? bytes(n.trimGranularity * block) : "Not reported"]]);
      fold.append(table(["Format", "Sector", "Extra bytes", "Speed", "In use"], n.formats.map((f) => [f.index, whole(f.bytes), f.metadata, ["Best", "Better", "Good", "Reduced"][f.speed], f.inUse ? "Yes" : ""]), (i) => n.formats[i].inUse));
    }
    if (detail.powerStates?.length) {
      const fold = section("Power states", "power", "link");
      fold.append(table(["State", "Most power", "Idle", "Kind", "Fall asleep", "Wake up"], detail.powerStates.map((s) => [s.state, watts(s.maxWatts), s.idleWatts ? watts(s.idleWatts) : "–", s.sleeps ? "Sleep" : "Working", s.enterUs ? time(s.enterUs) : "–", s.exitUs ? time(s.exitUs) : "–"])));
      if (detail.powerTable?.length) fold.append(el("h4", "", "When it goes to sleep by itself"), table(["From state", "To state", "After"], detail.powerTable.map((p) => [p.from, p.to, time(p.idleMs * 1000)])));
      sections.push(fold);
    }
    if (h) add("Use so far", "health", "on", [["Read commands", whole(h.readCommands)], ["Write commands", whole(h.writeCommands)], ["Controller busy", whole(h.busyMinutes) + " minutes"], ...h.sensors.map((s) => ["Sensor " + s.sensor, s.celsius + " °C"])]);
    if (detail.pages) {
      const intro = el("p", "muted raw-note", "The pages exactly as the drive returned them. Dim bytes are 00, underlined ones are FF, bright ones are readable text. Serial numbers and unique IDs are blanked. These pages are not part of saved reports.");
      intro.dataset.area = "raw";
      intro.dataset.export = "exclude";
      sections.push(intro, ...detail.pages.map(hexView));
      const first = sections.find((s) => s.dataset.area === "raw" && s.tagName === "DETAILS");
      if (first) first.open = true;
    }
    return { charts: groups, sections };
  }

  /* A SATA drive's SMART table as it is. Only names that makers share are given. */
  function sata(ata) {
    const fold = section("SMART values", "overview", "ctrl");
    fold.append(table(["Number", "What it counts", "Value", "Worst", "Raw"], ata.attributes.map((row) => [row.id, row.name || "Known to the maker only", row.value, row.worst, whole(row.raw)])));
    fold.append(el("p", "muted", "Value and Worst start high and fall as the drive ages. What a raw number means is up to the maker. Some drives keep several counts in one."));
    return fold;
  }

  return { TIPS, describe, tipIcon, tone, flashFacts, build, sata, tempTone, hideTip };
})();
