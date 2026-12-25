use std::collections::HashMap;

use crate::json;
use crate::kdb::Kdb;

#[derive(Debug, Clone)]
pub struct WaveSignal {
    pub name: String,
    pub width: u32,
}

#[derive(Debug, Clone)]
pub struct MatchedEntry {
    pub rel: String,
    pub wave_path: String,
    pub kdb_path: String,
    pub width: u32,
}

#[derive(Debug, Clone)]
pub struct KdbOnlyEntry {
    pub rel: String,
    pub kdb_path: String,
    pub width: u32,
}

#[derive(Debug, Clone)]
pub struct WaveOnlyEntry {
    pub rel: String,
    pub wave_path: String,
    pub width: u32,
}

#[derive(Debug, Clone)]
pub struct WidthMismatchEntry {
    pub rel: String,
    pub wave_path: String,
    pub wave_width: u32,
    pub kdb_path: String,
    pub kdb_width: u32,
}

#[derive(Debug, Clone)]
pub struct Mapping {
    pub wave_root: String,
    pub kdb_root: String,
    pub waveform_total: usize,
    pub kdb_total: usize,
    pub matched: usize,
    pub matched_entries: Vec<MatchedEntry>,
    pub width_mismatch: Vec<WidthMismatchEntry>,
    pub kdb_only: Vec<KdbOnlyEntry>,
    pub waveform_only: Vec<WaveOnlyEntry>,
    pub ratio_waveform: f64,
    pub ratio_kdb: f64,
    pub match_ratio: f64,
    pub min_match_ratio: f64,
    pub passed: bool,
    pub ignored: usize,
    pub ignored_waveform: usize,
    pub ignored_kdb: usize,
    pub kdb_to_wave: HashMap<String, String>,
    pub wave_to_kdb: HashMap<String, String>,
}

fn normalize_root(root: &str) -> &str {
    root.trim().trim_end_matches('.')
}

fn relative_under<'a>(path: &'a str, root: &str) -> Option<&'a str> {
    if root.is_empty() {
        return Some(path);
    }
    if path == root {
        return Some("");
    }
    path.strip_prefix(root)
        .and_then(|rest| rest.strip_prefix('.'))
}

fn is_ignored(path: &str, ignore: &[String]) -> bool {
    ignore.iter().any(|p| !p.is_empty() && path.contains(p))
}

fn strip_range_suffix(name: &str) -> &str {
    if let Some(open) = name.rfind('[') {
        if name.ends_with(']') {
            let inside = &name[open + 1..name.len() - 1];
            if inside.contains(':') {
                return &name[..open];
            }
        }
    }
    name
}

