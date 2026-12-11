// Neo4j AuraDB graph layer for LevelUpWorld OneDoor.
// Used when NEO4J_URI / NEO4J_USERNAME / NEO4J_PASSWORD / NEO4J_DATABASE are set (Vercel encrypted env vars).
// Transport: Bolt (neo4j-driver, neo4j+s://) first; if Bolt fails, the HTTPS Query API v2. Credentials never logged.
const crypto = require("crypto");
const cfg = () => ({ uri: process.env.NEO4J_URI, user: process.env.NEO4J_USERNAME, pass: process.env.NEO4J_PASSWORD, db: process.env.NEO4J_DATABASE || "neo4j" });
const configured = () => { const c = cfg(); return !!(c.uri && c.user && c.pass); };
let transport = null; // "bolt" | "https"
let driver = null;
let lastError = null;

function toPlain(v) {
  if (v && typeof v === "object") {
    if (typeof v.toNumber === "function") return v.toNumber();
    if (Array.isArray(v)) return v.map(toPlain);
    if (v.properties) return toPlain(v.properties);
    return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, toPlain(x)]));
  }
  return v;
}

async function viaBolt(statement, params) {
  const neo4j = require("neo4j-driver");
  const c = cfg();
  if (!driver) driver = neo4j.driver(c.uri, neo4j.auth.basic(c.user, c.pass), { connectionTimeout: 4000, connectionAcquisitionTimeout: 5000, disableLosslessIntegers: true });
  const r = await driver.executeQuery(statement, params, { database: c.db });
  return r.records.map((rec) => Object.fromEntries(rec.keys.map((k) => [k, toPlain(rec.get(k))])));
}

async function viaHttps(statement, params) {
  const c = cfg();
  const host = c.uri.replace(/^[a-z0-9+]+:\/\//, "").replace(/[:/].*$/, "");
  const res = await fetch(`https://${host}/db/${encodeURIComponent(c.db)}/query/v2`, {
    method: "POST",
    headers: { "content-type": "application/json", accept: "application/json",
      authorization: "Basic " + Buffer.from(`${c.user}:${c.pass}`).toString("base64") },
    body: JSON.stringify({ statement, parameters: params || {} }),
    signal: AbortSignal.timeout(10000),
  });
  const j = await res.json();
  if (!res.ok || (j.errors && j.errors.length)) throw new Error("query api " + res.status + ": " + JSON.stringify(j.errors || j).slice(0, 200));
  const { fields, values } = j.data;
  return values.map((row) => Object.fromEntries(fields.map((f, i) => [f, row[i]])));
}

async function query(statement, params = {}) {
  if (transport !== "https") {
    try { const r = await Promise.race([viaBolt(statement, params), new Promise((_, rej) => setTimeout(() => rej(new Error("bolt timeout 6s")), 6000))]); transport = "bolt"; return r; }
    catch (e) { lastError = "bolt: " + String(e.message || e).slice(0, 160); transport = "https"; try { if (driver) await driver.close(); } catch (_) {} driver = null; }
  }
  return viaHttps(statement, params);
}

const scalars = (o) => Object.fromEntries(Object.entries(o).filter(([, v]) => ["string", "number", "boolean"].includes(typeof v) || (Array.isArray(v) && v.every((x) => typeof x === "string"))));
const hash = (o) => crypto.createHash("sha256").update(JSON.stringify(o)).digest("hex");

// Idempotent mirror of the public benefits graph (MERGE on ids); returns counts read back from Aura.
async function syncGraph(dataset) {
  await query("UNWIND $rows AS r MERGE (a:Agency {id: r.id}) SET a += r", { rows: dataset.agencies.map(scalars) });
  await query("UNWIND $rows AS r MERGE (p:Program {id: r.id}) SET p += r", { rows: dataset.programs.map(scalars) });
  await query("UNWIND $rows AS r MERGE (d:Document {id: r.id}) SET d += r", { rows: dataset.documents.map(scalars) });
  await query("UNWIND $rows AS r MERGE (c:Channel {id: r.id}) SET c += r", { rows: dataset.channels.map(scalars) });
  await query("UNWIND $rows AS r MATCH (a:Program {id: r.from}), (b:Program {id: r.to}) MERGE (a)-[e:CONFERS]->(b) SET e.basis = r.basis, e.source = r.source", { rows: dataset.confers });
  await query("UNWIND $rows AS r MATCH (c:Channel {id: r.ch}), (p:Program {id: r.p}) MERGE (c)-[:ACCEPTS]->(p)",
    { rows: dataset.channels.flatMap((c) => c.accepts.map((p) => ({ ch: c.id, p }))) });
  await query("UNWIND $rows AS r MATCH (a:Agency {id: r.agency}), (p:Program {id: r.id}) MERGE (a)-[:ADMINISTERS]->(p)",
    { rows: dataset.programs.filter((p) => typeof p.agency === "string").map((p) => ({ id: p.id, agency: p.agency })) });
  const [c] = await query("MATCH (p:Program) WITH count(p) AS programs MATCH ()-[r:CONFERS]->() RETURN programs, count(r) AS confers");
  return c;
}

async function graphView() {
  const nodes = await query("MATCH (p:Program) RETURN p.id AS id, p.name AS name, p.need AS need ORDER BY id");
  const edges = await query("MATCH (a:Program)-[r:CONFERS]->(b:Program) RETURN a.id AS from, b.id AS to, r.basis AS basis ORDER BY from, to");
  const label_counts = await query("MATCH (n) WHERE n:Program OR n:Agency OR n:Document OR n:Channel UNWIND labels(n) AS l RETURN l AS label, count(*) AS n ORDER BY label");
  const rel_counts = await query("MATCH ()-[r:CONFERS|ACCEPTS|ADMINISTERS]->() RETURN type(r) AS type, count(*) AS n ORDER BY type");
  return { nodes, edges, label_counts, rel_counts, source: "neo4j-aura", transport };
}

// Content-hash-deduped trajectory row (request digest only, never household answers).
async function recordTrajectory(row) {
  const content_hash = hash(row);
  const [r] = await query("MERGE (t:Trajectory {content_hash: $h}) ON CREATE SET t += $row, t.seen = 1, t.first_ts = timestamp() " +
    "ON MATCH SET t.seen = t.seen + 1 RETURN t.seen AS seen", { h: content_hash, row });
  return { content_hash, seen: r && r.seen };
}

async function recordDeployment(row) {
  const content_hash = hash(row);
  const [r] = await query("MERGE (d:DeploymentDecision {content_hash: $h}) ON CREATE SET d += $row, d.seen = 1 ON MATCH SET d.seen = d.seen + 1 RETURN d.seen AS seen", { h: content_hash, row });
  return { content_hash, seen: r && r.seen };
}

async function health() {
  const [c] = await query("MATCH (p:Program) WITH count(p) AS programs OPTIONAL MATCH (t:Trajectory) RETURN programs, count(t) AS trajectories");
  return { configured: true, transport, database: cfg().db, ...c, bolt_error: transport === "https" ? lastError : null };
}

module.exports = { configured, query, syncGraph, graphView, recordTrajectory, recordDeployment, health, hash, state: () => ({ transport, lastError }) };
