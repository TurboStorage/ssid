"use strict";
/* What a drive's own reports say about its health: healthy, or in need of attention and why. Heat is kept apart from a failing drive. */
const DriveHealth = (() => {
  // For each reason: the full words, the words after a number of drives, and one short word for the cards and the list.
  const WORDS = {
    system: ["Reported unhealthy", "reported unhealthy", "Unhealthy"], readonly: ["Read only", "read only", "Read only"], reliability: ["Less reliable", "less reliable", "Unreliable"], errors: ["Data errors", "with data errors", "Errors"], spare: ["Spare flash low", "low on spare flash", "Low spare"],
    memory: ["Region locked", "with a locked region", "Warning"], backup: ["Backup power failed", "without backup power", "Warning"], other: ["Drive warning", "with a warning", "Warning"], life: ["Rated life used up", "past its rated life", "Worn"], cold: ["Temperature warning", "with a temperature warning", "Warning"], hot: ["Too hot", "too hot", "Too hot"],
    stuck: ["Sanitize stuck", "with a stuck Sanitize", "Stuck"], failed: ["Sanitize failed", "with a failed Sanitize", "Failed"],
  };
  const OK = /^(Healthy|No critical warnings)$/, SILENT = /^(Not checked|Unknown|)$/;
  /* The drive's own limits where it was checked. Without them 85 degrees is too hot and 70 is worth a look. */
  const tempTone = (value, warning, critical) => value >= (warning || critical || 85) ? "bad" : !warning && value >= 70 ? "warn" : "on";
  /* A drive's temperature as one answer for every page: hot, cold, warm, fine, or nothing when it is not known. The drive's own alarm counts even below the limit SSID knows. */
  function heat(smart, limits) {
    const known = smart?.temperatureC != null, celsius = Number(smart?.temperatureC), alarm = (Number(smart?.criticalWarning) & 2) !== 0, tone = known ? tempTone(celsius, limits?.warningC, limits?.criticalC) : "";
    return tone === "bad" || alarm && (!known || celsius >= 60) ? "hot" : alarm ? "cold" : tone === "warn" ? "warm" : tone && "fine";
  }
  const heatTone = (smart, limits) => ({ hot: "bad", cold: "bad", warm: "warn", fine: "on" })[heat(smart, limits)] || "";

  const clock = (at) => new Date(at).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });

  // disk: { health, smart, smartAt, smartOld, sanitize }. smartOld: a later read of the drive failed, so smart is what it said at smartAt. sanitize is what DriveSanitize says while one runs or after it failed. limits: { warningC, criticalC } from the drive, when it was checked. The worst reason comes first.
  function reasons(disk, limits) {
    const smart = disk?.smart?.ok === false ? {} : disk?.smart || {}, bits = Number(smart.criticalWarning) || 0, group = Number(smart.groupWarning) || 0, found = [], add = (id, say) => found.push({ id, word: WORDS[id][0], short: WORDS[id][2], say });
    const errors = String(smart.mediaErrors ?? "0"), known = smart.temperatureC != null, celsius = Number(smart.temperatureC), state = heat(smart, limits);
    if (disk?.sanitize?.state === "stuck") add("stuck", "A Sanitize, the drive's own erase, has stood at " + disk.sanitize.percent + "% for " + disk.sanitize.stillText + ".");
    if (disk?.sanitize?.state === "failed") add("failed", "The drive's last Sanitize, its own erase, failed.");
    if (bits & 8 || group & 8) add("readonly", "The drive has locked itself against writing. Copy your data off it.");
    if (bits & 4 || group & 4) add("reliability", "The drive reports that it has become less reliable. Back up your data.");
    if (/^\d+$/.test(errors) && BigInt(errors) > 0n) add("errors", "The drive counted " + BigInt(errors).toLocaleString("en-US") + (errors === "1" ? " data error" : " data errors") + " it could not correct. Back up your data.");
    if (bits & 1 || group & 1 || smart.spareThresholdPercent != null && smart.availableSparePercent != null && smart.availableSparePercent <= smart.spareThresholdPercent)
      add("spare", "Spare flash is " + (smart.availableSparePercent == null ? "" : "down to " + smart.availableSparePercent + "%, ") + "at or below the drive's own limit. Back up your data and plan to replace the drive.");
    if (bits & 32) add("memory", "The drive reports that its persistent memory region is read-only or unreliable.");
    if (bits & 16) add("backup", "The drive reports that the backup power for its cache has failed. A power cut can lose the newest writes.");
    if (bits & 192) add("other", "The drive reports a warning SSID does not know.");
    if (Number(smart.percentageUsed) >= 100) add("life", "It has used " + smart.percentageUsed + "% of its rated life. It can keep working, but plan to replace it.");
    if (state === "hot") add("hot", (known ? "It is at " + celsius + " °C" : "It is past its own heat limit") + (known && limits?.warningC && celsius >= limits.warningC ? ", past the " + limits.warningC + " °C where it slows itself down." : known && bits & 2 ? ", past its own heat limit." : known ? ", which is too hot for an SSD." : "."));
    else if (state === "cold") add("cold", "The drive warns about its temperature, now " + celsius + " °C. It may be too cold for it.");
    // Windows and Linux repeat an alarm the drive raises itself. Without such an alarm their warning is news.
    const system = String(disk?.health || "");
    if (!OK.test(system) && !SILENT.test(system) && !((bits || group) && /^(Warning|Critical warning)$/.test(system))) found.unshift({ id: "system", word: system, short: /warning$/i.test(system) ? "Warning" : WORDS.system[2], say: (/warning$/i.test(system) ? "The system reports a " + system.toLowerCase() + " for this drive" : "The system reports this drive as " + system.toLowerCase()) + ". Back up your data." });
    if (found.length === 1 && found[0].id === "hot") found[0].say += " Heat is the reason. The drive does not report that it is failing. Give it more air or a heatsink.";
    return found;
  }

  function of(disk, limits) {
    const why = reasons(disk, limits), system = String(disk?.health || ""), asked = disk?.smart?.ok === true || !!disk?.ata, erasing = !why.length && !!disk?.sanitize, when = disk?.smartOld && disk?.smart?.ok === true && disk.smartAt ? clock(disk.smartAt) : "", old = !!when && !why.length && !erasing, healthy = !why.length && !erasing && !old && asked && OK.test(system);
    // Only the drive's own health log is its own word. For a SATA drive the system's word is shown as what it is.
    const bySystem = healthy && disk?.smart?.ok !== true;
    // Without the drive's own health log nobody asked the drive, so the system's word alone does not make it healthy. A SATA drive's values hold no verdict of their own.
    const calm = erasing ? "Erasing" : old ? "Old" : healthy ? "Healthy" : !asked && OK.test(system) ? "Not read" : disk?.ata && SILENT.test(system) ? "No verdict" : SILENT.test(system) ? (system === "Not checked" ? "Not read" : "Unknown") : system;
    return { why, attention: why.length > 0, healthy, erasing, silent: calm === "No verdict" && !why.length, old, bySystem, unread: !why.length && !healthy && !erasing && !old && calm !== "No verdict", onlyHot: why.length === 1 && why[0].id === "hot", tone: why.length ? "bad" : healthy && !bySystem ? "ok" : "off",
      word: why.length ? why[0].word : old ? "Old values, read at " + when : bySystem ? "Healthy, says " + (disk.linuxDevice ? "Linux" : "Windows") : calm, short: why.length ? why[0].short : calm,
      // The small line under the short word: when an old reading is from, or who says so.
      note: when ? "from " + when : bySystem ? "says " + (disk.linuxDevice ? "Linux" : "Windows") : "",
      badge: why.length ? "Needs attention: " + (why.length > 1 ? why.length + " warnings" : why[0].word.toLowerCase()) + (when ? ", old values from " + when : "") : "" };
  }

  // states: what of() gave for every drive. One kind of problem is named, several are counted together.
  function count(states) {
    const bad = states.filter((state) => state.attention), kinds = new Set(bad.map((state) => state.why[0].id)), unread = states.filter((state) => state.unread).length, silent = states.filter((state) => state.silent).length, healthy = states.filter((state) => state.healthy).length, erasing = states.filter((state) => state.erasing).length, old = states.filter((state) => state.old).length, said = states.filter((state) => state.bySystem).length;
    const quiet = [erasing && erasing + " erasing", old && old + " old", unread && unread + " not read", silent && silent + " without a verdict", said && said + " by " + states.find((state) => state.bySystem).note.replace("says ", "")].filter(Boolean).join(", ");
    const rest = !bad.length ? quiet : kinds.size === 1 ? bad.length + " " + WORDS[[...kinds][0]][1] : bad.length + (bad.length === 1 ? " needs attention" : " need attention");
    const text = healthy + " of " + states.length + " healthy" + (rest ? ", " + rest : "");
    // short fits the narrow All drives card, which has room to name heat but not every other warning, nor who says so.
    return { healthy, total: states.length, bad: bad.length, unread, rest, text, short: !bad.length ? healthy + " of " + states.length + " healthy" + (quiet && !/^\d+ by /.test(quiet) ? ", " + quiet.split(", ")[0] : "") : kinds.size === 1 && kinds.has("hot") ? text : bad.length + " of " + states.length + (bad.length === 1 ? " needs" : " need") + " attention" };
  }
  return { reasons, of, count, tempTone, heat, heatTone };
})();
if (typeof module !== "undefined") module.exports = DriveHealth;
