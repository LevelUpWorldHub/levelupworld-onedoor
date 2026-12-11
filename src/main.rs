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
fn ctx() -> Ctx { Ctx::open(&Paths::repo(&root())).unwrap_or_else(|e| { eprintln!("open failed: {e}"); std::process::exit(2) }) }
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
            if args.get(1).map(String::as_str) == Some("tail") { print(&json!(c.audit.rows(None, 25).unwrap_or_default())); }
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
