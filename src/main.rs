use onedoor::model::Profile;
use onedoor::pipeline::{self, Ctx, Paths, RunConfig, Status};
use onedoor::selfheal::Gate;
use onedoor::{agents, gate, server, transit};
use serde_json::json;
use std::path::PathBuf;

const HELP: &str = "onedoor <command>
  build [--apply-approved]        run the agent pipeline (dry run: fixes are only proposed)
  approve <proposal_id> --by NAME record approval for one self-heal proposal
  screen --size N --income USD [--state WA] [--flags a,b]
  search <words>                  full-text search over programs
  serve [--addr 127.0.0.1:8787]   API + UI
  monitor [--ci]                  startup + validate + cases_audit checks (exit 1 on violation)
  audit [verify|tail]             trajectory ledger
  secure-demo                     hybrid ML-KEM/ML-DSA request round trip against the API handler
  release <publish-repo|devpost-submit|video-upload|deploy> [--execute]";

fn arg(args: &[String], flag: &str) -> Option<String> { args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1).cloned()) }
fn root() -> String { std::env::var("ONEDOOR_ROOT").unwrap_or_else(|_| ".".into()) }
fn approvals_path() -> PathBuf { PathBuf::from(format!("{}/runtime/approvals.json", root())) }
fn ctx() -> Ctx {
    let mut paths = Paths::repo(&root());
    if std::env::var("ONEDOOR_CASES").as_deref() == Ok("off") { paths.cases = None; }
    Ctx::open(&paths).unwrap_or_else(|e| { eprintln!("open failed: {e}"); std::process::exit(2) }) }
fn print(v: &serde_json::Value) { println!("{}", serde_json::to_string_pretty(v).unwrap()); }

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("help");
    match cmd {
        "build" | "monitor" => {
            let mut c = ctx();
            let g = if args.iter().any(|a| a == "--apply-approved") { Gate::from_file(approvals_path()) } else { Gate::dry_run() };
            let steps: Vec<&str> = if cmd == "monitor" { vec!["startup", "validate", "cases_audit"] } else { pipeline::STEPS.to_vec() };
            let rep = pipeline::run(&mut c, &g, RunConfig::default(), &steps);
            print(&serde_json::to_value(&rep).unwrap());
            if rep.status != Status::Passed { std::process::exit(1); }
        }
        "approve" => {
            let id = args.get(1).cloned().unwrap_or_default();
            let by = arg(&args, "--by").unwrap_or_default();
            if id.is_empty() || by.trim().is_empty() { eprintln!("usage: onedoor approve <proposal_id> --by <name>"); std::process::exit(2); }
            let mut g = Gate::from_file(approvals_path());
            g.approve(&id, &by, "cli").expect("write approvals");
            let mut c = ctx();
            c.log(onedoor::audit::Entry::new("approval", "human", "approve", &format!("cli/approve/{id}"), json!({"proposal_id": id, "by": by}), json!({"recorded": true}), true));
            println!("approved {id} by {by}; run `onedoor build --apply-approved`");
        }
        "screen" => {
            let mut c = ctx();
            let flags: Vec<String> = arg(&args, "--flags").map(|f| f.split(',').filter(|x| !x.is_empty()).map(String::from).collect()).unwrap_or_default();
            let body = json!({"household_size": arg(&args, "--size").and_then(|x| x.parse::<i64>().ok()).unwrap_or(1),
                "annual_income": arg(&args, "--income").and_then(|x| x.parse::<i64>().ok()).unwrap_or(0),
                "state": arg(&args, "--state").unwrap_or_else(|| "WA".into()), "flags": flags});
            let (code, v) = server::screen(&mut c, &body, "cli");
            print(&v);
            if code != 200 { std::process::exit(1); }
        }
        "search" => { let mut c = ctx(); print(&json!(agents::search(&mut c.graph, &args[1..].join(" ")).unwrap_or_default())); }
        "serve" => { let c = ctx(); server::serve(c, &arg(&args, "--addr").unwrap_or_else(|| "127.0.0.1:8787".into())).unwrap(); }
        "audit" => {
            let mut c = ctx();
            if args.get(1).map(String::as_str) == Some("dump") { print(&json!(c.audit.rows(None, 100_000).unwrap_or_default())); }
            else if args.get(1).map(String::as_str) == Some("tail") { print(&json!(c.audit.rows(None, 25).unwrap_or_default())); }
            else { let r = c.audit.verify_chain().unwrap(); print(&serde_json::to_value(&r).unwrap()); if !r.ok { std::process::exit(1); } }
        }
        "secure-demo" => {
            let mut c = ctx();
            let hello = transit::server_hello(&c.ring);
            let pinned = c.ring.verifying_key();
            let body = json!({"household_size": 3, "annual_income": 30000, "state": "WA", "flags": ["child_under_5"]});
            let (sess, req) = transit::ClientSession::seal(&hello, &pinned, &body).unwrap();
            println!("request on the wire: {} bytes of ML-KEM-768 ciphertext + {} bytes sealed body (plaintext never sent)", base64_len(&req.kem.mlkem_ct), req.body.len());
            let (code, _, resp) = server::handle(&mut c, "POST", "/api/secure/screen", &serde_json::to_string(&req).unwrap());
            let r: transit::SecureResponse = serde_json::from_value(resp).unwrap();
            let out = sess.open(&r).unwrap();
            println!("HTTP {code}; decrypted status {}; likely programs: {}", out["status"], out["body"]["likely"].as_array().map(|a| a.len()).unwrap_or(0));
        }
        "inject" => inject(&args),
        // public hybrid verifying key of the ring under ONEDOOR_ROOT, for pinning by clients
        "pubkey" => { let c = ctx(); print(&serde_json::to_value(c.ring.verifying_key()).unwrap()); }
        "secure-client" => secure_client(&args),
        "release" => {
            let action = args.get(1).cloned().unwrap_or_default();
            match gate::release(&action, args.iter().any(|a| a == "--execute"), &PathBuf::from(format!("{}/runtime/release-approvals.json", root())), &PathBuf::from(format!("{}/runtime", root()))) {
                Ok(v) => print(&v),
                Err(e) => { eprintln!("{e}"); std::process::exit(3); }
            }
        }
        _ => { println!("{HELP}"); let _ = Profile::default(); }
    }
}
fn base64_len(s: &str) -> usize { s.len() * 3 / 4 }

