// Takes a picture of every mockup at twice its size, in all three themes, and
// names what does not fit: `node design/app/shots.mjs all.html <folder> [part of a name, another]`.
// Needs Google Chrome (or $CHROME) and nothing else.
import { spawn } from "node:child_process";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";

const [page, folder, wanted = ""] = process.argv.slice(2);
if (!page || !folder) {
  console.error("usage: node design/app/shots.mjs all.html <folder> [part of a name, another]");
  process.exit(2);
}
const program = process.env.CHROME ?? "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
const profile = await mkdtemp(join(tmpdir(), "mph-shots-"));
const chrome = spawn(program, [
  "--headless=new", "--remote-debugging-port=0", `--user-data-dir=${profile}`,
  "--no-first-run", "--hide-scrollbars", "about:blank",
], { stdio: ["ignore", "ignore", "pipe"] });
const gone = new Promise(done => chrome.once("exit", done));

/** Says what is cut or sticks out of its frame. An ellipsis is meant only where `data-cut` says so. */
function misfits(frame) {
  const found = [];
  const edge = frame.getBoundingClientRect();
  for (const element of frame.querySelectorAll("*")) {
    if (element.closest("svg, [data-scrolls], [data-cut]")) continue;
    const text = element.textContent.trim().replace(/\s+/g, " ").slice(0, 50);
    const style = getComputedStyle(element);
    if (element.scrollWidth > element.clientWidth + 1 && element.clientWidth && style.overflowX !== "visible")
      found.push(`cut by ${element.scrollWidth - element.clientWidth}: ${text}`);
    if (element.scrollHeight > element.clientHeight + 1 && element.clientHeight && style.overflowY !== "visible")
      found.push(`${element.scrollHeight - element.clientHeight} too tall: .${element.className} ${text}`);
    const box = element.getBoundingClientRect();
    if (box.width && (box.right > edge.right + 1 || box.left < edge.left - 1 || box.bottom > edge.bottom + 1))
      found.push(`leaves the frame: .${element.className} ${text}`);
  }
  return found;
}

try {
  const address = await new Promise((done, failed) => {
    let said = "";
    chrome.stderr.on("data", data => {
      said += data;
      const found = said.match(/DevTools listening on (\S+)/);
      if (found) done(found[1]);
    });
    chrome.once("exit", () => failed(new Error(`Chrome did not start: ${said}`)));
  });
  const socket = new WebSocket(address);
  await new Promise((done, failed) => { socket.onopen = done; socket.onerror = failed; });
  const waiting = new Map();
  let last = 0;
  socket.onmessage = ({ data }) => {
    const { id, result, error } = JSON.parse(data);
    if (!waiting.has(id)) return;
    const [done, failed] = waiting.get(id);
    waiting.delete(id);
    error ? failed(new Error(error.message)) : done(result);
  };
  let sessionId;
  const call = (method, params = {}) => new Promise((done, failed) => {
    waiting.set(++last, [done, failed]);
    socket.send(JSON.stringify({ id: last, method, params, sessionId }));
  });
  const run = async expression => {
    const { result, exceptionDetails } = await call("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true });
    if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
    return result.value;
  };

  await mkdir(folder, { recursive: true });
  const { targetId } = await call("Target.createTarget", { url: "about:blank" });
  ({ sessionId } = await call("Target.attachToTarget", { targetId, flatten: true }));
  await call("Emulation.setDeviceMetricsOverride", { width: 1560, height: 1000, deviceScaleFactor: 2, mobile: false });
  await call("Page.navigate", { url: pathToFileURL(resolve(page)).href + "#light" });
  while (!(await run("document.readyState === 'complete' && !!document.querySelector('[data-shot]')")));
  await run("document.fonts.ready.then(() => document.body.dataset.flat = '1')");

  let taken = 0;
  for (const theme of ["light", "dark", "tokyo"]) {
    const frames = await run(`(${async (theme, wanted) => {
      location.hash = theme;
      document.body.className = theme;
      await new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done)));
      return [...document.querySelectorAll("[data-shot]")].filter(f => wanted.split(",").some(part => f.dataset.shot.includes(part.trim()))).map(f => {
        const box = f.getBoundingClientRect();
        return { name: f.dataset.shot, x: box.x + scrollX, y: box.y + scrollY, width: box.width, height: box.height };
      });
    }})(${JSON.stringify(theme)}, ${JSON.stringify(wanted)})`);
    for (const { name, ...box } of frames) {
      if (theme === "light")
        for (const what of await run(`(${misfits})(document.querySelector('[data-shot="${name}"]'))`)) console.log(`${name}: ${what}`);
      const { data } = await call("Page.captureScreenshot", { format: "png", captureBeyondViewport: true, clip: { ...box, scale: 1 } });
      await writeFile(join(folder, `${name}-${theme}.png`), Buffer.from(data, "base64"));
      taken++;
    }
  }
  console.log(`${taken} pictures in ${folder}`);
} finally {
  chrome.kill();
  await gone;
  await rm(profile, { recursive: true, force: true, maxRetries: 5 });
}