pub fn build_mapping(
    wave_signals: &[WaveSignal],
    kdb: &Kdb,
    wave_root: &str,
    kdb_root: &str,
    ignore: &[String],
    min_match_ratio: f64,
) -> Mapping {
    let wave_root = normalize_root(wave_root);
    let kdb_root = normalize_root(kdb_root);

    let mut wave_map: HashMap<String, &WaveSignal> = HashMap::new();
    let mut kdb_map: HashMap<String, &crate::kdb::SignalInfo> = HashMap::new();
    let mut ignored_waveform = 0usize;
    let mut ignored_kdb = 0usize;

    for ws in wave_signals {
        if is_ignored(&ws.name, ignore) {
            ignored_waveform += 1;
            continue;
        }
        if let Some(rel) = relative_under(&ws.name, wave_root) {
            let base_rel = strip_range_suffix(rel);
            if base_rel.is_empty() {
                continue;
            }
            wave_map.insert(base_rel.to_string(), ws);
        }
    }

    for sig in kdb.signals.iter().filter(|s| s.is_instance && s.gid != 0) {
        if is_ignored(&sig.path, ignore) {
            ignored_kdb += 1;
            continue;
        }
        if let Some(base_rel) = relative_under(&sig.path, kdb_root) {
            if base_rel.is_empty() {
                continue;
            }
            kdb_map.insert(base_rel.to_string(), sig);
        }
    }

    let mut matched = 0usize;
    let mut matched_entries = Vec::new();
    let mut width_mismatch = Vec::new();
    let mut kdb_only = Vec::new();
    let mut waveform_only = Vec::new();
    let mut kdb_to_wave = HashMap::new();
    let mut wave_to_kdb = HashMap::new();

    for (rel, ksig) in &kdb_map {
        if let Some(wsig) = wave_map.get(rel) {
            if wsig.width == ksig.width {
                matched += 1;
                matched_entries.push(MatchedEntry {
                    rel: rel.clone(),
                    wave_path: wsig.name.clone(),
                    kdb_path: ksig.path.clone(),
                    width: wsig.width,
                });
                kdb_to_wave.insert(ksig.path.clone(), wsig.name.clone());
                wave_to_kdb.insert(wsig.name.clone(), ksig.path.clone());
            } else {
                width_mismatch.push(WidthMismatchEntry {
                    rel: rel.clone(),
                    wave_path: wsig.name.clone(),
                    wave_width: wsig.width,
                    kdb_path: ksig.path.clone(),
                    kdb_width: ksig.width,
                });
            }
        } else {
            kdb_only.push(KdbOnlyEntry {
                rel: rel.clone(),
                kdb_path: ksig.path.clone(),
                width: ksig.width,
            });
        }
    }

    for (rel, wsig) in &wave_map {
        if !kdb_map.contains_key(rel) {
            waveform_only.push(WaveOnlyEntry {
                rel: rel.clone(),
                wave_path: wsig.name.clone(),
                width: wsig.width,
            });
        }
    }

    matched_entries.sort_by(|a, b| a.rel.cmp(&b.rel));
    width_mismatch.sort_by(|a, b| a.rel.cmp(&b.rel));
    kdb_only.sort_by(|a, b| a.rel.cmp(&b.rel));
    waveform_only.sort_by(|a, b| a.rel.cmp(&b.rel));

    let waveform_total = wave_map.len();
    let kdb_total = kdb_map.len();
    let ratio_waveform = if waveform_total == 0 {
        1.0
    } else {
        matched as f64 / waveform_total as f64
    };
    let ratio_kdb = if kdb_total == 0 {
        1.0
    } else {
        matched as f64 / kdb_total as f64
    };
    let max_total = waveform_total.max(kdb_total);
    let match_ratio = if max_total == 0 {
        1.0
    } else {
        matched as f64 / max_total as f64
    };
    let passed = match_ratio + 1e-12 >= min_match_ratio;

    Mapping {
        wave_root: wave_root.to_string(),
        kdb_root: kdb_root.to_string(),
        waveform_total,
        kdb_total,
        matched,
        matched_entries,
        width_mismatch,
        kdb_only,
        waveform_only,
        ratio_waveform,
        ratio_kdb,
        match_ratio,
        min_match_ratio,
        passed,
        ignored: ignored_waveform + ignored_kdb,
        ignored_waveform,
        ignored_kdb,
        kdb_to_wave,
        wave_to_kdb,
    }
}

impl Mapping {
    pub fn kdb_to_wave(&self, kdb_path: &str) -> Option<&str> {
        self.kdb_to_wave.get(kdb_path).map(|s| s.as_str())
    }

    pub fn wave_to_kdb(&self, wave_path: &str) -> Option<&str> {
        self.wave_to_kdb.get(wave_path).map(|s| s.as_str())
    }