/// Stress-test hook: plant one deliberate failure in a SCRATCH fixture (refuses without the marker file).
fn inject(args: &[String]) {
    let r = root();
    if !std::path::Path::new(&format!("{r}/.stress-fixture")).exists() { eprintln!("refusing: {r} is not a stress fixture (.stress-fixture missing)"); std::process::exit(2); }
    let kind = args.get(1).map(String::as_str).unwrap_or("");
    let dpath = format!("{r}/data/programs.json");
    let mut d: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&dpath).unwrap()).unwrap();
    let prog = |d: &mut serde_json::Value, id: &str| -> usize { d["programs"].as_array().unwrap().iter().position(|p| p["id"] == json!(id)).unwrap() };
    let now = pipeline::now_ms();
    const CONSENT: &str = "explicit:mhmda+gdpr_art9:stress";
    match kind {
        "missing_source" => { let i = prog(&mut d, "wic"); d["programs"][i]["source"] = json!(""); }
        "bad_threshold" => { let i = prog(&mut d, "snap"); d["programs"][i]["income_pct_fpl"] = json!(9000); }
        "pii_dataset" => { let i = prog(&mut d, "lifeline"); d["programs"][i]["email"] = json!("caseworker@example.org"); }
        "dangling_edge" => { d["confers"].as_array_mut().unwrap().push(json!({"from": "snap", "to": "ghost_program", "basis": "stress", "source": "https://example.gov"})); }
        "plaintext_case" | "missing_consent" | "retention" => {
            let mut c = ctx();
            let cs = c.cases.as_mut().unwrap();
            let rec = match kind {
                "plaintext_case" => json!({"id": "stressplain", "created_ms": now, "retention_days": 30, "lawful_basis": "consent", "consent": CONSENT, "state": "WA", "annual_income": "41000"}),
                "missing_consent" => json!({"id": "stressnoconsent", "created_ms": now, "retention_days": 30, "lawful_basis": "consent", "consent": "", "state": "WA"}),
                _ => json!({"id": "stressold", "created_ms": now - 40 * 86_400_000, "retention_days": 30, "lawful_basis": "consent", "consent": CONSENT, "state": "WA"}),
            };
            cs.insert_raw(&rec).unwrap();
            println!("{}", json!({"injected": kind}));
            return;
        }
        other => { eprintln!("unknown injection {other}"); std::process::exit(2); }
    }
    std::fs::write(&dpath, serde_json::to_string_pretty(&d).unwrap()).unwrap();
    println!("{}", json!({"injected": kind}));
}

/// Remote hybrid-PQC round trip against a deployed API: verify the server hello against a pinned key,
/// seal the request with ML-KEM-768 + X25519, POST it (via curl), open the sealed response.
fn secure_client(args: &[String]) {
    let base = args.get(1).cloned().unwrap_or_else(|| { eprintln!("usage: secure-client <base-url> --pin <vk.json>"); std::process::exit(2) });
    let pin: onedoor::pqc::HybridVerifyingKey = serde_json::from_str(&std::fs::read_to_string(arg(args, "--pin").expect("--pin")).unwrap()).unwrap();
    let curl = |extra: &[&str], url: String| -> String {
        let out = std::process::Command::new("curl").args(["-s", "--max-time", "30"]).args(extra).arg(url).output().expect("curl");
        String::from_utf8_lossy(&out.stdout).to_string()
    };
    let hello: transit::ServerHello = serde_json::from_str(&curl(&[], format!("{base}/api/secure/hello"))).expect("hello");
    let body = json!({"household_size": 3, "annual_income": 30000, "state": "WA", "flags": ["child_under_5"]});
    let (sess, req) = match transit::ClientSession::seal(&hello, &pin, &body) { Ok(x) => x, Err(e) => { print(&json!({"ok": false, "error": e.to_string()})); std::process::exit(1) } };
    let resp = curl(&["-X", "POST", "-H", "content-type: application/json", "--data", &serde_json::to_string(&req).unwrap()], format!("{base}/api/secure/screen"));
    let sr: transit::SecureResponse = serde_json::from_str(&resp).expect("sealed response");
    match sess.open(&sr) {
        Ok(v) => print(&json!({"ok": true, "status": v["status"], "first_door": v["body"]["first_door"]["id"], "likely": v["body"]["likely"].as_array().map(|a| a.len()), "checker_pass": v["body"]["checker"]["pass"], "sealed_bytes": sr.body.len()})),
        Err(e) => { print(&json!({"ok": false, "error": e.to_string()})); std::process::exit(1) }
    }
}
