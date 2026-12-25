"use strict";
/* Watches a Sanitize, the drive's own erase of everything, and tells whether it still moves. */
const DriveSanitize = (() => {
  const MINUTE = 6e4, STILL = 2 * MINUTE, STUCK = 10 * MINUTE, GAP = MINUTE / 2, MISSES = 6;
  const seen = new Map();

  function span(ms) {
    const minutes = Math.floor(ms / MINUTE), hours = Math.floor(minutes / 60);
    return hours ? hours + " h " + (minutes % 60) + " min" : minutes ? minutes + " min" : Math.floor(ms / 1000) + " s";
  }

  /* log: { running, failed, progress, estimateSeconds } from the drive's Sanitize Status log, or nothing when it gave no answer. After six of those in a row SSID no longer knows.
     The clock only runs between equal readings that follow each other, not while the computer sleeps or SSID is busy. */
  function take(key, log, now = Date.now()) {
    const old = seen.get(key);
    if (!log) { if (old && ++old.missed >= MISSES) seen.delete(key); return; }
    if (!log.running && !log.failed) { seen.delete(key); return; }
    const same = old && old.log.running && log.running && old.log.progress === log.progress, gap = same ? now - old.last : 0;
    seen.set(key, { log, still: same ? old.still + (gap > 0 && gap <= GAP ? gap : 0) : 0, last: now, missed: 0 });
  }

  function of(key) {
    const entry = seen.get(key);
    if (!entry) return null;
    if (entry.log.failed) return { state: "failed" };
    const { still } = entry, patience = Math.max(STUCK, (Number(entry.log.estimateSeconds) || 0) * 2000);
    return { state: still >= patience ? "stuck" : still >= STILL ? "still" : "running", percent: Math.round(entry.log.progress / 65536 * 100), stillText: still >= STILL ? span(still) : "" };
  }

  const TITLES = { running: "Sanitize is running", still: "Sanitize is not moving", stuck: "Sanitize is stuck", failed: "The last Sanitize failed" };
  const REFUSES = "The drive refuses reads and writes until the Sanitize ends. That is how a Sanitize works and does not mean the drive is broken. Turning the computer off is not meant to stop it either.";
  /* What to show for a state: pairs of a short name and a sentence. */
  function lines(state) {
    if (state.state === "failed") return [
      ["What it means", "The erase failed, so old data may still be there. The drive can refuse reads and writes until a new Sanitize finishes."],
      ["What you can do", "Look for newer firmware from the drive's maker, then run the Sanitize again with the tool that started it. SSID has no function that erases."],
    ];
    if (state.state === "running") return [["What it means", "The drive is erasing everything it holds. " + REFUSES], ["What you can do", "Leave it powered and wait."]];
    return [
      ["Standing still", "At " + state.percent + "% for " + state.stillText + " while SSID watched. It may have stood there longer." + (state.state === "still" ? " Some drives report in big steps, so give it more time." : "")],
      ["What it means", REFUSES],
      ["What helped in our tests", "One Intel H10 with firmware G001 stood at 1% for up to 31 minutes, in 4 of 4 tries. After newer firmware, G003, the same Sanitize finished in 4 of 4. Cutting the power made it report \"finished\" 4 of 6 times, but we never saw the erase happen, so do not count on the data being gone."],
      ["What you can do", "Look for newer firmware from the drive's maker. When the drive answers again, run the Sanitize once more and check that the data is gone."],
    ];
  }
  return { take, of, lines, title: (state) => TITLES[state.state] };
})();
if (typeof module !== "undefined") module.exports = DriveSanitize;
