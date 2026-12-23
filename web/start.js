// Downloads the editor with a progress bar, then runs it.
import init from "./dunce.js";

// The single-file version (scripts/single-page.py) carries the editor inside the page.
const packed = document.getElementById("packed");
// WebGL 2 draws everything the editor needs and is the mode it is tested in, so WebGPU stays off.
Object.defineProperty(navigator, "gpu", { value: undefined, configurable: true });
const bar = document.querySelector("#bar i");

async function download(url) {
  const response = await fetch(url);
  if (!response.ok) throw new Error(`The editor could not be downloaded (${response.status}).`);
  const total = Number(document.documentElement.dataset.size) || Number(response.headers.get("content-length"));
  let done = 0;
  const counted = response.body.pipeThrough(new TransformStream({
    transform(chunk, out) {
      done += chunk.byteLength;
      if (total) bar.style.width = `${Math.min(100, (100 * done) / total)}%`;
      out.enqueue(chunk);
    },
  }));
  return new Response(counted, { headers: { "content-type": "application/wasm" } });
}

function unpack() {
  const text = atob(packed.textContent);
  const bytes = Uint8Array.from(text, (c) => c.charCodeAt(0));
  const wasm = new Blob([bytes]).stream().pipeThrough(new DecompressionStream("gzip"));
  return new Response(wasm, { headers: { "content-type": "application/wasm" } });
}

try {
  if (await dunceHost.lock()) {
    await init({ module_or_path: packed ? unpack() : await download(new URL("dunce_bg.wasm", import.meta.url)) });
  } else {
    dunceHost.failed("Dunce Design is already open in another tab. Close that tab, then reload this one.", true);
  }
} catch (e) {
  dunceHost.failed(e?.message ?? String(e), true);
}
