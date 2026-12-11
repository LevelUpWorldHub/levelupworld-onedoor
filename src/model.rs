use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Fpl { pub base: i64, pub per_additional_person: i64, pub source: String }

impl Fpl {
    /// 2026 HHS poverty guideline for the 48 contiguous states + DC.
    pub fn for_size(&self, size: i64) -> i64 { self.base + self.per_additional_person * (size.max(1) - 1) }
    /// Household income as a percent of the guideline (rounded down).
    pub fn percent(&self, income: i64, size: i64) -> i64 { (income.max(0) * 100) / self.for_size(size) }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Agency { pub id: String, pub name: String, pub level: String, #[serde(default)] pub state: Option<String>, pub url: String }

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Program {
    pub id: String, pub name: String,
    #[serde(default)] pub wa_name: Option<String>,
    pub agency: String,
    #[serde(default)] pub wa_agency: Option<String>,
    pub need: String,
    pub income_pct_fpl: Option<i64>,
    #[serde(default)] pub state_option_pct_fpl: Option<i64>,
    #[serde(default)] pub state_option_basis: Option<String>,
    #[serde(default)] pub conditions: Vec<String>,
    #[serde(default)] pub universal: bool,
    pub summary: String,
    pub source: String,
    #[serde(default)] pub documents: Vec<String>,
    /// Any field not in the schema is kept here so the Monitor can see (and block) it.
    #[serde(flatten)] pub extra: std::collections::BTreeMap<String, serde_json::Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Confers { pub from: String, pub to: String, pub basis: String, pub source: String }

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Document { pub id: String, pub name: String }

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Channel { pub id: String, pub name: String, pub url: String, #[serde(default)] pub state: Option<String>, pub accepts: Vec<String>, pub source: String }

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Dataset {
    pub dataset: String, pub as_of: String, pub scope: String, pub disclaimer: String,
    pub fpl_2026: Fpl,
    pub agencies: Vec<Agency>, pub programs: Vec<Program>, pub confers: Vec<Confers>,
    pub documents: Vec<Document>, pub channels: Vec<Channel>,
}

impl Dataset {
    pub fn load(path: &str) -> Result<Self, String> {
        let raw = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
        serde_json::from_str(&raw).map_err(|e| format!("{path}: {e}"))
    }
}

pub const KNOWN_CONDITIONS: &[&str] = &["pregnant_or_child_under_5", "child_under_5", "school_age_child", "has_children", "age_65_or_disabled"];

/// What a person tells the screener. No names, contact details or IDs are accepted.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
pub struct Profile {
    pub household_size: i64,
    pub annual_income: i64,
    #[serde(default)] pub state: Option<String>,
    #[serde(default)] pub flags: Vec<String>,
}

impl Profile {
    /// Expand flags to the condition ids they satisfy.
    pub fn conditions(&self) -> Vec<String> {
        let mut c: Vec<String> = self.flags.clone();
        let has = |f: &str| self.flags.iter().any(|x| x == f);
        if has("pregnant") || has("child_under_5") { c.push("pregnant_or_child_under_5".into()); }
        if has("child_under_5") || has("school_age_child") { c.push("has_children".into()); }
        if has("age_65_plus") || has("disability") { c.push("age_65_or_disabled".into()); }
        c.sort(); c.dedup(); c
    }
}

pub const ALLOWED_FLAGS: &[&str] = &["pregnant", "child_under_5", "school_age_child", "age_65_plus", "disability", "veteran", "has_medicare"];
