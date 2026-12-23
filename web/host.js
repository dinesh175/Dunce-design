// What the editor asks of the page: storage, downloads, file pickers and the clipboard.
// The Rust side is crates/dunce-platform/src/web.rs.
"use strict";

window.dunceHost = (() => {
  const STORE = "files";
  let db = null;
  let problem = null;
  let files = [];
  let html = null;

  const done = (request) => new Promise((resolve, reject) => {
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });

  function open() {
    const request = indexedDB.open("dunce-design", 1);
    request.onupgradeneeded = () => request.result.createObjectStore(STORE);
    return done(request);
  }

  const read = async (list) => Promise.all([...list].map(async (f) => [f.name, new Uint8Array(await f.arrayBuffer())]));

  const pointer = () => document.getElementById("editor");
  // The editor only draws when something happens; a harmless event makes it look at what arrived.
  const nudge = () => pointer().dispatchEvent(new PointerEvent("pointermove", { bubbles: true, clientX: last.x, clientY: last.y }));
  const last = { x: 0, y: 0 };
  addEventListener("pointermove", (e) => { if (e.isTrusted) { last.x = e.clientX; last.y = e.clientY; } }, true);

  async function receive(list) {
    try {
      files.push(...await read(list));
    } catch (e) {
      problem = `Cannot read the file: ${e.message}`;
    }
    nudge();
  }

  addEventListener("dragover", (e) => e.preventDefault());
  addEventListener("drop", (e) => {
    e.preventDefault();
    if (e.dataTransfer.files.length) receive(e.dataTransfer.files);
  });
  // Runs before the editor sees the paste, so it can ask for the formatted text.
  addEventListener("paste", (e) => {
    html = e.clipboardData.getData("text/html") || null;
    if (e.clipboardData.files.length && !e.clipboardData.getData("text/plain")) {
      e.preventDefault();
      e.stopImmediatePropagation();
      receive(e.clipboardData.files);
    }
  }, true);

  return {
    // One tab at a time: each keeps the whole library in memory and would overwrite the other's.
    lock() {
      if (!navigator.locks) return Promise.resolve(true);
      return new Promise((resolve) => {
        navigator.locks.request("dunce-design", { ifAvailable: true }, (lock) => {
          resolve(!!lock);
          return lock ? new Promise(() => {}) : undefined;
        });
      });
    },

    async load() {
      try {
        db = await open();
      } catch (e) {
        problem = "This browser does not allow saving here, so your files are lost when you close the tab. Use File > Save as to keep them.";
        return [];
      }
      navigator.storage?.persist?.();
      const store = db.transaction(STORE).objectStore(STORE);
      const [keys, values] = await Promise.all([done(store.getAllKeys()), done(store.getAll())]);
      return keys.map((key, i) => [key, values[i].bytes, values[i].modified]);
    },

    store(writes, removals) {
      if (!db) return;
      const failed = (e) => {
        const full = e?.name === "QuotaExceededError";
        problem = full ? "The browser's storage is full: your last changes are not saved. Download the file, then delete some." : `Your last changes could not be saved: ${e?.message}`;
        nudge();
      };
      try {
        const transaction = db.transaction(STORE, "readwrite");
        const store = transaction.objectStore(STORE);
        for (const key of removals) store.delete(key);
        for (const [key, bytes, modified] of writes) store.put({ bytes, modified }, key);
        transaction.onabort = () => failed(transaction.error);
      } catch (e) {
        failed(e);
      }
    },

    download(name, bytes) {
      const url = URL.createObjectURL(new Blob([bytes], { type: "application/octet-stream" }));
      const a = Object.assign(document.createElement("a"), { href: url, download: name });
      a.click();
      setTimeout(() => URL.revokeObjectURL(url), 60000);
    },

    pick(accept, multiple) {
      return new Promise((resolve, reject) => {
        const input = Object.assign(document.createElement("input"), { type: "file", accept, multiple });
        input.onchange = () => read(input.files).then(resolve, reject);
        input.oncancel = () => resolve([]);
        input.click();
      });
    },

    async fetchBytes(url) {
      const response = await fetch(url);
      if (response.status === 404) return null;
      if (!response.ok) throw new Error(`the server answered ${response.status}`);
      return new Uint8Array(await response.arrayBuffer());
    },

    copyText(text) {
      navigator.clipboard?.writeText(text).catch((e) => { problem = `Copy failed: ${e.message}`; nudge(); });
    },

    copyImage(width, height, rgba) {
      const canvas = Object.assign(document.createElement("canvas"), { width, height });
      canvas.getContext("2d").putImageData(new ImageData(new Uint8ClampedArray(rgba), width, height), 0, 0);
      const png = new Promise((resolve) => canvas.toBlob(resolve, "image/png"));
      navigator.clipboard?.write([new ClipboardItem({ "image/png": png })]).catch((e) => { problem = `Copy failed: ${e.message}`; nudge(); });
    },

    pastedHtml() {
      const value = html;
      html = null;
      return value ?? undefined;
    },

    takeFiles() {
      const taken = files;
      files = [];
      return taken;
    },

    takeError() {
      const taken = problem;
      problem = null;
      return taken ?? undefined;
    },

    openUrl(url) {
      window.open(url, "_blank", "noopener");
    },

    ready() {
      document.getElementById("status").hidden = true;
      pointer().focus();
    },

    failed(why, plain) {
      const status = document.getElementById("status");
      document.getElementById("message").textContent = plain ? why : `Dunce Design stopped: ${why}. Your saved files are safe.`;
      document.getElementById("bar").hidden = true;
      const again = document.getElementById("again");
      again.hidden = false;
      again.onclick = () => location.reload();
      status.hidden = false;
    },
  };
})();
