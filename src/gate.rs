//! Production approval gate. OneDoor never holds credentials: even an approved action only
//! writes a release plan for a person to carry out.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as J};
use std::path::Path;

pub const ACTIONS: &[&str] = &["publish-repo", "devpost-submit", "video-upload", "deploy"];

#[derive(Serialize, Deserialize, Default)]
pub struct ReleaseApprovals { pub approvals: Vec<ReleaseApproval> }
#[derive(Serialize, Deserialize, Clone)]
pub struct ReleaseApproval { pub action: String, pub approved_by: String, pub at: String }

pub fn plan(action: &str) -> Result<J, String> {
    let steps: Vec<&str> = match action {
        "publish-repo" => vec!["git push to the private backup repo", "review README, LICENSE, store/onedoor.rl, no keys/ or runtime/", "gh repo edit --visibility public --accept-visibility-change-consequences", "gh repo edit --add-topic relate --add-topic relate-neo4j-hackathon"],
        "devpost-submit" => vec!["paste docs/DEVPOST.md fields into relate.devpost.com", "add public repo URL and public video URL", "submit before Dec 11, 2026 6:00 PM PT"],
        "video-upload" => vec!["upload docs/demo video as Public or Unlisted-with-link (must be viewable without login)", "max 2 minutes per rules section 4"],
        "deploy" => vec!["no hosted deployment planned; judges run locally (cargo run -- serve)"],
        _ => return Err(format!("unknown action {action}; one of {ACTIONS:?}")),
    };
    Ok(json!({"action": action, "steps": steps}))
}

/// Dry run unless `execute`; executing needs a recorded approval naming the action.
pub fn release(action: &str, execute: bool, approvals_file: &Path, out_dir: &Path) -> Result<J, String> {
    let pl = plan(action)?;
    if !execute { return Ok(json!({"mode": "dry-run", "plan": pl, "note": "nothing was done; rerun with --execute after approval"})); }
    let ok = std::fs::read_to_string(approvals_file).ok().and_then(|r| serde_json::from_str::<ReleaseApprovals>(&r).ok())
        .map(|a| a.approvals.iter().any(|x| x.action == action && !x.approved_by.trim().is_empty())).unwrap_or(false);
    if !ok { return Err(format!("REFUSED: no approval recorded for '{action}' in {}", approvals_file.display())); }
    std::fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
    let f = out_dir.join(format!("release-plan-{action}.json"));
    std::fs::write(&f, serde_json::to_string_pretty(&pl).unwrap()).map_err(|e| e.to_string())?;
    Ok(json!({"mode": "approved", "plan_file": f.display().to_string(), "note": "plan written for a person to carry out; OneDoor holds no credentials"}))
}
