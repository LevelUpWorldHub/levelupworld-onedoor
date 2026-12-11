//! HTTP API + static UI (tiny_http). Every API call passes the Monitor first.
use crate::agents;
use crate::audit::Entry;
use crate::compliance;
use crate::model::Profile;
use crate::pipeline::{now_ms, Ctx};
use crate::pqc;
use crate::selfheal::diagnose;
use crate::transit::{self, SecureRequest};
use serde_json::{json, Value as J};
use std::sync::Mutex;

pub const INDEX_HTML: &str = include_str!("../web/index.html");

fn profile_digest(body: &J) -> String { pqc::sha256_hex(body.to_string().as_bytes())[..16].to_string() }

/// Screen one request: monitor -> answer agent -> checker agent -> optional encrypted case write.
pub fn screen(ctx: &mut Ctx, body: &J, channel: &str) -> (u16, J) {
    // Audit rows never hold the household's answers: only a digest and counts (data minimization).
    let digest = profile_digest(body);
    ctx.route("compliance_rules", &format!("api/{channel}/monitor"));
    if channel == "pqc" { ctx.route("transit_channel", "api/pqc/transit"); }
    ctx.route("agents_cases_logic", &format!("api/{channel}/answer"));
    if let Err(f) = compliance::check_api_request(body, &ctx.policy) {
        let prop = diagnose(&f);
        ctx.log(Entry::new("violation", "monitor", "api", &format!("api/{channel}/{}", f.point), json!({"request_digest": digest}), serde_json::to_value(&f).unwrap(), false));
        ctx.log(Entry::new("self_heal_proposal", "self_heal", "api", &format!("api/{channel}/{}", f.point), json!({"failure": f}),
            json!({"proposal_id": prop.id, "diagnosis": prop.diagnosis, "fix": prop.fix, "note": "request blocked; client may resend without the field"}), true));
        return (422, json!({"error": f.to_string(), "blocked_by": "monitor", "proposed_fix": prop}));
    }
    let prof: Profile = match serde_json::from_value(json!({
        "household_size": body["household_size"], "annual_income": body["annual_income"],
        "state": body.get("state").cloned().unwrap_or(J::Null), "flags": body.get("flags").cloned().unwrap_or(json!([]))})) {
        Ok(p) => p, Err(e) => return (400, json!({"error": e.to_string()})),
    };
    let fpl = ctx.dataset.fpl_2026.clone();
    let ans = match agents::answer(&mut ctx.graph, &fpl, &prof) { Ok(a) => a, Err(e) => return (500, json!({"error": e.to_string()})) };
    ctx.log(Entry::new("trajectory", "answer", "screen", &format!("api/{channel}/screen"), json!({"request_digest": digest}),
        json!({"likely": ans["likely"].as_array().map(|a| a.len()), "unlocked": ans["unlocked"].as_array().map(|a| a.len()), "possible": ans["possible"].as_array().map(|a| a.len())}), true));
    let verdict = match agents::check(&mut ctx.graph, &fpl, &prof, &ans) { Ok(v) => v, Err(e) => return (500, json!({"error": e.to_string()})) };
    let pass = verdict["pass"] == json!(true);
    ctx.log(Entry::new("trajectory", "checker", "screen", &format!("api/{channel}/check"), json!({"request_digest": digest}), verdict.clone(), pass));
    let mut out = ans;
    out["checker"] = verdict;
    if !pass { return (500, json!({"error": "checker rejected the answer", "detail": out["checker"]})); }
    if body["save_case"] == json!(true) {
        let ids: Vec<String> = ["likely", "unlocked", "possible"].iter().flat_map(|k| out[*k].as_array().cloned().unwrap_or_default())
            .filter_map(|c| c["id"].as_str().map(String::from)).collect();
        let consent = body["consent"].as_str().unwrap_or("").to_string();
        let max_days = ctx.policy.max_retention_days;
        let policy = ctx.policy.clone();
        let now = now_ms();
        if ctx.cases.is_none() {
            out["saved_case"] = json!({"disabled": "case storage is off in this deployment (ephemeral serverless disk); nothing was stored"});
        }
        if let Some(cs) = ctx.cases.as_mut() {
            match cs.save(&prof, &consent, &ids, now, max_days) {
                Ok(id) => {
                    // write-time enforcement on the record exactly as stored
                    let rec = cs.list().ok().and_then(|v| v.into_iter().find(|c| c["id"] == json!(id))).unwrap_or(J::Null);
                    let chk = compliance::check_case(&rec, &policy, now);
                    ctx.log(Entry::new("trajectory", "monitor", "case_write", &format!("api/{channel}/case:{id}"), json!({"case": id}),
                        json!({"compliance": chk.as_ref().map(|_| "ok".to_string()).unwrap_or_else(|f| f.to_string())}), chk.is_ok()));
                    out["saved_case"] = json!({"id": id, "encrypted_fields": policy.sensitive_fields, "retention_days": max_days});
                }
                Err(e) => out["saved_case"] = json!({"error": e}),
            }
        }
    }
    (200, out)
}

