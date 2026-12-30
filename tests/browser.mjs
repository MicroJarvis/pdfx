import { execFile, spawn } from "node:child_process";
import { accessSync, constants, readdirSync, statSync } from "node:fs";
import { homedir } from "node:os";
import { delimiter, join } from "node:path";
import { promisify } from "node:util";

function executable(file) {
  try {
    accessSync(file, constants.X_OK);
    return statSync(file).isFile();
  } catch {
    return false;
  }
}

// Full Chrome can hang during teardown on a sleeping Mac even for a static
// page. Prefer the installed display-independent shell, without downloading
// a browser or retrying a failed launch with a different implementation.
function macShell() {
  const onPath = (process.env.PATH ?? "").split(delimiter).filter(Boolean)
    .map(dir => join(dir, "chrome-headless-shell")).find(executable);
  if (onPath) return onPath;
  const cache = process.env.PLAYWRIGHT_BROWSERS_PATH || join(homedir(), "Library", "Caches", "ms-playwright");
  let builds;
  try {
    builds = readdirSync(cache);
  } catch {
    return;
  }
  const arch = process.arch === "arm64" ? "arm64" : "x64";
  return builds.filter(name => /^chromium_headless_shell-\d+$/.test(name))
    .sort((a, b) => b.localeCompare(a, "en", { numeric: true }))
    .flatMap(name => [
      join(cache, name, "chrome-headless-shell-mac-" + arch, "chrome-headless-shell"),
      join(cache, name, "chrome-mac", "headless_shell"),
    ]).find(executable);
}

export const chrome = process.env.CHROME_BIN || (process.platform === "darwin" && macShell()) ||
  ["/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", "/usr/bin/google-chrome", "/usr/bin/chromium"].find(executable);

const flags = ["--headless", "--no-first-run", "--disable-background-networking"];

// execFile rejects nonzero exits and signals. A hung process cannot turn the
// deadline into success by handling SIGTERM and exiting with code zero.
export function dumpDom(args) {
  return promisify(execFile)(chrome, [...flags, ...args], { timeout: 15_000, killSignal: "SIGKILL" });
}

export function launchBrowser(dir, timeout) {
  const child = spawn(chrome, [...flags, "--user-data-dir=" + dir, "--remote-debugging-pipe", "about:blank"],
    { stdio: ["ignore", "ignore", "ignore", "pipe", "pipe"] });
  const pending = new Map();
  let id = 0, buffer = "", failure, closing = false, terminating = false;
  function fail(error) {
    failure ??= error;
    for (const finish of pending.values()) finish(failure);
  }
  const closed = new Promise(resolve => child.once("close", (code, signal) => {
    if ((!closing || !terminating) && (code !== 0 || signal || pending.size)) {
      fail(new Error(`Chrome closed with code ${code}, signal ${signal}, pending ${pending.size}`));
    }
    resolve();
  }));
  child.on("error", fail);
  child.stdio[3].on("error", fail);
  child.stdio[4].on("error", fail).setEncoding("utf8").on("data", chunk => {
    const packets = (buffer + chunk).split("\0");
    buffer = packets.pop();
    for (const packet of packets) {
      try {
        const message = JSON.parse(packet);
        pending.get(message.id)?.(message.error && new Error(message.error.message), message.result);
      } catch (error) {
        fail(error);
      }
    }
  });
  function request(method, params = {}, sessionId, limit = timeout) {
    if (failure) return Promise.reject(failure);
    return new Promise((resolve, reject) => {
      const requestId = ++id;
      const finish = (error, result) => {
        clearTimeout(timer);
        pending.delete(requestId);
        if (error) reject(error);
        else resolve(result);
      };
      const timer = setTimeout(() => finish(new Error(method + " timed out")), limit);
      pending.set(requestId, finish);
      child.stdio[3].write(JSON.stringify({ id: requestId, sessionId, method, params }) + "\0");
    });
  }
  // The pipe accepts writes before Chrome starts reading. Only the private
  // startup probe gets a launch budget. No target command is queued until
  // Chrome replies, and every caller still gets the original command timer.
  let ready;
  async function handshake() {
    try {
      const version = await request("Browser.getVersion", {}, undefined, 10_000);
      if (!version?.protocolVersion) throw new Error("Missing CDP protocol version");
    } catch (error) {
      fail(new Error("Chrome startup failed: " + error.message, { cause: error }));
      child.kill("SIGKILL");
      throw failure;
    }
  }
  async function send(method, params, sessionId) {
    ready ??= handshake();
    await ready;
    return request(method, params, sessionId);
  }
  async function close() {
    closing = true;
    let closeError;
    try {
      await request("Browser.close");
    } catch (error) {
      closeError = error;
    }
    if (child.exitCode === null) {
      // Browser.close may acknowledge the request while the headless shell
      // keeps its pipe process alive. Reap that process explicitly after the
      // protocol shutdown, with a short hard-stop fallback for a real hang.
      terminating = true;
      child.kill("SIGTERM");
    }
    if (child.exitCode === null) {
      await Promise.race([
        closed,
        new Promise(resolve => setTimeout(() => {
          if (child.exitCode === null) {
            terminating = true;
            child.kill("SIGKILL");
          }
          resolve();
        }, 2_000)),
      ]);
    }
    await closed;
    if (closeError) throw closeError;
    if (failure) throw failure;
  }
  return { send, close };
}
