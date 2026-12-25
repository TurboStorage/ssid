"use strict";
/* Says in words what a drive's erase counts mean. */
const EraseCounts = (() => {
  const whole = (value) => Number(value).toLocaleString("en-US"), known = (value) => value != null && Number.isFinite(Number(value));
  const share = (count, rating) => { const part = count / rating * 100; return (part > 0 && part < 0.1 ? "under 0.1" : part < 10 ? String(Math.round(part * 10) / 10) : String(Math.round(part))) + "%"; };

  /* counts: { unit, average, min, max, ratings: [{ value, by }], cache, mixed }. cache marks blocks that hold one bit in each cell. mixed means the list cannot tell those apart. */
  function explain(counts) {
    if (!counts || !known(counts.average) || !known(counts.max)) return [];
    const { unit, average, max } = counts, times = average > 0 ? max / average : 0;
    const said = ["Each number is how often one " + unit + " has been erased. Flash must be erased before it can be written again, and every erase wears it a little."];
    if (Number(max) === 0) return [...said, "No " + unit + " has been erased yet."];
    said.push("The average is " + whole(average) + ". The most used " + unit + " is at " + whole(max) + (times >= 1.05 ? ", " + (Math.round(times * 10) / 10) + " times the average" : "") + ". The controller tries to spread the erases evenly.");
    if (counts.cache) return [...said, "These blocks hold one bit in each cell, as fast cache or for the controller's own data. They take far more erases than the main blocks, and SSID does not know their rating."];
    const ratings = (counts.ratings || []).filter((rating, i, all) => Number(rating.value) > 0 && all.findIndex((other) => Number(other.value) === Number(rating.value)) === i);
    if (!ratings.length) return [...said, "SSID does not know how many erases this flash is rated for, so it cannot say how much of its life that is."];
    for (const { value, by } of ratings) said.push("Rated for " + whole(value) + " erases by " + by + ": the average is " + share(average, value) + " of it" + (counts.mixed ? "" : ", the most used " + unit + " " + share(max, value)) + ".");
    said.push("A rating is what the maker promises, not the point where a block fails.");
    if (counts.mixed) said.push("This list does not say which blocks work as fast cache. Those are made for far more erases, so SSID does not measure the highest count against the rating, and they can raise the average.");
    return said;
  }
  return { explain };
})();
if (typeof module !== "undefined") module.exports = EraseCounts;