/// Route one request. Pure function over the context so tests need no sockets.
pub fn handle(ctx: &mut Ctx, method: &str, url: &str, body: &str) -> (u16, String, J) {
    let path = url.split('?').next().unwrap_or("");
    let query = url.split_once('?').map(|x| x.1).unwrap_or("");
    let html = |s: &str| (200u16, "text/html".to_string(), J::String(s.to_string()));
    let js = |code: u16, v: J| (code, "application/json".to_string(), v);
    let parsed: J = serde_json::from_str(body).unwrap_or(J::Null);
    match (method, path) {
        ("GET", "/") => html(INDEX_HTML),
        ("GET", "/api/health") => {
            let chain = ctx.audit.verify_chain().map(|c| c.ok).unwrap_or(false);
            js(200, json!({"ok": true, "brand": "LevelUpWorld OneDoor", "mode": std::env::var("ONEDOOR_MODE").unwrap_or_else(|_| "dev".into()),
                "engine": "relate 1.6.0", "graph_layer": std::env::var("ONEDOOR_GRAPH_LAYER").unwrap_or_else(|_| "embedded relate (store/onedoor.rl)".into()),
                "pqc": {"kem": "ML-KEM-768 + X25519 (HKDF-SHA256)", "sig": "ML-DSA-65 + Ed25519", "at_rest": "AES-256-GCM, DEK wrapped by hybrid KEM", "transit": "/api/secure/*"},
                "compliance": {"rules": compliance::check_rules_map(&ctx.rules_path).ok(), "monitor": "on every API call", "disclaimer": "Engineering checklist, not legal advice"},
                "audit_chain_ok": chain, "cases": if ctx.cases.is_some() { "on (encrypted)" } else { "off" }}))
        }
        ("GET", "/api/graph") => match agents::graph_view(&mut ctx.graph) { Ok(v) => js(200, v), Err(e) => js(500, json!({"error": e.to_string()})) },
        ("GET", "/api/search") => {
            let q = query.split('&').find_map(|kv| kv.strip_prefix("q=")).unwrap_or("");
            let q = q.replace('+', " ").replace("%20", " ");
            match agents::search(&mut ctx.graph, &q) { Ok(v) => js(200, json!({"q": q, "results": v})), Err(e) => js(400, json!({"error": e.to_string()})) }
        }
        ("POST", "/api/screen") => { let (c, v) = screen(ctx, &parsed, "plain"); js(c, v) }
        ("GET", "/api/secure/hello") => js(200, serde_json::to_value(transit::server_hello(&ctx.ring)).unwrap()),
        ("POST", "/api/secure/screen") => {
            let req: SecureRequest = match serde_json::from_value(parsed) { Ok(r) => r, Err(e) => return js(400, json!({"error": e.to_string()})) };
            match transit::server_open(&ctx.ring, &req) {
                Ok((inner, key)) => { let (c, v) = screen(ctx, &inner, "pqc"); js(c, serde_json::to_value(transit::server_seal(&key, &json!({"status": c, "body": v}))).unwrap()) }
                Err(e) => {
                    ctx.log(Entry::new("violation", "monitor", "api", "api/pqc/decrypt", json!({}), json!({"error": e.to_string()}), false));
                    js(400, json!({"error": e.to_string()}))
                }
            }
        }
        ("GET", "/api/audit") => {
            let rows = ctx.audit.rows(None, 40).unwrap_or_default();
            let chain = ctx.audit.verify_chain().map(|c| serde_json::to_value(c).unwrap()).unwrap_or(J::Null);
            js(200, json!({"chain": chain, "recent": rows}))
        }
        ("GET", "/api/compliance") => {
            let rules: J = std::fs::read_to_string(&ctx.rules_path).ok().and_then(|r| serde_json::from_str(&r).ok()).unwrap_or(J::Null);
            js(200, rules)
        }
        _ => js(404, json!({"error": "not found"})),
    }
}

pub fn serve(ctx: Ctx, addr: &str) -> Result<(), String> {
    let server = tiny_http::Server::http(addr).map_err(|e| e.to_string())?;
    let ctx = Mutex::new(ctx);
    eprintln!("OneDoor listening on http://{addr}");
    for mut req in server.incoming_requests() {
        let mut body = String::new();
        let _ = req.as_reader().take(1_000_000).read_to_string(&mut body);
        let method = req.method().as_str().to_string();
        let url = req.url().to_string();
        let (code, ctype, v) = { let mut c = ctx.lock().unwrap(); handle(&mut c, &method, &url, &body) };
        let text = match v { J::String(s) if ctype == "text/html" => s, other => other.to_string() };
        let resp = tiny_http::Response::from_string(text).with_status_code(code)
            .with_header(tiny_http::Header::from_bytes("Content-Type", ctype.as_bytes()).unwrap())
            .with_header(tiny_http::Header::from_bytes("Content-Security-Policy", "default-src 'self'; style-src 'self' 'unsafe-inline'; script-src 'self' 'unsafe-inline'").unwrap());
        let _ = req.respond(resp);
    }
    Ok(())
}
use std::io::Read;