    pub fn report_text(&self, max_unmatched: usize) -> String {
        let mut out = String::new();
        out.push_str(&format!(
            "mapping: wave_hier={:?} kdb_hier={:?}\n",
            self.wave_root, self.kdb_root
        ));
        out.push_str(&format!(
            "waveform_total={} kdb_total={} matched={} width_mismatch={} kdb_only={} waveform_only={} ignored={} (waveform={} kdb={})\n",
            self.waveform_total,
            self.kdb_total,
            self.matched,
            self.width_mismatch.len(),
            self.kdb_only.len(),
            self.waveform_only.len(),
            self.ignored,
            self.ignored_waveform,
            self.ignored_kdb
        ));
        out.push_str(&format!(
            "ratio_waveform={:.6} ratio_kdb={:.6} match_ratio={:.6} min_match_ratio={:.6} passed={}\n",
            self.ratio_waveform,
            self.ratio_kdb,
            self.match_ratio,
            self.min_match_ratio,
            self.passed
        ));

        if !self.matched_entries.is_empty() {
            out.push_str(&format!("MATCHED ({}):\n", self.matched_entries.len()));
            for e in self.matched_entries.iter().take(max_unmatched) {
                out.push_str(&format!(
                    "  {} wave={} kdb={} width={}\n",
                    e.rel, e.wave_path, e.kdb_path, e.width
                ));
            }
            if self.matched_entries.len() > max_unmatched {
                out.push_str(&format!(
                    "  ... {} more\n",
                    self.matched_entries.len() - max_unmatched
                ));
            }
        }
        if !self.width_mismatch.is_empty() {
            out.push_str(&format!(
                "WIDTH_MISMATCH ({}):\n",
                self.width_mismatch.len()
            ));
            for e in self.width_mismatch.iter().take(max_unmatched) {
                out.push_str(&format!(
                    "  {} wave={}({}) kdb={}({})\n",
                    e.rel, e.wave_path, e.wave_width, e.kdb_path, e.kdb_width
                ));
            }
            if self.width_mismatch.len() > max_unmatched {
                out.push_str(&format!(
                    "  ... {} more\n",
                    self.width_mismatch.len() - max_unmatched
                ));
            }
        }
        if !self.kdb_only.is_empty() {
            out.push_str(&format!("KDB_ONLY ({}):\n", self.kdb_only.len()));
            for e in self.kdb_only.iter().take(max_unmatched) {
                out.push_str(&format!(
                    "  {} kdb={} width={}\n",
                    e.rel, e.kdb_path, e.width
                ));
            }
            if self.kdb_only.len() > max_unmatched {
                out.push_str(&format!(
                    "  ... {} more\n",
                    self.kdb_only.len() - max_unmatched
                ));
            }
        }
        if !self.waveform_only.is_empty() {
            out.push_str(&format!("WAVEFORM_ONLY ({}):\n", self.waveform_only.len()));
            for e in self.waveform_only.iter().take(max_unmatched) {
                out.push_str(&format!(
                    "  {} wave={} width={}\n",
                    e.rel, e.wave_path, e.width
                ));
            }
            if self.waveform_only.len() > max_unmatched {
                out.push_str(&format!(
                    "  ... {} more\n",
                    self.waveform_only.len() - max_unmatched
                ));
            }
        }
        out
    }

