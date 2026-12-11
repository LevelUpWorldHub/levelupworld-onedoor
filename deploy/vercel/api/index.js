// LevelUpWorld OneDoor: Vercel Node function that boots the Rust binary (musl static) and proxies to it.
// Cold start: copy the read-only bundle to /tmp, write the production key ring from the ONEDOOR_KEYS_JSON env var
// (fail closed if absent), run the autonomous startup pipeline (monitor + self-heal in dry-run gate mode), then serve.
const { spawn, spawnSync } = require("child_process");
const fs = require("fs");
const path = require("path");
const http = require("http");

const ROOT = "/tmp/onedoor";
const BIN = path.join(__dirname, "..", "bin", "onedoor");
const BUNDLE = path.join(__dirname, "..", "bundle");
const PORT = 8787;
let boot = null;

function env() {
  return { ...process.env, ONEDOOR_ROOT: ROOT, ONEDOOR_MODE: "production", ONEDOOR_CASES: "off",
    ONEDOOR_GRAPH_LAYER: process.env.ONEDOOR_GRAPH_LAYER || "embedded relate (bundled store); Neo4j AuraDB pending" };
}

function start() {
  if (boot) return boot;
  boot = new Promise((resolve, reject) => {
    if (!process.env.ONEDOOR_KEYS_JSON) return reject(new Error("ONEDOOR_KEYS_JSON not configured; refusing to run with ad-hoc keys"));
    fs.rmSync(ROOT, { recursive: true, force: true });
    for (const d of ["data", "compliance", "config", "store"]) fs.cpSync(path.join(BUNDLE, d), path.join(ROOT, d), { recursive: true });
    fs.mkdirSync(path.join(ROOT, "keys"), { recursive: true, mode: 0o700 });
    fs.mkdirSync(path.join(ROOT, "runtime"), { recursive: true });
    fs.writeFileSync(path.join(ROOT, "keys", "keys.json"), process.env.ONEDOOR_KEYS_JSON, { mode: 0o600 });
    const b = spawnSync(BIN, ["build"], { env: env(), encoding: "utf8", timeout: 20000 });
    let status = "unknown";
    try { status = JSON.parse(b.stdout).status; } catch (_) {}
    if (status !== "Passed") return reject(new Error("startup pipeline did not pass: " + status + " " + (b.stderr || "").slice(0, 300)));
    const child = spawn(BIN, ["serve", "--addr", "127.0.0.1:" + PORT], { env: env(), stdio: ["ignore", "ignore", "pipe"] });
    child.on("exit", () => { boot = null; });
    let tries = 0;
    const ping = () => http.get({ host: "127.0.0.1", port: PORT, path: "/api/health" }, (r) => { r.resume(); resolve(status); })
      .on("error", () => (++tries > 100 ? reject(new Error("server did not start")) : setTimeout(ping, 50)));
    ping();
  });
  boot.catch(() => { boot = null; });
  return boot;
}

module.exports = async (req, res) => {
  try { await start(); } catch (e) {
    res.statusCode = 503; res.setHeader("Content-Type", "application/json");
    return res.end(JSON.stringify({ ok: false, error: String(e.message || e) }));
  }
  const chunks = [];
  for await (const c of req) chunks.push(c);
  const body = Buffer.concat(chunks);
  const p = http.request({ host: "127.0.0.1", port: PORT, path: req.url, method: req.method,
    headers: { "content-type": req.headers["content-type"] || "application/json", "content-length": body.length } }, (r) => {
    res.statusCode = r.statusCode;
    for (const h of ["content-type", "content-security-policy"]) if (r.headers[h]) res.setHeader(h, r.headers[h]);
    res.setHeader("X-Content-Type-Options", "nosniff");
    res.setHeader("Referrer-Policy", "no-referrer");
    r.pipe(res);
  });
  p.on("error", (e) => { res.statusCode = 502; res.end(JSON.stringify({ error: String(e) })); });
  p.end(body);
};
