//! Eval data on disk (SPEC-023 §4.2).

use std::collections::HashMap;
use std::path::Path;

use flashtrans_ai_lib::lang::Lang;

pub const FLORES_CODES: [(Lang, &str); 3] = [
    (Lang::Vi, "vie_Latn"),
    (Lang::En, "eng_Latn"),
    (Lang::Ja, "jpn_Jpan"),
];

#[derive(Debug, Clone)]
pub struct ShortItem {
    pub id: String,
    pub group: String,
    pub text: HashMap<Lang, String>,
}

#[derive(Debug, Clone, Default)]
pub struct Data {
    /// FLORES-200 devtest, first 100 sentences per language.
    pub flores: HashMap<Lang, Vec<String>>,
    /// Project-written short sentences (empty while the set is a skeleton).
    pub short: Vec<ShortItem>,
}

impl Data {
    pub fn load(dir: &Path) -> Result<Data, String> {
        let mut d = Data::default();
        for (lang, code) in FLORES_CODES {
            let p = dir.join(format!("translate/flores200/{code}.devtest.100.txt"));
            let t = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
            d.flores
                .insert(lang, t.lines().map(str::to_string).collect());
        }
        let p = dir.join("translate/short/short.jsonl");
        let t = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        for (i, line) in t.lines().enumerate().filter(|(_, l)| !l.trim().is_empty()) {
            let v: serde_json::Value =
                serde_json::from_str(line).map_err(|e| format!("short.jsonl:{}: {e}", i + 1))?;
            let get = |k: &str| v[k].as_str().unwrap_or_default().to_string();
            let mut text = HashMap::new();
            for l in Lang::ALL {
                text.insert(l, get(l.code()));
            }
            d.short.push(ShortItem {
                id: get("id"),
                group: get("group"),
                text,
            });
        }
        Ok(d)
    }
}