    pub fn report_json(&self, max_unmatched: usize) -> String {
        let matched = json::array(
            self.matched_entries
                .iter()
                .take(max_unmatched)
                .map(|e| {
                    json::object(vec![
                        json::field("rel", json::string(&e.rel)),
                        json::field("wave", json::string(&e.wave_path)),
                        json::field("kdb", json::string(&e.kdb_path)),
                        json::field("width", json::u32(e.width)),
                    ])
                })
                .collect(),
        );
        let width_mismatch = json::array(
            self.width_mismatch
                .iter()
                .take(max_unmatched)
                .map(|e| {
                    json::object(vec![
                        json::field("rel", json::string(&e.rel)),
                        json::field("wave", json::string(&e.wave_path)),
                        json::field("wave_width", json::u32(e.wave_width)),
                        json::field("kdb", json::string(&e.kdb_path)),
                        json::field("kdb_width", json::u32(e.kdb_width)),
                    ])
                })
                .collect(),
        );
        let kdb_only = json::array(
            self.kdb_only
                .iter()
                .take(max_unmatched)
                .map(|e| {
                    json::object(vec![
                        json::field("rel", json::string(&e.rel)),
                        json::field("kdb", json::string(&e.kdb_path)),
                        json::field("width", json::u32(e.width)),
                    ])
                })
                .collect(),
        );
        let waveform_only = json::array(
            self.waveform_only
                .iter()
                .take(max_unmatched)
                .map(|e| {
                    json::object(vec![
                        json::field("rel", json::string(&e.rel)),
                        json::field("wave", json::string(&e.wave_path)),
                        json::field("width", json::u32(e.width)),
                    ])
                })
                .collect(),
        );
        let mut warnings = Vec::new();
        if self.ignored > 0 {
            warnings.push(format!("ignored={}", self.ignored));
        }
        if !self.kdb_only.is_empty() {
            warnings.push(format!("kdb_only={}", self.kdb_only.len()));
        }
        if !self.waveform_only.is_empty() {
            warnings.push(format!("waveform_only={}", self.waveform_only.len()));
        }
        if !self.width_mismatch.is_empty() {
            warnings.push(format!("width_mismatch={}", self.width_mismatch.len()));
        }
        let truncated = self.matched_entries.len() > max_unmatched
            || self.width_mismatch.len() > max_unmatched
            || self.kdb_only.len() > max_unmatched
            || self.waveform_only.len() > max_unmatched;
        if truncated {
            warnings.push(format!("lists truncated to max_unmatched={max_unmatched}"));
        }
        let reason = if self.passed {
            None
        } else {
            Some(format!(
                "match ratio {:.6} below min_match_ratio {:.6}",
                self.match_ratio, self.min_match_ratio
            ))
        };
        let summary = json::summary(
            "map",
            if self.passed { "success" } else { "failed" },
            self.passed,
            self.matched,
            "matched_signals",
            reason.as_deref(),
            &warnings,
            truncated,
        );
        json::object(vec![
            json::field("summary", summary),
            json::field("wave_hier", json::string(&self.wave_root)),
            json::field("kdb_hier", json::string(&self.kdb_root)),
            json::field("waveform_total", json::usize(self.waveform_total)),
            json::field("kdb_total", json::usize(self.kdb_total)),
            json::field("matched", json::usize(self.matched)),
            json::field("width_mismatch", json::usize(self.width_mismatch.len())),
            json::field("kdb_only", json::usize(self.kdb_only.len())),
            json::field("waveform_only", json::usize(self.waveform_only.len())),
            json::field("ignored", json::usize(self.ignored)),
            json::field("ignored_waveform", json::usize(self.ignored_waveform)),
            json::field("ignored_kdb", json::usize(self.ignored_kdb)),
            json::field("ratio_waveform", json::f64(self.ratio_waveform)),
            json::field("ratio_kdb", json::f64(self.ratio_kdb)),
            json::field("match_ratio", json::f64(self.match_ratio)),
            json::field("min_match_ratio", json::f64(self.min_match_ratio)),
            json::field("passed", json::bool(self.passed)),
            json::field("matched_signals", matched),
            json::field("width_mismatch_signals", width_mismatch),
            json::field("kdb_only_signals", kdb_only),
            json::field("waveform_only_signals", waveform_only),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kdb::{Header, SignalInfo};

    fn sig(gid: usize, path: &str, width: u32) -> SignalInfo {
        SignalInfo {
            gid,
            path: path.to_string(),
            local_name: path.rsplit('.').next().unwrap_or(path).to_string(),
            width,
            decl_file_id: 0,
            decl_file: String::new(),
            decl_line: 1,
            direction: 0,
            ty: 3,
            type_name: String::new(),
            is_signed: false,
            enum_literals: Vec::new(),
            module_id: 1,
            module_name: "sub".to_string(),
            definition: "work@sub".to_string(),
            is_instance: true,
            drivers: Vec::new(),
            fanout: Vec::new(),
        }
    }

    fn test_kdb(signals: Vec<SignalInfo>) -> Kdb {
        let mut signals_by_path = HashMap::new();
        for (idx, s) in signals.iter().enumerate() {
            signals_by_path.insert(s.path.clone(), idx);
        }
        Kdb {
            header: Header {
                version: "1".to_string(),
                project: "test".to_string(),
                created: "0".to_string(),
            },
            modules: Vec::new(),
            hierarchies: Vec::new(),
            signals,
            type_defs: Vec::new(),
            signals_by_path,
            signals_by_module_local: HashMap::new(),
            module_paths: Vec::new(),
        }
    }

    fn wave(name: &str, width: u32) -> WaveSignal {
        WaveSignal {
            name: name.to_string(),
            width,
        }
    }

    #[test]
    fn maps_relative_paths_and_reports_unmatched() {
        let kdb = test_kdb(vec![
            sig(1, "TOP.sub.a", 1),
            sig(2, "TOP.sub.b", 8),
            sig(3, "TOP.sub.d", 1),
        ]);
        let waves = vec![wave("sub.a", 1), wave("sub.b[7:0]", 8), wave("sub.c", 1)];
        let m = build_mapping(&waves, &kdb, "", "TOP", &[], 1.0);
        assert_eq!(m.waveform_total, 3);
        assert_eq!(m.kdb_total, 3);
        assert_eq!(m.matched, 2);
        assert_eq!(m.width_mismatch.len(), 0);
        assert_eq!(m.kdb_only.len(), 1);
        assert_eq!(m.kdb_only[0].rel, "sub.d");
        assert_eq!(m.waveform_only.len(), 1);
        assert_eq!(m.waveform_only[0].rel, "sub.c");
        assert!((m.ratio_waveform - 2.0 / 3.0).abs() < 1e-9);
        assert!((m.ratio_kdb - 2.0 / 3.0).abs() < 1e-9);
        assert!((m.match_ratio - 2.0 / 3.0).abs() < 1e-9);
        assert!(!m.passed);
        assert_eq!(m.kdb_to_wave("TOP.sub.a"), Some("sub.a"));
        assert_eq!(m.wave_to_kdb("sub.b[7:0]"), Some("TOP.sub.b"));

        let text = m.report_text(10);
        assert!(text.contains("passed=false"));
        assert!(text.contains("KDB_ONLY (1)"));
        assert!(text.contains("WAVEFORM_ONLY (1)"));
        let json = m.report_json(10);
        assert!(json.contains("\"passed\":false"));
        assert!(json.contains("\"matched\":2"));
        assert!(json.contains("\"kdb_only\":1"));
    }

    #[test]
    fn reports_width_mismatch() {
        let kdb = test_kdb(vec![sig(1, "TOP.sub.b", 4)]);
        let waves = vec![wave("sub.b[7:0]", 8)];
        let m = build_mapping(&waves, &kdb, "", "TOP", &[], 1.0);
        assert_eq!(m.matched, 0);
        assert_eq!(m.width_mismatch.len(), 1);
        assert_eq!(m.width_mismatch[0].wave_width, 8);
        assert_eq!(m.width_mismatch[0].kdb_width, 4);
        assert_eq!(m.kdb_only.len(), 0);
        assert_eq!(m.waveform_only.len(), 0);
        assert!(!m.passed);
    }

    #[test]
    fn ignore_and_threshold() {
        let kdb = test_kdb(vec![
            sig(1, "TOP.sub.a", 1),
            sig(2, "TOP.sub.b", 8),
            sig(3, "TOP.sub.d", 1),
        ]);
        let waves = vec![wave("sub.a", 1), wave("sub.b[7:0]", 8), wave("sub.c", 1)];
        let m = build_mapping(&waves, &kdb, "", "TOP", &["sub.b".to_string()], 0.5);
        assert_eq!(m.waveform_total, 2);
        assert_eq!(m.kdb_total, 2);
        assert_eq!(m.matched, 1);
        assert_eq!(m.ignored_waveform, 1);
        assert_eq!(m.ignored_kdb, 1);
        assert_eq!(m.ignored, 2);
        assert!(m.passed);
    }
}
