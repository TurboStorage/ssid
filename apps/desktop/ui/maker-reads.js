"use strict";
/* The reads made for one maker's controllers: a line that says what goes out, a button, and what came back. */
const MakerReads = (() => {
  const kept = new Map();
  const of = (token) => { if (!kept.has(token)) kept.set(token, { offers: null, results: new Map(), busy: "" }); return kept.get(token); };
  const el = (tag, className, text) => { const node = document.createElement(tag); if (className) node.className = className; if (text != null) node.textContent = text; return node; };
  const whole = (value) => Number(value).toLocaleString("en-US");

  /* Whether one of the reads is made for this drive's controller. Undefined before the list is there. */
  const made = (token) => kept.get(token)?.offers?.some((offer) => offer.fits);

  /* Whether one of the reads brought back the flash of this drive. */
  const flashFound = (token) => [...(kept.get(token)?.results.values() || [])].some(hasFlash);
  const hasFlash = (result) => !!(result?.ok && result.flash?.length);

  /* Neighbours with the same flash stand in one row. */
  function banks(flash) {
    const rows = [];
    for (const bank of flash || []) {
      const last = rows[rows.length - 1];
      if (last && last.id === bank.id) { last.to = bank.place; last.count++; } else rows.push({ from: bank.place, to: bank.place, count: bank.place === "Every bank" ? "All" : 1, id: bank.id, name: bank.name && bank.name + (bank.codeOnly ? " (from VLO's rules, not checked with a real chip)" : "") });
    }
    return rows.map((row) => [row.from === row.to ? row.from : row.from + " to " + row.to, row.count, row.id, row.name || "SSID does not know this ID"]);
  }
  const bytesOf = (pages) => (pages || []).reduce((sum, page) => sum + page.bytes, 0);
  function summary(result) {
    if (!result.ok) return result.error || "The drive was not read.";
    const count = result.commands;
    return "Read at " + new Date(result.readAt * 1000).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" }) + " with " + whole(count) + (count === 1 ? " command." : " commands.");
  }
  /* Those for this drive's controller first, then the rest: a brand's own number can hide who made the controller. */
  const sorted = (offers) => [offers.filter((offer) => offer.fits), offers.filter((offer) => !offer.fits)];

  function table(head, rows) {
    const node = el("table", "detail-table"), top = el("thead"), line = el("tr"), body = el("tbody"), wrap = el("div", "maker-scroll");
    for (const name of head) { const th = el("th", "", name); th.scope = "col"; line.append(th); }
    top.append(line);
    for (const row of rows) { const tr = el("tr"); for (const value of row) tr.append(el("td", "", String(value))); body.append(tr); }
    node.append(top, body);
    wrap.append(node);
    return wrap;
  }
  /* A long table is only made when somebody opens it. */
  function folded(title, content, open) {
    const fold = el("details", "maker-table"), fill = () => { if (fold.open && fold.childNodes.length === 1) fold.append(content()); };
    fold.open = !!open;
    fold.append(el("summary", "", title));
    fold.addEventListener("toggle", fill);
    fill();
    return fold;
  }
  function shown(result, tools) {
    const box = el("div", "maker-result");
    box.setAttribute("role", "status");
    box.append(el("p", result.ok ? "" : "maker-error", summary(result)));
    if (result.needsYes) {
      const line = el("div", "maker-save"), yes = el("button", "", "Send them anyway");
      yes.type = "button";
      yes.disabled = tools.waiting;
      yes.addEventListener("click", tools.anyway);
      line.append(yes);
      box.append(line);
    }
    if (result.ok) parts(box, result, tools);
    return box;
  }
  /* What was found, the same for a drive and for a file. */
  function parts(box, result, tools) {
    const list = el("div"), facts = [...(result.controller ? [["Controller", result.controller]] : []), ...(result.firmware ? [["Controller firmware", result.firmware]] : []), ...(result.facts || [])];
    if (facts.length) { tools.kv(list, facts); box.append(list); }
    const flash = banks(result.flash);
    if (flash.length) box.append(folded("Flash IDs", () => table(["Place", "Chip enables", "Flash ID", "Flash"], flash), true));
    for (const one of result.tables || []) box.append(folded(one.title + " (" + whole(one.rows.length) + ")", () => table(one.head, one.rows), one.rows.length <= 16));
    for (const note of result.notes || []) box.append(el("p", "", note));
    if (result.pages?.length) {
      const line = el("div", "maker-save"), button = el("button", "", "Save the pages");
      button.type = "button";
      button.addEventListener("click", tools.save);
      line.append(button, el("span", "", result.pages.length + (result.pages.length === 1 ? " page, " : " pages, ") + whole(bytesOf(result.pages)) + " bytes. They can contain the drive's serial number."));
      box.append(line);
    }
    return box;
  }

  /* A file somebody saved: the parts alone, because no drive was read. */
  function file(result, tools) {
    const box = el("div", "maker-result maker-file");
    parts(box, { ...result, pages: [] }, tools);
    return box;
  }

  /* tools: invoke, kv, busy(), before (what to do first with a drive the computer runs from), watch, onRead (a read ended), onError, onSaved */
  function card(token, tools) {
    const fold = el("details", "fold in-flash"), body = el("div", "maker-reads"), state = of(token);
    fold.dataset.area = "flash controller";
    fold.append(el("summary", "", "Flash read with the maker's own commands"), body);
    fold.hidden = true;
    let drawn = false;
    const row = (offer) => {
      const box = el("section", "maker-read"), ask = el("div", "maker-ask"), words = el("div"), button = el("button", "", state.busy === offer.id ? "Reading" : state.results.has(offer.id) ? "Read again" : "Read"), result = state.results.get(offer.id);
      button.type = "button";
      button.disabled = !!state.busy;
      button.setAttribute("aria-label", "Read with the " + offer.maker + " commands: " + offer.chips);
      button.addEventListener("click", () => void press(offer));
      words.append(el("h4", "", offer.maker + ": " + offer.chips), el("p", "", offer.sends + tools.before));
      if (offer.found) words.append(el("p", "maker-found", offer.found));
      ask.append(words, button);
      box.append(ask);
      if (result) box.append(shown(result, { ...tools, waiting: !!state.busy, save: () => void save(offer.id), anyway: () => void press(offer, true) }));
      return box;
    };
    const draw = () => {
      const [own, others] = sorted(state.offers || []), open = !!body.querySelector(".maker-others")?.open;
      fold.hidden = !state.offers?.length;
      if (own.length && !drawn) fold.open = true;
      drawn = true;
      body.replaceChildren(...own.map(row));
      if (!others.length) return;
      if (!own.length) return void body.append(el("p", "", "SSID knows no read made for this drive's controller. If you know who made the controller, choose that maker. Before anything goes to a drive that is not known to be of that maker, SSID says which controller it found and asks you again."), ...others.map(row));
      const rest = folded("Reads for other controllers", () => { const list = el("div", "maker-list"); list.append(...others.map(row)); return list; }, open || others.some((offer) => state.results.has(offer.id)));
      rest.classList.add("maker-others");
      body.append(rest);
    };
    const press = async (offer, sure = false) => {
      if (state.busy) return;
      if (tools.busy()) return void tools.onError("SSID is checking this drive. Press the button again when that is done.");
      state.busy = offer.id;
      state.redraw();
      try {
        state.results.set(offer.id, await tools.watch(tools.invoke("ssid_maker_read", { token, id: offer.id, sure })));
      } catch (error) {
        state.results.set(offer.id, { ok: false, error: String(error?.message || error) });
      }
      state.last = offer.id;
      state.busy = "";
      state.redraw();
      tools.onRead();
    };
    const save = async (id) => {
      try { tools.onSaved("Saved as " + await tools.invoke("ssid_save_maker_pages", { token, id })); } catch (error) { tools.onError(String(error?.message || error)); }
    };
    // The newest card of a drive shows the end of a run that began in an older one.
    state.redraw = draw;
    if (state.offers) draw();
    else tools.invoke("ssid_maker_reads", { token }).then((offers) => { state.offers = offers; state.redraw(); }, (error) => {
      // A card that stays away without a word looks like a drive without such reads.
      body.replaceChildren(el("p", "maker-error", "SSID could not list the reads for this drive. " + String(error?.message || error)));
      fold.hidden = false;
      fold.open = true;
    });
    return fold;
  }
  return { card, file, made, flashFound, hasFlash, banks, summary, sorted, bytesOf };
})();
if (typeof module !== "undefined") module.exports = MakerReads;
