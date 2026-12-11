// LevelUpWorld OneDoor: Vercel Node function that boots the Rust binary (musl static) and proxies to it.
// Cold start: copy the read-only bundle to /tmp, write the production key ring from the ONEDOOR_KEYS_JSON env var
// (fail closed if absent), run the autonomous startup pipeline (monitor + self-heal in dry-run gate mode), then serve.
const { spawn, spawnSync } = require("child_process");
const fs = require("fs");
const path = require("path");
const http = require("http");

const ROOT = "/tmp/onedoor";
const zlib = require("zlib");
const PARTS = path.join(__dirname, "..", "bin", "parts");
const BIN = "/tmp/onedoor-bin/onedoor";

// The static Rust binary ships gzip-compressed in chunks (upload size); reassemble once per cold start.
function ensureBinary() {
  if (fs.existsSync(BIN)) return;
  const parts = fs.readdirSync(PARTS).filter((f) => f.startsWith("onedoor.gz.")).sort();
  const gz = Buffer.concat(parts.map((f) => fs.readFileSync(path.join(PARTS, f))));
  fs.mkdirSync(path.dirname(BIN), { recursive: true });
  fs.writeFileSync(BIN, zlib.gunzipSync(gz), { mode: 0o755 });
}
const BUNDLE = path.join(__dirname, "..", "bundle");
const PORT = 8787;
const aura = require("./aura.js");
const crypto = require("crypto");
let auraSync = { status: "not configured" };
let boot = null;

function env() {
  return { ...process.env, ONEDOOR_ROOT: ROOT, ONEDOOR_MODE: "production", ONEDOOR_CASES: "off",
    ONEDOOR_GRAPH_LAYER: aura.configured()
      ? "Neo4j AuraDB (public graph mirror, /api/graph reads, trajectory writes) + embedded Relate (screening/path reasoning, signed audit ledger)"
      : "embedded relate (bundled store); Neo4j AuraDB not configured" };
}

function start() {
  if (boot) return boot;
  boot = new Promise((resolve, reject) => {
    if (!process.env.ONEDOOR_KEYS_JSON) return reject(new Error("ONEDOOR_KEYS_JSON not configured; refusing to run with ad-hoc keys"));
    ensureBinary();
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
  }).then(async (s) => {
    if (aura.configured()) {
      try {
        const ds = JSON.parse(fs.readFileSync(path.join(BUNDLE, "data", "programs.json"), "utf8"));
        auraSync = { status: "synced", ...(await aura.syncGraph(ds)), transport: aura.state().transport };
      } catch (e) { auraSync = { status: "error", error: String(e.message || e).slice(0, 200) }; }
    }
    return s;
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
  const url = req.url || "/";
  const send = (code, obj, extra = {}) => {
    res.statusCode = code; res.setHeader("Content-Type", "application/json"); res.setHeader("X-Content-Type-Options", "nosniff");
    for (const [k, v] of Object.entries(extra)) res.setHeader(k, v);
    res.end(JSON.stringify(obj));
  };
  if (req.method === "GET" && url.startsWith("/api/aura/health")) {
    if (!aura.configured()) return send(200, { configured: false });
    try { return send(200, { ...(await aura.health()), sync: auraSync }); } catch (e) { return send(502, { configured: true, error: String(e.message || e).slice(0, 200) }); }
  }
  if (req.method === "GET" && url.startsWith("/api/graph") && aura.configured()) {
    try { return send(200, await aura.graphView(), { "X-Graph-Source": "neo4j-aura" }); } catch (_) { /* fall back to embedded Relate below */ }
  }
  const p = http.request({ host: "127.0.0.1", port: PORT, path: url, method: req.method,
    headers: { "content-type": req.headers["content-type"] || "application/json", "content-length": body.length } }, (r) => {
    const out = [];
    r.on("data", (d) => out.push(d));
    r.on("end", async () => {
      let buf = Buffer.concat(out);
      const extra = {};
      if (url.startsWith("/api/health")) {
        try { const j = JSON.parse(buf); j.aura = aura.configured() ? auraSync : { status: "not configured" }; buf = Buffer.from(JSON.stringify(j)); } catch (_) {}
      }
      if (req.method === "POST" && url.startsWith("/api/") && url.includes("screen") && aura.configured()) {
        // content-hash-deduped trajectory row in Aura: request digest + outcome only, never the household's answers
        try {
          const t = await aura.recordTrajectory({ kind: "api_screen", path: url.split("?")[0], status: r.statusCode,
            request_digest: crypto.createHash("sha256").update(body).digest("hex").slice(0, 16), agent: "monitor+answer+checker" });
          extra["X-Aura-Trajectory"] = t.content_hash.slice(0, 16) + ";seen=" + t.seen;
        } catch (e) { extra["X-Aura-Trajectory"] = "error"; }
      }
      res.statusCode = r.statusCode;
      for (const h of ["content-type", "content-security-policy"]) if (r.headers[h]) res.setHeader(h, r.headers[h]);
      for (const [k, v] of Object.entries(extra)) res.setHeader(k, v);
      res.setHeader("X-Content-Type-Options", "nosniff");
      res.setHeader("Referrer-Policy", "no-referrer");
      res.end(buf);
    });
  });
  p.on("error", (e) => send(502, { error: String(e) }));
  p.end(body);
};
