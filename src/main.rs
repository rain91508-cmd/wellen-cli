mod json;
mod kdb;
mod map;
mod mcp;
mod trace;

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};

use kdb::{driver_kind_name, type_kind_name, Kdb, SignalInfo};
use map::{build_mapping, Mapping, WaveSignal};
use trace::{
    build_path_trie, trace_all_paths, trace_path, AllPathsOptions, FlopLeaf, TraceGraph, TraceHop,
    TraceOptions, TraceResult, TrieNode,
};
use wellen::{
    viewers, Hierarchy, LoadOptions, ScopeOrVarRef, Signal, SignalRef, SignalValueRef, TimeTableIdx,
    VarRef,
};

fn usage() {
    eprintln!(
        "Usage: wellen-cli [<file>] [options]\n\
         File selection:\n\
           <file>                  FST or KDB (auto-detected by CWDK magic)\n\
           --fst <path>            FST waveform file\n\
           --kdb <path>            KDB knowledge-base file\n\
         Waveform options:\n\
           --match <substr>        Substring filter (repeatable)\n\
           --max-vars <N>          Max matched vars/signals (default: 512)\n\
           --at-time <idx>         Dump matched vars at one time index\n\
           --range <s> <e> <step>  Dump matched vars across range\n\
           --changes-only          Only print ticks where any matched var changed\n\
           --non-zero-only         Only print vars whose value is non-zero / non-X\n\
           --group-by-time         Compact one-line per tick summary\n\
           --list-scopes           Print scopes and exit\n\
         KDB options:\n\
           --signal <path>         Full signal metadata + drivers + fanout\n\
           --drivers <path>        Driver records for a signal\n\
           --fanout <path>         Signals driven by a signal\n\
           --cone <path>           Recursive driver cone for a signal\n\
           --cone-depth <N>        Max cone depth (default: 64)\n\
           --cone-max-nodes <N>    Max cone nodes (default: 4096)\n\
           --cone-comb             Stop cone expansion at sequential edges\n\
           --trace-path <from> <to> Trace data-flow path between two signals\n\
           --trace-from <path>     Trace path source signal\n\
           --trace-to <path>       Trace path target signal\n\
           --trace-stages <N>      Max flop stages (default: 1)\n\
           --trace-mode <mode>     shortest or all (default: all)\n\
           --trace-max-paths <N>   Max paths in all mode (default: 100)\n\
           --trace-max-hops <N>    Max hops in all mode (default: 64)\n\
           --trace-max-loops <N>   Max loops reported (default: 8)\n\
           --trace-max-flop-leaves <N> Max flop leaves (default: 1000)\n\
           --trace-max-edge-visits <N> Max edge visits in all mode (default: 2000000)\n\
           --trace-max-explored <N> Max nodes explored per stage (default: 4000000)\n\
           --types                 Type definitions\n\
           --modules               Module definitions/instances\n\
         Mapping options:\n\
           --map                   Print waveform/KDB mapping report\n\
           --wave-hier <path>      Waveform hierarchy root\n\
           --kdb-hier <path>       KDB hierarchy root\n\
           --min-match-ratio <f>   Minimum match ratio (default: 1.0)\n\
           --max-unmatched <N>     Max unmatched entries listed (default: 50)\n\
           --ignore <substr>       Ignore signals containing substring (repeatable)\n\
         Output:\n\
           --json                  JSON output (all queries include a standard summary envelope)\n\
           --mcp                   Run as a stdio MCP server using the supplied files as defaults"
    );
}

#[derive(Debug, Clone)]
struct Args {
    fst_path: Option<PathBuf>,
    kdb_path: Option<PathBuf>,
    patterns: Vec<String>,
    max_vars: usize,
    at_time: Option<TimeTableIdx>,
    range: Option<(TimeTableIdx, TimeTableIdx, TimeTableIdx)>,
    changes_only: bool,
    non_zero_only: bool,
    group_by_time: bool,
    list_scopes: bool,
    signal: Option<String>,
    drivers: Option<String>,
    fanout: Option<String>,
    cone: Option<String>,
    cone_depth: usize,
    cone_max_nodes: usize,
    cone_comb: bool,
    trace_from: Option<String>,
    trace_to: Option<String>,
    trace_stages: usize,
    trace_mode: String,
    trace_max_paths: usize,
    trace_max_hops: usize,
    trace_max_loops: usize,
    trace_max_flop_leaves: usize,
    trace_max_edge_visits: usize,
    trace_max_explored: usize,
    types: bool,
    modules: bool,
    map: bool,
    wave_hier: Option<String>,
    kdb_hier: Option<String>,
    min_match_ratio: f64,
    max_unmatched: usize,
    ignore: Vec<String>,
    json: bool,
    mcp: bool,
}

fn parse_args() -> Result<Args, String> {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    if raw.is_empty() {
        usage();
        std::process::exit(2);
    }
    let mut args = Args {
        fst_path: None,
        kdb_path: None,
        patterns: Vec::new(),
        max_vars: 512,
        at_time: None,
        range: None,
        changes_only: false,
        non_zero_only: false,
        group_by_time: false,
        list_scopes: false,
        signal: None,
        drivers: None,
        fanout: None,
        cone: None,
        cone_depth: 64,
        cone_max_nodes: 4096,
        cone_comb: false,
        trace_from: None,
        trace_to: None,
        trace_stages: 1,
        trace_mode: "all".to_string(),
        trace_max_paths: 100,
        trace_max_hops: 64,
        trace_max_loops: 8,
        trace_max_flop_leaves: 1000,
        trace_max_edge_visits: 2_000_000,
        trace_max_explored: 4_000_000,
        types: false,
        modules: false,
        map: false,
        wave_hier: None,
        kdb_hier: None,
        min_match_ratio: 1.0,
        max_unmatched: 50,
        ignore: Vec::new(),
        json: false,
        mcp: false,
    };
    let mut positional: Option<String> = None;
    let mut i = 0usize;
    while i < raw.len() {
        match raw[i].as_str() {
            "--help" | "-h" => {
                usage();
                std::process::exit(0);
            }
            "--fst" => {
                i += 1;
                args.fst_path = raw.get(i).map(PathBuf::from);
            }
            "--kdb" => {
                i += 1;
                args.kdb_path = raw.get(i).map(PathBuf::from);
            }
            "--match" => {
                i += 1;
                if let Some(p) = raw.get(i) {
                    args.patterns.push(p.clone());
                }
            }
            "--max-vars" => {
                i += 1;
                args.max_vars = raw.get(i).and_then(|s| s.parse().ok()).unwrap_or(512);
            }
            "--at-time" => {
                i += 1;
                args.at_time = raw.get(i).and_then(|s| s.parse::<TimeTableIdx>().ok());
            }
            "--range" => {
                if i + 3 < raw.len() {
                    let a = raw[i + 1].parse::<TimeTableIdx>().unwrap_or(0);
                    let b = raw[i + 2].parse::<TimeTableIdx>().unwrap_or(0);
                    let c = raw[i + 3].parse::<TimeTableIdx>().unwrap_or(1).max(1);
                    args.range = Some((a, b, c));
                    i += 3;
                }
            }
            "--changes-only" => args.changes_only = true,
            "--non-zero-only" => args.non_zero_only = true,
            "--group-by-time" => args.group_by_time = true,
            "--list-scopes" => args.list_scopes = true,
            "--signal" => {
                i += 1;
                args.signal = raw.get(i).cloned();
            }
            "--drivers" => {
                i += 1;
                args.drivers = raw.get(i).cloned();
            }
            "--fanout" => {
                i += 1;
                args.fanout = raw.get(i).cloned();
            }
            "--cone" | "--driver-cone" => {
                i += 1;
                args.cone = raw.get(i).cloned();
            }
            "--cone-depth" => {
                i += 1;
                if let Some(v) = raw.get(i).and_then(|s| s.parse::<usize>().ok()) {
                    args.cone_depth = v;
                }
            }
            "--cone-max-nodes" => {
                i += 1;
                if let Some(v) = raw.get(i).and_then(|s| s.parse::<usize>().ok()) {
                    args.cone_max_nodes = v;
                }
            }
            "--cone-comb" => args.cone_comb = true,
            "--trace-path" => {
                if i + 2 < raw.len() {
                    args.trace_from = Some(raw[i + 1].clone());
                    args.trace_to = Some(raw[i + 2].clone());
                    i += 2;
                } else {
                    return Err("--trace-path requires <from> and <to>".to_string());
                }
            }
            "--trace-from" => {
                i += 1;
                args.trace_from = raw.get(i).cloned();
            }
            "--trace-to" => {
                i += 1;
                args.trace_to = raw.get(i).cloned();
            }
            "--trace-stages" => {
                i += 1;
                if let Some(v) = raw.get(i).and_then(|s| s.parse::<usize>().ok()) {
                    args.trace_stages = v.max(1);
                }
            }
            "--trace-mode" => {
                i += 1;
                if let Some(v) = raw.get(i) {
                    args.trace_mode = v.clone();
                }
            }
            "--trace-max-paths" => {
                i += 1;
                if let Some(v) = raw.get(i).and_then(|s| s.parse::<usize>().ok()) {
                    args.trace_max_paths = v;
                }
            }
            "--trace-max-hops" => {
                i += 1;
                if let Some(v) = raw.get(i).and_then(|s| s.parse::<usize>().ok()) {
                    args.trace_max_hops = v;
                }
            }
            "--trace-max-loops" => {
                i += 1;
                if let Some(v) = raw.get(i).and_then(|s| s.parse::<usize>().ok()) {
                    args.trace_max_loops = v;
                }
            }
            "--trace-max-flop-leaves" => {
                i += 1;
                if let Some(v) = raw.get(i).and_then(|s| s.parse::<usize>().ok()) {
                    args.trace_max_flop_leaves = v;
                }
            }
            "--trace-max-edge-visits" => {
                i += 1;
                if let Some(v) = raw.get(i).and_then(|s| s.parse::<usize>().ok()) {
                    args.trace_max_edge_visits = v;
                }
            }
            "--trace-max-explored" => {
                i += 1;
                if let Some(v) = raw.get(i).and_then(|s| s.parse::<usize>().ok()) {
                    args.trace_max_explored = v;
                }
            }
            "--types" => args.types = true,
            "--modules" => args.modules = true,
            "--map" => args.map = true,
            "--wave-hier" => {
                i += 1;
                args.wave_hier = raw.get(i).cloned();
            }
            "--kdb-hier" => {
                i += 1;
                args.kdb_hier = raw.get(i).cloned();
            }
            "--min-match-ratio" => {
                i += 1;
                if let Some(v) = raw.get(i).and_then(|s| s.parse::<f64>().ok()) {
                    args.min_match_ratio = v;
                }
            }
            "--max-unmatched" => {
                i += 1;
                if let Some(v) = raw.get(i).and_then(|s| s.parse::<usize>().ok()) {
                    args.max_unmatched = v;
                }
            }
            "--ignore" => {
                i += 1;
                if let Some(p) = raw.get(i) {
                    args.ignore.push(p.clone());
                }
            }
            "--json" => args.json = true,
            "--mcp" => args.mcp = true,
            "--" => {
                if i + 1 < raw.len() {
                    if positional.is_some() {
                        return Err("unexpected extra positional argument".to_string());
                    }
                    positional = Some(raw[i + 1].clone());
                    i += 1;
                }
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown option: {other}"));
            }
            other => {
                if positional.is_some() {
                    return Err(format!("unexpected extra positional argument: {other}"));
                }
                positional = Some(other.to_string());
            }
        }
        i += 1;
    }

    if let Some(pos) = positional {
        let p = PathBuf::from(&pos);
        match (&args.fst_path, &args.kdb_path) {
            (None, None) => {
                if kdb::is_kdb(&p) {
                    args.kdb_path = Some(p);
                } else {
                    args.fst_path = Some(p);
                }
            }
            (None, Some(_)) => {
                if kdb::is_kdb(&p) {
                    return Err(format!(
                        "positional file {} is KDB but --kdb was also supplied",
                        p.display()
                    ));
                }
                args.fst_path = Some(p);
            }
            (Some(_), None) => {
                if kdb::is_kdb(&p) {
                    args.kdb_path = Some(p);
                } else {
                    return Err(format!(
                        "positional file {} is not KDB but --fst was also supplied",
                        p.display()
                    ));
                }
            }
            (Some(_), Some(_)) => {
                return Err("positional file supplied along with both --fst and --kdb".to_string());
            }
        }
    }

    if args.mcp {
        if args.fst_path.is_none() && args.kdb_path.is_none() {
            return Err("--mcp requires --fst and/or --kdb".to_string());
        }
        let query_options = !args.patterns.is_empty()
            || args.max_vars != 512
            || args.at_time.is_some()
            || args.range.is_some()
            || args.changes_only
            || args.non_zero_only
            || args.group_by_time
            || args.list_scopes
            || args.signal.is_some()
            || args.drivers.is_some()
            || args.fanout.is_some()
            || args.cone.is_some()
            || args.cone_depth != 64
            || args.cone_max_nodes != 4096
            || args.cone_comb
            || args.trace_from.is_some()
            || args.trace_to.is_some()
            || args.trace_stages != 1
            || args.trace_mode != "all"
            || args.trace_max_paths != 100
            || args.trace_max_hops != 64
            || args.trace_max_loops != 8
            || args.trace_max_flop_leaves != 1000
            || args.trace_max_edge_visits != 2_000_000
            || args.trace_max_explored != 4_000_000
            || args.types
            || args.modules
            || args.map;
        if query_options {
            return Err("--mcp cannot be combined with query options".to_string());
        }
    } else if args.fst_path.is_none() && args.kdb_path.is_none() {
        usage();
        return Err("no input file supplied".to_string());
    }

    if args.trace_from.is_some() != args.trace_to.is_some() {
        return Err("--trace-from and --trace-to must be supplied together".to_string());
    }
    if args.trace_mode != "shortest" && args.trace_mode != "all" {
        return Err("--trace-mode must be 'shortest' or 'all'".to_string());
    }
    let trace_active = args.trace_from.is_some() && args.trace_to.is_some();
    let kdb_specific = args.signal.is_some()
        || args.drivers.is_some()
        || args.fanout.is_some()
        || args.cone.is_some()
        || trace_active
        || args.types
        || args.modules;
    if kdb_specific && args.kdb_path.is_none() {
        return Err("KDB query option requires a KDB file".to_string());
    }
    if args.map {
        if args.fst_path.is_none() || args.kdb_path.is_none() {
            return Err("--map requires both FST and KDB files".to_string());
        }
        if args.wave_hier.is_none() || args.kdb_hier.is_none() {
            return Err("--map requires --wave-hier and --kdb-hier".to_string());
        }
        if kdb_specific || args.list_scopes || args.at_time.is_some() || args.range.is_some() {
            return Err("--map cannot be combined with query options".to_string());
        }
    }
    if trace_active && (args.at_time.is_some() || args.range.is_some()) {
        return Err("--trace-path does not support --at-time/--range".to_string());
    }
    if args.wave_hier.is_some() != args.kdb_hier.is_some() {
        return Err("--wave-hier and --kdb-hier must be supplied together".to_string());
    }
    if (args.wave_hier.is_some() || args.kdb_hier.is_some())
        && (args.fst_path.is_none() || args.kdb_path.is_none())
    {
        return Err("--wave-hier/--kdb-hier require both FST and KDB files".to_string());
    }

    Ok(args)
}

#[derive(Debug, Clone)]
struct FstVar {
    display_name: String,
    map_name: String,
    signal_ref: SignalRef,
    width: u32,
}

#[derive(Debug, Clone)]
struct UnmappedKdb {
    path: String,
    width: u32,
}

fn map_name_for_var(hier: &Hierarchy, vref: VarRef, full: &str) -> String {
    let var = &hier[vref];
    let mut name = full.replace(".[", "[");
    if let Some(index) = var.index() {
        if index.msb() != index.lsb() {
            name.push_str(&format!("[{}:{}]", index.msb(), index.lsb()));
        }
    }
    name
}

fn collect_vars(
    hier: &Hierarchy,
    prefix: String,
    item: ScopeOrVarRef,
    patterns: &[String],
    max_vars: usize,
    out: &mut Vec<FstVar>,
) {
    if out.len() >= max_vars {
        return;
    }
    match item {
        ScopeOrVarRef::Scope(sref) => {
            let sc = &hier[sref];
            let next_prefix = if prefix.is_empty() {
                sc.name(hier).to_string()
            } else {
                format!("{prefix}.{}", sc.name(hier))
            };
            for child in sc.items(hier) {
                collect_vars(hier, next_prefix.clone(), child, patterns, max_vars, out);
                if out.len() >= max_vars {
                    break;
                }
            }
        }
        ScopeOrVarRef::Var(vref) => {
            let var = &hier[vref];
            let full = if prefix.is_empty() {
                var.name(hier).to_string()
            } else {
                format!("{prefix}.{}", var.name(hier))
            };
            if !patterns.is_empty() && !patterns.iter().any(|p| full.contains(p)) {
                return;
            }
            out.push(FstVar {
                map_name: map_name_for_var(hier, vref, &full),
                display_name: full,
                signal_ref: var.signal_ref(),
                width: var.length(hier).unwrap_or(0),
            });
        }
    }
}

/// wellen `SignalSource::load_signals` sorts and deduplicates the
/// requested ids (and returns derived signals after non-derived), so
/// the returned Vec is NOT in request order and may be shorter when
/// vars alias the same signal. Never zip it positionally against the
/// requested vars: map each requested ref to its returned position
/// via `Signal::signal_ref`.
fn aligned_signal_positions(refs: &[SignalRef], signals: &[Signal]) -> Vec<usize> {
    let pos: HashMap<SignalRef, usize> = signals
        .iter()
        .enumerate()
        .map(|(i, sig)| (sig.signal_ref(), i))
        .collect();
    refs.iter()
        .map(|r| {
            *pos.get(r)
                .expect("load_signals must return every requested signal ref")
        })
        .collect()
}

fn collect_all_vars(hier: &Hierarchy) -> Vec<FstVar> {
    let mut out = Vec::new();
    for item in hier.items() {
        collect_vars(hier, String::new(), item, &[], usize::MAX, &mut out);
    }
    out
}

fn decode_signal_val(val: SignalValueRef<'_>) -> String {
    match val {
        SignalValueRef::String(s) => format!("{s:?}"),
        SignalValueRef::Real(r) => format!("{r}"),
        SignalValueRef::BitVec(bv) => {
            let s = format!("{bv:?}");
            if s.contains("states: 4-state") && s.contains("170, 170, 170, 170") {
                return "X".into();
            }
            if let Some(rest) = s.split("data: [").nth(1) {
                if let Some(inside) = rest.split(']').next() {
                    let bytes: Vec<u8> = inside
                        .split(',')
                        .filter_map(|x| x.trim().parse::<u8>().ok())
                        .collect();
                    if !bytes.is_empty() && bytes.len() <= 16 && s.contains("states: 2-state") {
                        let mut acc: u128 = 0;
                        for b in &bytes {
                            acc = (acc << 8) | (*b as u128);
                        }
                        if bytes.len() == 1 && (acc == 0 || acc == 1) {
                            return if acc != 0 { "1".into() } else { "0".into() };
                        }
                        return format!("0x{acc:x}");
                    }
                }
            }
            s
        }
        other => format!("{other:?}"),
    }
}

fn is_zero_or_x(s: &str) -> bool {
    matches!(s, "0" | "0x0" | "X") || s.starts_with("X(")
}

fn read_fst_header(path: &Path) -> Result<viewers::HeaderResult<BufReader<File>>, String> {
    match std::fs::metadata(path) {
        Ok(m) if m.is_file() => {}
        Ok(_) => {
            return Err(format!(
                "read_header {}: not a regular file",
                path.display()
            ))
        }
        Err(e) => return Err(format!("read_header {}: {e}", path.display())),
    }
    let opts = LoadOptions::default();
    viewers::read_header_from_file(path, &opts)
        .map_err(|e| format!("read_header {}: {e}", path.display()))
}

fn read_fst_body(
    body: viewers::ReadBodyContinuation<BufReader<File>>,
    hierarchy: &Hierarchy,
) -> Result<viewers::BodyResult, String> {
    viewers::read_body(body, hierarchy, None).map_err(|e| format!("read_body: {e}"))
}

fn fail(
    args: &Args,
    query: &str,
    result_unit: &str,
    reason: &str,
    fst: Option<&Path>,
    kdb: Option<&Path>,
) -> ! {
    if args.json {
        let mut fields = vec![
            json::field(
                "summary",
                json::failure_summary(query, result_unit, reason, &[], false),
            ),
            json::field("error", json::string(reason)),
        ];
        if let Some(f) = fst {
            fields.push(json::field("fst", json::string(&f.display().to_string())));
        }
        if let Some(k) = kdb {
            fields.push(json::field("kdb", json::string(&k.display().to_string())));
        }
        println!("{}", json::object(fields));
    } else {
        eprintln!("error: {reason}");
    }
    std::process::exit(1);
}

fn kdb_query_hint(args: &Args) -> (&'static str, &'static str) {
    if args.signal.is_some() {
        ("kdb.signal", "signals")
    } else if args.drivers.is_some() {
        ("kdb.drivers", "drivers")
    } else if args.fanout.is_some() {
        ("kdb.fanout", "fanout")
    } else if args.cone.is_some() {
        ("kdb.cone", "signals")
    } else if args.trace_from.is_some() && args.trace_to.is_some() {
        ("kdb.trace_path", "paths")
    } else if args.types {
        ("kdb.types", "types")
    } else if args.modules {
        ("kdb.modules", "modules")
    } else if args.list_scopes {
        ("kdb.list_scopes", "scopes")
    } else {
        ("kdb.match", "signals")
    }
}

fn fst_query_hint(args: &Args) -> (&'static str, &'static str) {
    if args.list_scopes {
        ("fst.list_scopes", "scopes")
    } else if args.at_time.is_some() && args.range.is_some() {
        ("fst.at_time+range", "items")
    } else if args.at_time.is_some() {
        ("fst.at_time", "values")
    } else if args.range.is_some() {
        ("fst.range", "ticks")
    } else {
        ("fst.match", "vars")
    }
}

fn both_query_hint(args: &Args) -> (&'static str, &'static str) {
    let kdb_specific = args.signal.is_some()
        || args.drivers.is_some()
        || args.fanout.is_some()
        || args.cone.is_some()
        || (args.trace_from.is_some() && args.trace_to.is_some())
        || args.types
        || args.modules;
    if kdb_specific {
        kdb_query_hint(args)
    } else if args.list_scopes {
        ("both.list_scopes", "scopes")
    } else if args.at_time.is_some() && args.range.is_some() {
        ("both.at_time+range", "items")
    } else if args.at_time.is_some() {
        ("both.at_time", "values")
    } else if args.range.is_some() {
        ("both.range", "ticks")
    } else {
        ("both.match", "vars")
    }
}

fn fst_scopes_array(hierarchy: &Hierarchy) -> String {
    json::array(
        hierarchy
            .scopes()
            .map(|sref| {
                let sc = &hierarchy[sref];
                json::object(vec![
                    json::field("name", json::string(sc.name(hierarchy))),
                    json::field("full_name", json::string(&sc.full_name(hierarchy))),
                ])
            })
            .collect(),
    )
}

fn fst_scopes_data_json(path: &Path, hierarchy: &Hierarchy) -> String {
    json::object(vec![
        json::field("file", json::string(&path.display().to_string())),
        json::field("scopes", fst_scopes_array(hierarchy)),
    ])
}

fn fst_scopes_json(path: &Path, hierarchy: &Hierarchy) -> String {
    let count = hierarchy.scopes().count();
    json::object(vec![
        json::field(
            "summary",
            json::success_summary("fst.list_scopes", count, "scopes", &[], false),
        ),
        json::field("file", json::string(&path.display().to_string())),
        json::field("scopes", fst_scopes_array(hierarchy)),
    ])
}

fn print_fst_scopes(path: &Path, hierarchy: &Hierarchy, as_json: bool) {
    if as_json {
        println!("{}", fst_scopes_json(path, hierarchy));
        return;
    }
    println!("file={:?} scopes={}", path, hierarchy.scopes().count());
    for sref in hierarchy.scopes() {
        let sc = &hierarchy[sref];
        println!("  SCOPE {}", sc.name(hierarchy));
    }
}

fn fst_var_json(v: &FstVar, mapping: Option<&Mapping>) -> String {
    let mut fields = vec![
        json::field("name", json::string(&v.display_name)),
        json::field("width", json::u32(v.width)),
    ];
    if let Some(m) = mapping {
        if let Some(k) = m.wave_to_kdb(&v.map_name) {
            fields.push(json::field("kdb_name", json::string(k)));
        }
    }
    json::object(fields)
}

fn unmapped_json(u: &UnmappedKdb) -> String {
    json::object(vec![
        json::field("name", json::string(&u.path)),
        json::field("width", json::u32(u.width)),
        json::field("waveform_mapping", "null".to_string()),
    ])
}

fn run_fst_query(
    fst_path: &Path,
    hierarchy: &Hierarchy,
    mut body: Option<&mut viewers::BodyResult>,
    matched: &[FstVar],
    total_matched: usize,
    unmapped_kdb: &[UnmappedKdb],
    args: &Args,
    mapping: Option<&Mapping>,
    kdb_path: Option<&Path>,
) {
    if args.at_time.is_none() && args.range.is_none() {
        if args.json {
            let query = if kdb_path.is_some() {
                "both.match"
            } else {
                "fst.match"
            };
            let truncated = total_matched > matched.len();
            let mut warnings = Vec::new();
            if truncated {
                warnings.push(format!(
                    "matched vars truncated to max_vars={}",
                    args.max_vars
                ));
            }
            if !unmapped_kdb.is_empty() {
                warnings.push(format!("unmapped_kdb={}", unmapped_kdb.len()));
            }
            let mut fields = vec![
                json::field(
                    "summary",
                    json::success_summary(query, total_matched, "vars", &warnings, truncated),
                ),
                json::field("file", json::string(&fst_path.display().to_string())),
                json::field(
                    "matched_vars",
                    json::array(matched.iter().map(|v| fst_var_json(v, mapping)).collect()),
                ),
            ];
            if let Some(kp) = kdb_path {
                fields.push(json::field("kdb", json::string(&kp.display().to_string())));
            }
            if !unmapped_kdb.is_empty() {
                fields.push(json::field(
                    "unmapped_kdb",
                    json::array(unmapped_kdb.iter().map(unmapped_json).collect()),
                ));
            }
            println!("{}", json::object(fields));
        } else {
            println!("matched_vars={}", matched.len());
            for v in matched {
                println!("  VAR {}", v.display_name);
            }
            if !unmapped_kdb.is_empty() {
                println!("unmapped_kdb={}", unmapped_kdb.len());
                for u in unmapped_kdb {
                    println!("  NO_WAVEFORM_MAPPING {}", u.path);
                }
            }
        }
        return;
    }

    let body = body
        .as_deref_mut()
        .expect("body must be loaded for time queries");
    let refs: Vec<_> = matched.iter().map(|v| v.signal_ref).collect();
    let signals = body.source.load_signals(&refs, hierarchy, true);
    let sig_pos = aligned_signal_positions(&refs, &signals);
    let tlen = body.time_table.len() as TimeTableIdx;

    let mut at_time_values: Option<Vec<String>> = None;
    let mut at_time_count = 0usize;
    if let Some(t_idx) = args.at_time {
        if args.json {
            let mut values = Vec::new();
            for (v, sig) in matched.iter().zip(sig_pos.iter().map(|&i| &signals[i])) {
                if let Some(offset) = sig.get_offset(t_idx) {
                    let val = decode_signal_val(sig.get_value_at(&offset, 0));
                    if args.non_zero_only && is_zero_or_x(&val) {
                        continue;
                    }
                    let mut fields = vec![
                        json::field("name", json::string(&v.display_name)),
                        json::field("value", json::string(&val)),
                    ];
                    if let Some(m) = mapping {
                        if let Some(k) = m.wave_to_kdb(&v.map_name) {
                            fields.push(json::field("kdb_name", json::string(k)));
                        }
                    }
                    values.push(json::object(fields));
                }
            }
            at_time_count = values.len();
            at_time_values = Some(values);
        } else {
            println!("time_table_len={tlen}");
            for (v, sig) in matched.iter().zip(sig_pos.iter().map(|&i| &signals[i])) {
                if let Some(offset) = sig.get_offset(t_idx) {
                    let val = decode_signal_val(sig.get_value_at(&offset, 0));
                    if args.non_zero_only && is_zero_or_x(&val) {
                        continue;
                    }
                    println!("  {} @t{} = {}", v.display_name, t_idx, val);
                }
            }
            for u in unmapped_kdb {
                println!("  {} @t{} = <no waveform mapping>", u.path, t_idx);
            }
        }
    }

    let mut range_ticks: Option<Vec<String>> = None;
    let mut range_tick_count = 0usize;
    let mut range_bounds: Option<(TimeTableIdx, TimeTableIdx, TimeTableIdx)> = None;
    if let Some((start, end, step)) = args.range {
        let end = end.min(tlen.saturating_sub(1));
        range_bounds = Some((start, end, step));
        if args.json {
            let mut prev: Vec<String> = vec![String::new(); matched.len()];
            let mut ticks = Vec::new();
            let mut t = start;
            while t <= end {
                let mut any_chg = false;
                let mut vals = Vec::new();
                for (idx, (v, sig)) in matched.iter().zip(sig_pos.iter().map(|&i| &signals[i])).enumerate() {
                    if let Some(offset) = sig.get_offset(t) {
                        let val = decode_signal_val(sig.get_value_at(&offset, 0));
                        if val != prev[idx] {
                            any_chg = true;
                            prev[idx] = val.clone();
                        }
                        if args.non_zero_only && is_zero_or_x(&val) {
                            continue;
                        }
                        let mut fields = vec![
                            json::field("name", json::string(&v.display_name)),
                            json::field("value", json::string(&val)),
                        ];
                        if let Some(m) = mapping {
                            if let Some(k) = m.wave_to_kdb(&v.map_name) {
                                fields.push(json::field("kdb_name", json::string(k)));
                            }
                        }
                        vals.push(json::object(fields));
                    }
                }
                if (!args.changes_only || any_chg) && (!args.non_zero_only || !vals.is_empty()) {
                    ticks.push(json::object(vec![
                        json::field("time", json::usize(t as usize)),
                        json::field("values", json::array(vals)),
                    ]));
                }
                t = t.saturating_add(step);
            }
            range_tick_count = ticks.len();
            range_ticks = Some(ticks);
        } else {
            println!("time_table_len={tlen}");
            for u in unmapped_kdb {
                println!("  NO_WAVEFORM_MAPPING {}", u.path);
            }
            let mut prev: Vec<String> = vec![String::new(); matched.len()];
            let mut t = start;
            while t <= end {
                let mut cur_vals = Vec::with_capacity(matched.len());
                let mut any_chg = false;
                for (idx, (v, sig)) in matched.iter().zip(sig_pos.iter().map(|&i| &signals[i])).enumerate() {
                    if let Some(offset) = sig.get_offset(t) {
                        let val = decode_signal_val(sig.get_value_at(&offset, 0));
                        if val != prev[idx] {
                            any_chg = true;
                            prev[idx] = val.clone();
                        }
                        cur_vals.push((v.display_name.as_str(), val));
                    }
                }
                if !args.changes_only || any_chg {
                    if args.group_by_time {
                        let parts: Vec<String> = cur_vals
                            .iter()
                            .filter(|(_, v)| !args.non_zero_only || !is_zero_or_x(v))
                            .map(|(full, v)| {
                                let short = full.split('.').last().unwrap_or(full);
                                format!("{short}={v}")
                            })
                            .collect();
                        if !parts.is_empty() {
                            println!("t={t}: {}", parts.join(" "));
                        }
                    } else {
                        for (full, val) in cur_vals {
                            if args.non_zero_only && is_zero_or_x(&val) {
                                continue;
                            }
                            println!("t={t}: {full}={val}");
                        }
                    }
                }
                t = t.saturating_add(step);
            }
        }
    }

    if args.json {
        let both = at_time_values.is_some() && range_ticks.is_some();
        let query = if both {
            if kdb_path.is_some() {
                "both.at_time+range"
            } else {
                "fst.at_time+range"
            }
        } else if at_time_values.is_some() {
            if kdb_path.is_some() {
                "both.at_time"
            } else {
                "fst.at_time"
            }
        } else if kdb_path.is_some() {
            "both.range"
        } else {
            "fst.range"
        };
        let (count, unit) = if both {
            (at_time_count + range_tick_count, "items")
        } else if at_time_values.is_some() {
            (at_time_count, "values")
        } else {
            (range_tick_count, "ticks")
        };
        let truncated = total_matched > matched.len();
        let mut warnings = Vec::new();
        if truncated {
            warnings.push(format!(
                "matched vars truncated to max_vars={}",
                args.max_vars
            ));
        }
        if !unmapped_kdb.is_empty() {
            warnings.push(format!("unmapped_kdb={}", unmapped_kdb.len()));
        }
        let mut fields = vec![
            json::field(
                "summary",
                json::success_summary(query, count, unit, &warnings, truncated),
            ),
            json::field("file", json::string(&fst_path.display().to_string())),
            json::field("time_table_len", json::usize(tlen as usize)),
        ];
        if let Some(t_idx) = args.at_time {
            fields.push(json::field("at_time", json::usize(t_idx as usize)));
        }
        if let Some(values) = at_time_values {
            fields.push(json::field("values", json::array(values)));
        }
        if let Some((start, end, step)) = range_bounds {
            fields.push(json::field(
                "range",
                json::object(vec![
                    json::field("start", json::usize(start as usize)),
                    json::field("end", json::usize(end as usize)),
                    json::field("step", json::usize(step as usize)),
                ]),
            ));
        }
        if let Some(ticks) = range_ticks {
            fields.push(json::field("ticks", json::array(ticks)));
        }
        if let Some(kp) = kdb_path {
            fields.push(json::field("kdb", json::string(&kp.display().to_string())));
        }
        if !unmapped_kdb.is_empty() {
            fields.push(json::field(
                "unmapped_kdb",
                json::array(
                    unmapped_kdb
                        .iter()
                        .map(|u| {
                            json::object(vec![
                                json::field("name", json::string(&u.path)),
                                json::field("value", "null".to_string()),
                                json::field("reason", json::string("no waveform mapping")),
                            ])
                        })
                        .collect(),
                ),
            ));
        }
        println!("{}", json::object(fields));
    }
}

fn header_json(kdb: &Kdb) -> String {
    json::object(vec![
        json::field("version", json::string(&kdb.header.version)),
        json::field("project", json::string(&kdb.header.project)),
        json::field("created", json::string(&kdb.header.created)),
    ])
}

fn scope_json(s: &kdb::ScopeInfo) -> String {
    json::object(vec![
        json::field("module_id", json::usize(s.module_id)),
        json::field("path", json::string(&s.path)),
        json::field("name", json::string(&s.name)),
        json::field("is_instance", json::bool(s.is_instance)),
        json::field("definition", json::string(&s.definition)),
        json::field("signal_count", json::usize(s.signal_count)),
        json::field("parent", json::u32(s.parent)),
    ])
}

fn kdb_scopes_text(kdb: &Kdb) -> String {
    let scopes = kdb.instance_scopes();
    let defs = kdb.definition_modules();
    let top = kdb
        .hierarchies
        .first()
        .map(|h| h.top_module_id)
        .unwrap_or(0);
    let mut out = String::new();
    out.push_str(&format!(
        "file_kdb top_module_id={} scopes={} definitions={} instance_signals={}\n",
        top,
        scopes.len(),
        defs.len(),
        kdb.instance_signal_count()
    ));
    for s in &scopes {
        out.push_str(&format!(
            "  SCOPE {} def={} signals={}\n",
            s.path, s.definition, s.signal_count
        ));
    }
    for d in &defs {
        out.push_str(&format!("  DEF {} signals={}\n", d.name, d.signal_count));
    }
    out
}

fn kdb_scopes_json(kdb: &Kdb) -> String {
    let top = kdb
        .hierarchies
        .first()
        .map(|h| h.top_module_id)
        .unwrap_or(0);
    json::object(vec![
        json::field("top_module_id", json::u32(top)),
        json::field(
            "scopes",
            json::array(kdb.instance_scopes().iter().map(scope_json).collect()),
        ),
        json::field(
            "definitions",
            json::array(kdb.definition_modules().iter().map(scope_json).collect()),
        ),
    ])
}

fn enum_literals_json(lits: &[kdb::EnumLiteral]) -> String {
    json::array(
        lits.iter()
            .map(|e| {
                json::object(vec![
                    json::field("name", json::string(&e.name)),
                    json::field("value", json::u32(e.value)),
                ])
            })
            .collect(),
    )
}

fn type_json(t: &kdb::TypeDef) -> String {
    json::object(vec![
        json::field("name", json::string(&t.name)),
        json::field("type", json::string(type_kind_name(t.ty))),
        json::field("type_code", json::u32(t.ty)),
        json::field("width", json::u32(t.width)),
        json::field("decl_line", json::u32(t.decl_line)),
        json::field("def_line", json::u32(t.def_line)),
        json::field("enum_literals", enum_literals_json(&t.enum_literals)),
    ])
}

fn kdb_types_text(kdb: &Kdb) -> String {
    let mut out = String::new();
    out.push_str(&format!("types={}\n", kdb.type_defs.len()));
    for t in &kdb.type_defs {
        out.push_str(&format!(
            "  TYPE {} kind={} width={} decl_line={} def_line={}\n",
            t.name,
            type_kind_name(t.ty),
            t.width,
            t.decl_line,
            t.def_line
        ));
        for e in &t.enum_literals {
            out.push_str(&format!("    LITERAL {}={}\n", e.name, e.value));
        }
    }
    out
}

fn kdb_types_json(kdb: &Kdb) -> String {
    json::object(vec![json::field(
        "types",
        json::array(kdb.type_defs.iter().map(type_json).collect()),
    )])
}

fn module_json(m: &kdb::Module, path: &str) -> String {
    json::object(vec![
        json::field("id", json::usize(m.id)),
        json::field("name", json::string(&m.name)),
        json::field("path", json::string(path)),
        json::field("parent", json::u32(m.parent)),
        json::field("is_instance", json::bool(m.is_instance)),
        json::field("def_module", json::u32(m.def_module)),
        json::field("def_file_id", json::u32(m.def_file_id)),
        json::field("def_file", json::string(&m.def_file)),
        json::field("def_line", json::u32(m.def_line)),
        json::field("start_id", json::u32(m.start_id)),
        json::field("signal_count", json::usize(m.signal_defs.len())),
        json::field(
            "children",
            json::array(m.children.iter().map(|c| json::u32(*c)).collect()),
        ),
    ])
}

fn kdb_modules_text(kdb: &Kdb) -> String {
    let mut out = String::new();
    out.push_str(&format!("modules={}\n", kdb.modules.len()));
    for (idx, m) in kdb.modules.iter().enumerate() {
        out.push_str(&format!(
            "  MODULE {} name={} path={} parent={} instance={} def_module={} def_file={} def_line={} start_id={} signals={} children={:?}\n",
            m.id,
            m.name,
            kdb.module_paths[idx],
            m.parent,
            m.is_instance,
            m.def_module,
            m.def_file,
            m.def_line,
            m.start_id,
            m.signal_defs.len(),
            m.children
        ));
    }
    out
}

fn kdb_modules_json(kdb: &Kdb) -> String {
    json::object(vec![json::field(
        "modules",
        json::array(
            kdb.modules
                .iter()
                .enumerate()
                .map(|(idx, m)| module_json(m, &kdb.module_paths[idx]))
                .collect(),
        ),
    )])
}

fn signal_json(
    sig: &SignalInfo,
    mapping: Option<&Mapping>,
    extra: Vec<(String, String)>,
) -> String {
    let mut fields = vec![
        json::field("gid", json::usize(sig.gid)),
        json::field("path", json::string(&sig.path)),
        json::field("width", json::u32(sig.width)),
        json::field("decl_line", json::u32(sig.decl_line)),
        json::field("direction", json::string(sig.direction_name())),
        json::field("origin", json::string(sig.origin())),
        json::field("type", json::string(&sig.type_display())),
        json::field("type_kind", json::string(type_kind_name(sig.ty))),
        json::field("is_signed", json::bool(sig.is_signed)),
        json::field("module_id", json::usize(sig.module_id)),
        json::field("module", json::string(&sig.module_name)),
        json::field("definition", json::string(&sig.definition)),
        json::field("decl_file_id", json::u32(sig.decl_file_id)),
        json::field("decl_file", json::string(&sig.decl_file)),
        json::field("is_instance", json::bool(sig.is_instance)),
        json::field("enum_literals", enum_literals_json(&sig.enum_literals)),
        json::field(
            "drivers",
            json::array(sig.drivers.iter().map(driver_json).collect()),
        ),
        json::field(
            "fanout",
            json::array(sig.fanout.iter().map(fanout_json).collect()),
        ),
    ];
    match mapping.and_then(|m| m.kdb_to_wave(&sig.path)) {
        Some(w) => fields.push(json::field("waveform_mapping", json::string(w))),
        None => fields.push(json::field("waveform_mapping", "null".to_string())),
    }
    fields.extend(extra);
    json::object(fields)
}

fn driver_json(d: &kdb::DriverRecord) -> String {
    json::object(vec![
        json::field("source_gid", json::u64(d.source_gid)),
        json::field("source", json::string(&d.source_name)),
        json::field("kind", json::string(driver_kind_name(d.kind))),
        json::field("kind_code", json::u32(d.kind)),
        json::field("edge", json::bool(d.edge)),
        json::field("file_id", json::u32(d.file_id)),
        json::field("file", json::string(&d.file_path)),
        json::field("line", json::u32(d.line)),
        json::field("line_text", json::string(&d.line_text)),
    ])
}

fn fanout_json(f: &kdb::FanoutRecord) -> String {
    json::object(vec![
        json::field("target_gid", json::usize(f.target_gid)),
        json::field("target", json::string(&f.target_name)),
        json::field("kind", json::string(driver_kind_name(f.kind))),
        json::field("kind_code", json::u32(f.kind)),
        json::field("edge", json::bool(f.edge)),
        json::field("file_id", json::u32(f.file_id)),
        json::field("file", json::string(&f.file_path)),
        json::field("line", json::u32(f.line)),
        json::field("line_text", json::string(&f.line_text)),
    ])
}

fn signal_text(sig: &SignalInfo, mapping: Option<&Mapping>) -> String {
    let mut out = String::new();
    out.push_str(&format!("SIGNAL {}\n", sig.path));
    out.push_str(&format!(
        "  gid={} width={} decl_file={} decl_line={} direction={} origin={} type={} signed={}\n",
        sig.gid,
        sig.width,
        sig.decl_file,
        sig.decl_line,
        sig.direction_name(),
        sig.origin(),
        sig.type_display(),
        sig.is_signed
    ));
    out.push_str(&format!(
        "  module={} definition={} instance={}\n",
        sig.module_name, sig.definition, sig.is_instance
    ));
    if !sig.enum_literals.is_empty() {
        let lits: Vec<String> = sig
            .enum_literals
            .iter()
            .map(|e| format!("{}={}", e.name, e.value))
            .collect();
        out.push_str(&format!("  enum_literals=[{}]\n", lits.join(", ")));
    }
    out.push_str(&format!("  drivers={}\n", sig.drivers.len()));
    for d in &sig.drivers {
        out.push_str(&format!(
            "    DRIVER <- {} kind={} edge={} file={} line={} text={}\n",
            d.source_name,
            driver_kind_name(d.kind),
            d.edge,
            d.file_path,
            d.line,
            d.line_text
        ));
    }
    out.push_str(&format!("  fanout={}\n", sig.fanout.len()));
    for f in &sig.fanout {
        out.push_str(&format!(
            "    FANOUT -> {} kind={} edge={} file={} line={} text={}\n",
            f.target_name,
            driver_kind_name(f.kind),
            f.edge,
            f.file_path,
            f.line,
            f.line_text
        ));
    }
    if let Some(m) = mapping {
        match m.kdb_to_wave(&sig.path) {
            Some(w) => out.push_str(&format!("  waveform_mapping={w}\n")),
            None => out.push_str("  waveform_mapping=none\n"),
        }
    }
    out
}

fn drivers_text(sig: &SignalInfo) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "signal={} drivers={}\n",
        sig.path,
        sig.drivers.len()
    ));
    for d in &sig.drivers {
        out.push_str(&format!(
            "  DRIVER <- {} kind={} edge={} file={} line={} text={}\n",
            d.source_name,
            driver_kind_name(d.kind),
            d.edge,
            d.file_path,
            d.line,
            d.line_text
        ));
    }
    out
}

fn fanout_text(sig: &SignalInfo) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "signal={} fanout={}\n",
        sig.path,
        sig.fanout.len()
    ));
    for f in &sig.fanout {
        out.push_str(&format!(
            "  FANOUT -> {} kind={} edge={} file={} line={} text={}\n",
            f.target_name,
            driver_kind_name(f.kind),
            f.edge,
            f.file_path,
            f.line,
            f.line_text
        ));
    }
    out
}

struct ConeValues {
    at_time: Option<TimeTableIdx>,
    at_time_values: HashMap<usize, String>,
    range: Option<(TimeTableIdx, TimeTableIdx, TimeTableIdx)>,
    range_ticks: Vec<(TimeTableIdx, Vec<(usize, String)>)>,
    range_values: HashMap<usize, Vec<(TimeTableIdx, String)>>,
    mapped_nodes: HashSet<usize>,
    time_table_len: Option<usize>,
    group_by_time: bool,
}

fn compute_cone_values(
    kdb: &Kdb,
    cone: &kdb::DriverCone,
    args: &Args,
    mapping: Option<&Mapping>,
    fst: Option<&FstContext>,
    mut body: Option<&mut viewers::BodyResult>,
) -> ConeValues {
    let mut cv = ConeValues {
        at_time: args.at_time,
        at_time_values: HashMap::new(),
        range: args.range,
        range_ticks: Vec::new(),
        range_values: HashMap::new(),
        mapped_nodes: HashSet::new(),
        time_table_len: None,
        group_by_time: args.group_by_time,
    };
    if args.at_time.is_none() && args.range.is_none() {
        return cv;
    }
    let mut mapped: Vec<(usize, usize)> = Vec::new();
    if let (Some(m), Some(f)) = (mapping, fst) {
        if let (Some(map), Some(all)) = (f.vars_by_map_name, f.all_vars) {
            for (i, node) in cone.nodes.iter().enumerate() {
                if node.is_const || node.is_unknown {
                    continue;
                }
                if let Some(sig) = kdb.signals.get(node.gid) {
                    if let Some(wave_name) = m.kdb_to_wave(&sig.path) {
                        if let Some(&idx) = map.get(wave_name) {
                            if all.get(idx).is_some() {
                                mapped.push((i, idx));
                                cv.mapped_nodes.insert(i);
                            }
                        }
                    }
                }
            }
        }
    }
    let Some(body_ref) = body.as_deref_mut() else {
        return cv;
    };
    let Some(f) = fst else {
        return cv;
    };
    let Some(all) = f.all_vars else {
        return cv;
    };
    if mapped.is_empty() {
        return cv;
    }
    let refs: Vec<_> = mapped.iter().map(|&(_, idx)| all[idx].signal_ref).collect();
    let signals = body_ref.source.load_signals(&refs, f.hierarchy, true);
    let sig_pos = aligned_signal_positions(&refs, &signals);
    let tlen = body_ref.time_table.len() as TimeTableIdx;
    cv.time_table_len = Some(tlen as usize);
    if let Some(t_idx) = args.at_time {
        for ((node_idx, _), sig) in mapped.iter().zip(sig_pos.iter().map(|&i| &signals[i])) {
            if let Some(offset) = sig.get_offset(t_idx) {
                let val = decode_signal_val(sig.get_value_at(&offset, 0));
                cv.at_time_values.insert(*node_idx, val);
            }
        }
    }
    if let Some((start, end, step)) = args.range {
        let end = end.min(tlen.saturating_sub(1));
        let mut prev: Vec<String> = vec![String::new(); mapped.len()];
        let mut t = start;
        while t <= end {
            let mut any_chg = false;
            let mut tick_vals: Vec<(usize, String)> = Vec::new();
            for (mi, ((node_idx, _), sig)) in mapped.iter().zip(sig_pos.iter().map(|&i| &signals[i])).enumerate() {
                if let Some(offset) = sig.get_offset(t) {
                    let val = decode_signal_val(sig.get_value_at(&offset, 0));
                    if val != prev[mi] {
                        any_chg = true;
                        prev[mi] = val.clone();
                    }
                    if args.non_zero_only && is_zero_or_x(&val) {
                        continue;
                    }
                    tick_vals.push((*node_idx, val));
                }
            }
            if (!args.changes_only || any_chg) && (!args.non_zero_only || !tick_vals.is_empty()) {
                for (node_idx, val) in &tick_vals {
                    cv.range_values
                        .entry(*node_idx)
                        .or_default()
                        .push((t, val.clone()));
                }
                cv.range_ticks.push((t, tick_vals));
            }
            t = t.saturating_add(step);
        }
    }
    cv
}

fn cone_text(
    kdb: &Kdb,
    cone: &kdb::DriverCone,
    mapping: Option<&Mapping>,
    values: Option<&ConeValues>,
) -> String {
    let mut out = String::new();
    let mut header = format!(
        "CONE {} signals={} edges={} max_depth={} cycles={} truncated={} cycles_truncated={} comb_only={}",
        cone.target_path,
        cone.nodes.len(),
        cone.edges.len(),
        cone.max_depth,
        cone.cycles.len(),
        cone.truncated,
        cone.cycles_truncated,
        cone.comb_only
    );
    if let Some(v) = values {
        if let Some(t) = v.at_time {
            header.push_str(&format!(" at_time={t}"));
        }
        if let Some(tlen) = v.time_table_len {
            header.push_str(&format!(" time_table_len={tlen}"));
        }
        if let Some((s, e, step)) = v.range {
            header.push_str(&format!(" range={s}..{e}/{step}"));
        }
    }
    header.push('\n');
    out.push_str(&header);
    out.push_str("SIGNALS:\n");
    let append_value = |line: &mut String, idx: usize| {
        if let Some(v) = values {
            if v.at_time.is_some() {
                if let Some(val) = v.at_time_values.get(&idx) {
                    line.push_str(&format!(" value={val}"));
                } else if v.mapped_nodes.contains(&idx) {
                    line.push_str(" value=<no value>");
                } else {
                    line.push_str(" value=<no waveform mapping>");
                }
            }
        }
    };
    for (idx, n) in cone.nodes.iter().enumerate() {
        if n.is_const {
            let mut line = format!("  [{}] CONST width=0 type=CONST", n.depth);
            append_value(&mut line, idx);
            line.push('\n');
            out.push_str(&line);
        } else if n.is_unknown {
            let mut line = format!("  [{}] {} width=0 type=UNKNOWN", n.depth, n.path);
            append_value(&mut line, idx);
            line.push('\n');
            out.push_str(&line);
        } else if let Some(sig) = kdb.signals.get(n.gid) {
            let mut line = format!(
                "  [{}] {} width={} type={} direction={} origin={}",
                n.depth,
                sig.path,
                sig.width,
                sig.type_display(),
                sig.direction_name(),
                sig.origin()
            );
            if let Some(m) = mapping {
                if let Some(w) = m.kdb_to_wave(&sig.path) {
                    line.push_str(&format!(" wave={w}"));
                }
            }
            append_value(&mut line, idx);
            line.push('\n');
            out.push_str(&line);
        } else {
            let mut line = format!("  [{}] {} width=0 type=UNKNOWN", n.depth, n.path);
            append_value(&mut line, idx);
            line.push('\n');
            out.push_str(&line);
        }
    }
    out.push_str("EDGES:\n");
    if cone.edges.is_empty() {
        out.push_str("  (none)\n");
    }
    for e in &cone.edges {
        out.push_str(&format!(
            "  {} -> {} kind={} edge={} file={} line={} text={} depth={}\n",
            e.from_path,
            e.to_path,
            driver_kind_name(e.kind),
            e.edge,
            e.file_path,
            e.line,
            e.line_text,
            e.depth
        ));
    }
    if !cone.cycles.is_empty() {
        out.push_str("CYCLES:\n");
        let path_of = |gid: usize| -> String {
            cone.nodes
                .iter()
                .find(|n| n.gid == gid)
                .map(|n| n.path.clone())
                .unwrap_or_else(|| format!("gid{gid}"))
        };
        for cyc in &cone.cycles {
            let parts: Vec<String> = cyc.iter().map(|&g| path_of(g)).collect();
            out.push_str(&format!("  {}\n", parts.join(" -> ")));
        }
    }
    if let Some(v) = values {
        if v.range.is_some() {
            out.push_str("VALUES:\n");
            if v.group_by_time {
                if v.range_ticks.is_empty() {
                    out.push_str("  (no values)\n");
                }
                for (t, vals) in &v.range_ticks {
                    let parts: Vec<String> = vals
                        .iter()
                        .map(|(node_idx, val)| {
                            let path = cone
                                .nodes
                                .get(*node_idx)
                                .map(|n| n.path.as_str())
                                .unwrap_or("?");
                            format!("{path}={val}")
                        })
                        .collect();
                    out.push_str(&format!("  t={t}: {}\n", parts.join(" ")));
                }
            } else {
                for (idx, n) in cone.nodes.iter().enumerate() {
                    if v.mapped_nodes.contains(&idx) {
                        if let Some(vals) = v.range_values.get(&idx) {
                            if !vals.is_empty() {
                                out.push_str(&format!("  {}:\n", n.path));
                                for (t, val) in vals {
                                    out.push_str(&format!("    t={t}: {val}\n"));
                                }
                            } else {
                                out.push_str(&format!("  {}: <no values>\n", n.path));
                            }
                        } else {
                            out.push_str(&format!("  {}: <no values>\n", n.path));
                        }
                    } else {
                        out.push_str(&format!("  {}: <no waveform mapping>\n", n.path));
                    }
                }
            }
        }
    }
    out
}

fn cone_node_json(
    kdb: &Kdb,
    node: &kdb::ConeNode,
    node_idx: usize,
    mapping: Option<&Mapping>,
    values: Option<&ConeValues>,
) -> String {
    let mut fields = if node.is_const {
        vec![
            json::field("gid", json::usize(0)),
            json::field("path", json::string("CONST")),
            json::field("width", json::u32(0)),
            json::field("depth", json::usize(node.depth)),
            json::field("is_const", json::bool(true)),
            json::field("is_unknown", json::bool(false)),
            json::field("type", json::string("CONST")),
            json::field("direction", json::string("const")),
            json::field("origin", json::string("const")),
        ]
    } else if node.is_unknown {
        vec![
            json::field("gid", json::usize(node.gid)),
            json::field("path", json::string(&node.path)),
            json::field("width", json::u32(0)),
            json::field("depth", json::usize(node.depth)),
            json::field("is_const", json::bool(false)),
            json::field("is_unknown", json::bool(true)),
            json::field("type", json::string("UNKNOWN")),
            json::field("direction", json::string("unknown")),
            json::field("origin", json::string("unknown")),
        ]
    } else if let Some(sig) = kdb.signals.get(node.gid) {
        let mut fields = vec![
            json::field("gid", json::usize(sig.gid)),
            json::field("path", json::string(&sig.path)),
            json::field("width", json::u32(sig.width)),
            json::field("depth", json::usize(node.depth)),
            json::field("is_const", json::bool(false)),
            json::field("is_unknown", json::bool(false)),
            json::field("type", json::string(&sig.type_display())),
            json::field("type_kind", json::string(type_kind_name(sig.ty))),
            json::field("direction", json::string(sig.direction_name())),
            json::field("origin", json::string(sig.origin())),
            json::field("module", json::string(&sig.module_name)),
            json::field("definition", json::string(&sig.definition)),
            json::field("decl_file_id", json::u32(sig.decl_file_id)),
            json::field("decl_file", json::string(&sig.decl_file)),
            json::field("decl_line", json::u32(sig.decl_line)),
            json::field("is_signed", json::bool(sig.is_signed)),
        ];
        if let Some(m) = mapping {
            match m.kdb_to_wave(&sig.path) {
                Some(w) => fields.push(json::field("waveform_mapping", json::string(w))),
                None => fields.push(json::field("waveform_mapping", "null".to_string())),
            }
        }
        fields
    } else {
        vec![
            json::field("gid", json::usize(node.gid)),
            json::field("path", json::string(&node.path)),
            json::field("width", json::u32(0)),
            json::field("depth", json::usize(node.depth)),
            json::field("is_const", json::bool(false)),
            json::field("is_unknown", json::bool(true)),
            json::field("type", json::string("UNKNOWN")),
            json::field("direction", json::string("unknown")),
            json::field("origin", json::string("unknown")),
        ]
    };
    if let Some(v) = values {
        if v.at_time.is_some() {
            if let Some(val) = v.at_time_values.get(&node_idx) {
                fields.push(json::field("value", json::string(val)));
            } else if v.mapped_nodes.contains(&node_idx) {
                fields.push(json::field("value", "null".to_string()));
                fields.push(json::field("value_reason", json::string("no value")));
            } else {
                fields.push(json::field("value", "null".to_string()));
                fields.push(json::field(
                    "value_reason",
                    json::string("no waveform mapping"),
                ));
            }
        }
        if v.range.is_some() {
            if let Some(vals) = v.range_values.get(&node_idx) {
                fields.push(json::field(
                    "values",
                    json::array(
                        vals.iter()
                            .map(|(t, val)| {
                                json::object(vec![
                                    json::field("time", json::usize(*t as usize)),
                                    json::field("value", json::string(val)),
                                ])
                            })
                            .collect(),
                    ),
                ));
            } else if v.mapped_nodes.contains(&node_idx) {
                fields.push(json::field("values", "null".to_string()));
                fields.push(json::field("values_reason", json::string("no values")));
            } else {
                fields.push(json::field("values", "null".to_string()));
                fields.push(json::field(
                    "values_reason",
                    json::string("no waveform mapping"),
                ));
            }
        }
    }
    json::object(fields)
}

fn cone_json(
    kdb: &Kdb,
    cone: &kdb::DriverCone,
    mapping: Option<&Mapping>,
    values: Option<&ConeValues>,
) -> String {
    let path_of = |gid: usize| -> String {
        cone.nodes
            .iter()
            .find(|n| n.gid == gid)
            .map(|n| n.path.clone())
            .unwrap_or_else(|| format!("gid{gid}"))
    };
    let target = cone
        .nodes
        .iter()
        .enumerate()
        .find(|(_, n)| n.gid == cone.target_gid)
        .map(|(idx, n)| cone_node_json(kdb, n, idx, mapping, values))
        .unwrap_or_else(|| "null".to_string());
    let signals = json::array(
        cone.nodes
            .iter()
            .enumerate()
            .map(|(idx, n)| cone_node_json(kdb, n, idx, mapping, values))
            .collect(),
    );
    let edges = json::array(
        cone.edges
            .iter()
            .map(|e| {
                json::object(vec![
                    json::field("from_gid", json::usize(e.from_gid)),
                    json::field("from_path", json::string(&e.from_path)),
                    json::field("to_gid", json::usize(e.to_gid)),
                    json::field("to_path", json::string(&e.to_path)),
                    json::field("kind", json::string(driver_kind_name(e.kind))),
                    json::field("kind_code", json::u32(e.kind)),
                    json::field("edge", json::bool(e.edge)),
                    json::field("file_id", json::u32(e.file_id)),
                    json::field("file", json::string(&e.file_path)),
                    json::field("line", json::u32(e.line)),
                    json::field("line_text", json::string(&e.line_text)),
                    json::field("depth", json::usize(e.depth)),
                ])
            })
            .collect(),
    );
    let cycles = json::array(
        cone.cycles
            .iter()
            .map(|cyc| {
                json::array(
                    cyc.iter()
                        .map(|&g| {
                            json::object(vec![
                                json::field("gid", json::usize(g)),
                                json::field("path", json::string(&path_of(g))),
                            ])
                        })
                        .collect(),
                )
            })
            .collect(),
    );
    let mut fields = vec![
        json::field("target", target),
        json::field("signals", signals),
        json::field("edges", edges),
        json::field("cycles", cycles),
        json::field("max_depth", json::usize(cone.max_depth)),
        json::field("truncated", json::bool(cone.truncated)),
        json::field("cycles_truncated", json::bool(cone.cycles_truncated)),
        json::field("comb_only", json::bool(cone.comb_only)),
    ];
    if let Some(v) = values {
        if let Some(t) = v.at_time {
            fields.push(json::field("at_time", json::usize(t as usize)));
        }
        if let Some(tlen) = v.time_table_len {
            fields.push(json::field("time_table_len", json::usize(tlen)));
        }
        if let Some((s, e, step)) = v.range {
            fields.push(json::field(
                "range",
                json::object(vec![
                    json::field("start", json::usize(s as usize)),
                    json::field("end", json::usize(e as usize)),
                    json::field("step", json::usize(step as usize)),
                ]),
            ));
        }
    }
    json::object(fields)
}

struct TraceOutput<'a> {
    from_gid: usize,
    to_gid: usize,
    mode: &'a str,
    max_stages: usize,
    base: &'a TraceResult,
    paths: &'a [Vec<TraceHop>],
    flop_leaves: &'a [FlopLeaf],
    trie: Option<&'a TrieNode>,
    path_count: usize,
    truncated: bool,
    explored_nodes: usize,
    saw_kind_data: bool,
}

fn trace_signal_name(kdb: &Kdb, gid: usize) -> String {
    kdb.signals
        .get(gid)
        .map(|s| s.path.clone())
        .unwrap_or_else(|| format!("gid{gid}"))
}

fn trace_kind_name(kind: u32) -> &'static str {
    match kind {
        0 => "unknown",
        1 => "comb",
        2 => "reg",
        3 => "cont_assign",
        4 => "port",
        _ => "unknown",
    }
}

fn trace_signal_brief_json(kdb: &Kdb, gid: usize) -> String {
    let Some(sig) = kdb.signals.get(gid) else {
        return json::object(vec![
            json::field("gid", json::usize(gid)),
            json::field("path", json::string(&format!("gid{gid}"))),
        ]);
    };
    json::object(vec![
        json::field("gid", json::usize(sig.gid)),
        json::field("path", json::string(&sig.path)),
        json::field("width", json::u32(sig.width)),
        json::field("type", json::string(&sig.type_display())),
        json::field("type_kind", json::string(type_kind_name(sig.ty))),
        json::field("direction", json::string(sig.direction_name())),
        json::field("origin", json::string(sig.origin())),
        json::field("module", json::string(&sig.module_name)),
        json::field("definition", json::string(&sig.definition)),
        json::field("decl_file_id", json::u32(sig.decl_file_id)),
        json::field("decl_file", json::string(&sig.decl_file)),
        json::field("decl_line", json::u32(sig.decl_line)),
        json::field("is_signed", json::bool(sig.is_signed)),
    ])
}

fn trace_hop_json(kdb: &Kdb, hop: &TraceHop) -> String {
    json::object(vec![
        json::field("gid", json::usize(hop.gid)),
        json::field("name", json::string(&trace_signal_name(kdb, hop.gid))),
        json::field("line", json::u32(hop.line)),
        json::field("kind", json::string(trace_kind_name(hop.kind))),
        json::field("kind_code", json::u32(hop.kind)),
        json::field("edge_triggered", json::bool(hop.edge_triggered)),
        json::field("stage", json::usize(hop.stage)),
        json::field("sequential", json::bool(hop.sequential)),
        json::field("file_id", json::u32(hop.file_id)),
        json::field("file", json::string(&hop.file_path)),
        json::field("line_text", json::string(&hop.line_text)),
    ])
}

fn trace_trie_json(kdb: &Kdb, node: &TrieNode) -> String {
    json::object(vec![
        json::field("gid", json::usize(node.gid)),
        json::field("name", json::string(&trace_signal_name(kdb, node.gid))),
        json::field("line", json::u32(node.line)),
        json::field("kind", json::string(trace_kind_name(node.kind))),
        json::field("kind_code", json::u32(node.kind)),
        json::field("edge_triggered", json::bool(node.edge_triggered)),
        json::field("sequential", json::bool(node.sequential)),
        json::field("stage", json::usize(node.stage)),
        json::field("file_id", json::u32(node.file_id)),
        json::field("file", json::string(&node.file_path)),
        json::field("line_text", json::string(&node.line_text)),
        json::field("through", json::usize(node.through)),
        json::field("ends_here", json::usize(node.ends_here)),
        json::field(
            "children",
            json::array(
                node.children
                    .iter()
                    .map(|c| trace_trie_json(kdb, c))
                    .collect(),
            ),
        ),
        json::field(
            "flop_leaves",
            json::array(
                node.flop_leaves
                    .iter()
                    .map(|f| {
                        json::object(vec![
                            json::field("gid", json::usize(f.gid)),
                            json::field("name", json::string(&trace_signal_name(kdb, f.gid))),
                            json::field("line", json::u32(f.line)),
                            json::field("file_id", json::u32(f.file_id)),
                            json::field("file", json::string(&f.file_path)),
                            json::field("line_text", json::string(&f.line_text)),
                        ])
                    })
                    .collect(),
            ),
        ),
    ])
}

fn trace_trie_text(kdb: &Kdb, node: &TrieNode, indent: usize, is_root: bool, out: &mut String) {
    let pad = " ".repeat(indent);
    if is_root {
        out.push_str(&format!(
            "{pad}{} through={} ends={}\n",
            trace_signal_name(kdb, node.gid),
            node.through,
            node.ends_here
        ));
    } else {
        out.push_str(&format!(
            "{pad}-> {} kind={} edge={} stage={} sequential={} through={} ends={} file={} line={} text={}\n",
            trace_signal_name(kdb, node.gid),
            trace_kind_name(node.kind),
            node.edge_triggered,
            node.stage,
            node.sequential,
            node.through,
            node.ends_here,
            node.file_path,
            node.line,
            node.line_text
        ));
    }
    for child in &node.children {
        trace_trie_text(kdb, child, indent + 2, false, out);
    }
    for flop in &node.flop_leaves {
        out.push_str(&format!(
            "{pad}  (flop) {} file={} line={} text={}\n",
            trace_signal_name(kdb, flop.gid),
            flop.file_path,
            flop.line,
            flop.line_text
        ));
    }
}

fn trace_text(kdb: &Kdb, out: &TraceOutput) -> String {
    let mut s = String::new();
    s.push_str(&format!(
        "TRACE from={} to={} mode={} max_stages={} found={} paths={} stages_crossed={} explored_nodes={} truncated={} saw_kind_data={}\n",
        trace_signal_name(kdb, out.from_gid),
        trace_signal_name(kdb, out.to_gid),
        out.mode,
        out.max_stages,
        out.base.found,
        out.path_count,
        out.base.stages_crossed,
        out.explored_nodes,
        out.truncated,
        out.saw_kind_data
    ));
    s.push_str("PATHS:\n");
    if out.paths.is_empty() {
        s.push_str("  (none)\n");
    }
    for (pi, path) in out.paths.iter().enumerate() {
        let stages = path.last().map(|h| h.stage).unwrap_or(0);
        s.push_str(&format!("  PATH {} (stages={}):\n", pi + 1, stages));
        for (hi, hop) in path.iter().enumerate() {
            if hi == 0 {
                s.push_str(&format!(
                    "    [0] {} stage={}\n",
                    trace_signal_name(kdb, hop.gid),
                    hop.stage
                ));
            } else {
                s.push_str(&format!(
                    "    [{}] <- {} kind={} edge={} stage={} sequential={} file={} line={} text={}\n",
                    hi,
                    trace_signal_name(kdb, hop.gid),
                    trace_kind_name(hop.kind),
                    hop.edge_triggered,
                    hop.stage,
                    hop.sequential,
                    hop.file_path,
                    hop.line,
                    hop.line_text
                ));
            }
        }
    }
    s.push_str("TRIE:\n");
    if let Some(trie) = out.trie {
        trace_trie_text(kdb, trie, 2, true, &mut s);
    } else {
        s.push_str("  (none)\n");
    }
    if !out.base.boundary_hits.is_empty() {
        s.push_str(&format!("BOUNDARY ({}):\n", out.base.boundary_hits.len()));
        for b in &out.base.boundary_hits {
            s.push_str(&format!(
                "  {} -> {} line={} stage={} file={} text={}\n",
                trace_signal_name(kdb, b.from_gid),
                trace_signal_name(kdb, b.gid),
                b.line,
                b.stage,
                b.file_path,
                b.line_text
            ));
        }
    }
    if !out.base.loops.is_empty() {
        s.push_str(&format!("LOOPS ({}):\n", out.base.loops.len()));
        for cyc in &out.base.loops {
            let names: Vec<String> = cyc.iter().map(|&g| trace_signal_name(kdb, g)).collect();
            s.push_str(&format!("  {}\n", names.join(" -> ")));
        }
    }
    if !out.flop_leaves.is_empty() {
        s.push_str(&format!("FLOP_LEAVES ({}):\n", out.flop_leaves.len()));
        for leaf in out.flop_leaves {
            let prefix: Vec<String> = leaf
                .prefix
                .iter()
                .map(|&g| trace_signal_name(kdb, g))
                .collect();
            s.push_str(&format!(
                "  {} -> {} line={} file={} text={}\n",
                prefix.join(" -> "),
                trace_signal_name(kdb, leaf.flop_gid),
                leaf.line,
                leaf.file_path,
                leaf.line_text
            ));
        }
    }
    s
}

fn trace_json(kdb: &Kdb, out: &TraceOutput) -> String {
    let paths = json::array(
        out.paths
            .iter()
            .map(|p| json::array(p.iter().map(|h| trace_hop_json(kdb, h)).collect()))
            .collect(),
    );
    let trie = out
        .trie
        .map(|t| trace_trie_json(kdb, t))
        .unwrap_or_else(|| "null".to_string());
    let boundary = json::array(
        out.base
            .boundary_hits
            .iter()
            .map(|b| {
                json::object(vec![
                    json::field("gid", json::usize(b.gid)),
                    json::field("name", json::string(&trace_signal_name(kdb, b.gid))),
                    json::field("from_gid", json::usize(b.from_gid)),
                    json::field(
                        "from_name",
                        json::string(&trace_signal_name(kdb, b.from_gid)),
                    ),
                    json::field("line", json::u32(b.line)),
                    json::field("stage", json::usize(b.stage)),
                    json::field("file_id", json::u32(b.file_id)),
                    json::field("file", json::string(&b.file_path)),
                    json::field("line_text", json::string(&b.line_text)),
                ])
            })
            .collect(),
    );
    let loops = json::array(
        out.base
            .loops
            .iter()
            .map(|cyc| {
                json::array(
                    cyc.iter()
                        .map(|&g| {
                            json::object(vec![
                                json::field("gid", json::usize(g)),
                                json::field("name", json::string(&trace_signal_name(kdb, g))),
                            ])
                        })
                        .collect(),
                )
            })
            .collect(),
    );
    let flop_leaves = json::array(
        out.flop_leaves
            .iter()
            .map(|leaf| {
                json::object(vec![
                    json::field(
                        "prefix",
                        json::array(
                            leaf.prefix
                                .iter()
                                .map(|&g| {
                                    json::object(vec![
                                        json::field("gid", json::usize(g)),
                                        json::field(
                                            "name",
                                            json::string(&trace_signal_name(kdb, g)),
                                        ),
                                    ])
                                })
                                .collect(),
                        ),
                    ),
                    json::field("flop_gid", json::usize(leaf.flop_gid)),
                    json::field(
                        "flop_name",
                        json::string(&trace_signal_name(kdb, leaf.flop_gid)),
                    ),
                    json::field("line", json::u32(leaf.line)),
                    json::field("file_id", json::u32(leaf.file_id)),
                    json::field("file", json::string(&leaf.file_path)),
                    json::field("line_text", json::string(&leaf.line_text)),
                ])
            })
            .collect(),
    );
    json::object(vec![
        json::field("from", trace_signal_brief_json(kdb, out.from_gid)),
        json::field("to", trace_signal_brief_json(kdb, out.to_gid)),
        json::field("mode", json::string(out.mode)),
        json::field("max_stages", json::usize(out.max_stages)),
        json::field("found", json::bool(out.base.found)),
        json::field("path_count", json::usize(out.path_count)),
        json::field("stages_crossed", json::usize(out.base.stages_crossed)),
        json::field("explored_nodes", json::usize(out.explored_nodes)),
        json::field("truncated", json::bool(out.truncated)),
        json::field("saw_kind_data", json::bool(out.saw_kind_data)),
        json::field("paths", paths),
        json::field("trie", trie),
        json::field("boundary", boundary),
        json::field("loops", loops),
        json::field("flop_leaves", flop_leaves),
    ])
}

fn resolve_kdb_signal<'a>(
    kdb: &'a Kdb,
    mapping: Option<&Mapping>,
    fst: Option<&FstContext>,
    path: &str,
) -> Option<&'a SignalInfo> {
    if let Some(sig) = kdb.find_signal(path) {
        return Some(sig);
    }
    if let (Some(m), Some(f)) = (mapping, fst) {
        if let Some(kp) = m.wave_to_kdb(path) {
            if let Some(sig) = kdb.find_signal(kp) {
                return Some(sig);
            }
        }
        if let Some(map) = f.vars_by_map_name {
            if let Some(&idx) = map.get(path) {
                if let Some(v) = f.all_vars.and_then(|all| all.get(idx)) {
                    if let Some(kp) = m.wave_to_kdb(&v.map_name) {
                        if let Some(sig) = kdb.find_signal(kp) {
                            return Some(sig);
                        }
                    }
                }
            }
        }
        if let Some(all) = f.all_vars {
            if let Some(v) = all.iter().find(|v| v.display_name == path) {
                if let Some(kp) = m.wave_to_kdb(&v.map_name) {
                    if let Some(sig) = kdb.find_signal(kp) {
                        return Some(sig);
                    }
                }
            }
        }
    }
    None
}

struct FstContext<'a> {
    hierarchy: &'a Hierarchy,
    vars_by_map_name: Option<&'a HashMap<String, usize>>,
    all_vars: Option<&'a [FstVar]>,
}

fn query_fst_single(
    body: &mut viewers::BodyResult,
    hierarchy: &Hierarchy,
    var: &FstVar,
    args: &Args,
) -> (String, String) {
    let refs = [var.signal_ref];
    let signals = body.source.load_signals(&refs, hierarchy, true);
    let sig = &signals[0];
    let tlen = body.time_table.len() as TimeTableIdx;
    let mut text = String::new();
    let mut fields = vec![json::field("time_table_len", json::usize(tlen as usize))];
    let mut has_time = false;
    if let Some(t_idx) = args.at_time {
        has_time = true;
        let val = sig
            .get_offset(t_idx)
            .map(|offset| decode_signal_val(sig.get_value_at(&offset, 0)))
            .unwrap_or_else(|| "<no value>".to_string());
        let mut values = Vec::new();
        if !(args.non_zero_only && is_zero_or_x(&val)) {
            text.push_str(&format!("  {} @t{} = {}\n", var.display_name, t_idx, val));
            values.push(json::object(vec![
                json::field("name", json::string(&var.display_name)),
                json::field("value", json::string(&val)),
            ]));
        }
        fields.push(json::field("at_time", json::usize(t_idx as usize)));
        fields.push(json::field("values", json::array(values)));
    }
    if let Some((start, end, step)) = args.range {
        has_time = true;
        let end = end.min(tlen.saturating_sub(1));
        let mut ticks = Vec::new();
        let mut prev = String::new();
        let mut t = start;
        while t <= end {
            if let Some(offset) = sig.get_offset(t) {
                let val = decode_signal_val(sig.get_value_at(&offset, 0));
                let changed = val != prev;
                prev = val.clone();
                if !args.changes_only || changed {
                    if !(args.non_zero_only && is_zero_or_x(&val)) {
                        text.push_str(&format!("t={t}: {}={val}\n", var.display_name));
                        ticks.push(json::object(vec![
                            json::field("time", json::usize(t as usize)),
                            json::field("value", json::string(&val)),
                        ]));
                    }
                }
            }
            t = t.saturating_add(step);
        }
        fields.push(json::field(
            "range",
            json::object(vec![
                json::field("start", json::usize(start as usize)),
                json::field("end", json::usize(end as usize)),
                json::field("step", json::usize(step as usize)),
            ]),
        ));
        fields.push(json::field("ticks", json::array(ticks)));
    }
    if !has_time {
        return (text, "null".to_string());
    }
    (text, json::object(fields))
}

struct SectionSummary {
    query: &'static str,
    count: usize,
    unit: &'static str,
    truncated: bool,
    warnings: Vec<String>,
}

fn handle_kdb_queries(
    kdb: &Kdb,
    kdb_path: &Path,
    args: &Args,
    mapping: Option<&Mapping>,
    fst: Option<&FstContext>,
    mut body: Option<&mut viewers::BodyResult>,
) -> Result<(), String> {
    let trace_active = args.trace_from.is_some() && args.trace_to.is_some();
    let kdb_specific = args.signal.is_some()
        || args.drivers.is_some()
        || args.fanout.is_some()
        || args.cone.is_some()
        || trace_active
        || args.types
        || args.modules;
    let default_listing = !args.list_scopes && !kdb_specific;
    let mut text = String::new();
    let mut json_fields = vec![
        json::field("file", json::string(&kdb_path.display().to_string())),
        json::field("header", header_json(kdb)),
    ];
    let mut sections: Vec<SectionSummary> = Vec::new();

    if args.list_scopes {
        text.push_str(&kdb_scopes_text(kdb));
        json_fields.push(json::field("scopes", kdb_scopes_json(kdb)));
        sections.push(SectionSummary {
            query: "kdb.list_scopes",
            count: kdb.instance_scopes().len(),
            unit: "scopes",
            truncated: false,
            warnings: Vec::new(),
        });
    }
    if args.types {
        text.push_str(&kdb_types_text(kdb));
        json_fields.push(json::field("types", kdb_types_json(kdb)));
        sections.push(SectionSummary {
            query: "kdb.types",
            count: kdb.type_defs.len(),
            unit: "types",
            truncated: false,
            warnings: Vec::new(),
        });
    }
    if args.modules {
        text.push_str(&kdb_modules_text(kdb));
        json_fields.push(json::field("modules", kdb_modules_json(kdb)));
        sections.push(SectionSummary {
            query: "kdb.modules",
            count: kdb.modules.len(),
            unit: "modules",
            truncated: false,
            warnings: Vec::new(),
        });
    }

    if let Some(path) = &args.signal {
        let sig_ref = resolve_kdb_signal(kdb, mapping, fst, path)
            .ok_or_else(|| format!("KDB signal not found: {path}"))?;
        let sig = kdb
            .signal_with_effective(sig_ref.gid)
            .unwrap_or_else(|| sig_ref.clone());
        text.push_str(&signal_text(&sig, mapping));
        let mut extra = Vec::new();
        let mut warnings = Vec::new();
        if args.at_time.is_some() || args.range.is_some() {
            let mut waveform_values_json = "null".to_string();
            let mut got_values = false;
            let mapped = mapping.and_then(|m| m.kdb_to_wave(&sig.path));
            if let (Some(wave_name), Some(f), Some(body_ref)) = (mapped, fst, body.as_deref_mut()) {
                if let (Some(map), Some(all)) = (f.vars_by_map_name, f.all_vars) {
                    if let Some(&idx) = map.get(wave_name) {
                        if let Some(var) = all.get(idx) {
                            let (val_text, val_json) =
                                query_fst_single(body_ref, f.hierarchy, var, args);
                            text.push_str(&val_text);
                            waveform_values_json = val_json;
                            got_values = true;
                        }
                    }
                }
            }
            if !got_values {
                text.push_str("  no waveform mapping\n");
                warnings.push("no waveform mapping".to_string());
            }
            extra.push(json::field("waveform_values", waveform_values_json));
        }
        let sig_json = signal_json(&sig, mapping, extra);
        json_fields.push(json::field("signal", sig_json));
        sections.push(SectionSummary {
            query: "kdb.signal",
            count: 1,
            unit: "signals",
            truncated: false,
            warnings,
        });
    }

    if let Some(path) = &args.drivers {
        let sig_ref = resolve_kdb_signal(kdb, mapping, fst, path)
            .ok_or_else(|| format!("KDB signal not found: {path}"))?;
        let sig = kdb
            .signal_with_effective_drivers(sig_ref.gid)
            .unwrap_or_else(|| sig_ref.clone());
        text.push_str(&drivers_text(&sig));
        json_fields.push(json::field(
            "drivers",
            json::object(vec![
                json::field("signal", json::string(&sig.path)),
                json::field(
                    "drivers",
                    json::array(sig.drivers.iter().map(driver_json).collect()),
                ),
            ]),
        ));
        sections.push(SectionSummary {
            query: "kdb.drivers",
            count: sig.drivers.len(),
            unit: "drivers",
            truncated: false,
            warnings: Vec::new(),
        });
    }

    if let Some(path) = &args.fanout {
        let sig_ref = resolve_kdb_signal(kdb, mapping, fst, path)
            .ok_or_else(|| format!("KDB signal not found: {path}"))?;
        let sig = kdb
            .signal_with_effective_fanout(sig_ref.gid)
            .unwrap_or_else(|| sig_ref.clone());
        text.push_str(&fanout_text(&sig));
        json_fields.push(json::field(
            "fanout",
            json::object(vec![
                json::field("signal", json::string(&sig.path)),
                json::field(
                    "fanout",
                    json::array(sig.fanout.iter().map(fanout_json).collect()),
                ),
            ]),
        ));
        sections.push(SectionSummary {
            query: "kdb.fanout",
            count: sig.fanout.len(),
            unit: "fanout",
            truncated: false,
            warnings: Vec::new(),
        });
    }

    if let Some(path) = &args.cone {
        let sig_ref = resolve_kdb_signal(kdb, mapping, fst, path)
            .ok_or_else(|| format!("KDB signal not found: {path}"))?;
        let cone = kdb
            .driver_cone(
                sig_ref.gid,
                args.cone_depth,
                args.cone_max_nodes,
                16,
                args.cone_comb,
            )
            .ok_or_else(|| format!("KDB signal not found: {path}"))?;
        let cone_values = compute_cone_values(kdb, &cone, args, mapping, fst, body.as_deref_mut());
        text.push_str(&cone_text(kdb, &cone, mapping, Some(&cone_values)));
        json_fields.push(json::field(
            "cone",
            cone_json(kdb, &cone, mapping, Some(&cone_values)),
        ));
        let mut warnings = Vec::new();
        if cone.truncated {
            warnings.push("cone truncated".to_string());
        }
        if cone.cycles_truncated {
            warnings.push("cycles truncated".to_string());
        }
        if args.at_time.is_some() || args.range.is_some() {
            let unmapped = cone
                .nodes
                .iter()
                .enumerate()
                .filter(|(i, n)| {
                    !n.is_const && !n.is_unknown && !cone_values.mapped_nodes.contains(i)
                })
                .count();
            if unmapped > 0 {
                warnings.push(format!("unmapped_cone_signals={unmapped}"));
            }
        }
        sections.push(SectionSummary {
            query: "kdb.cone",
            count: cone.nodes.len(),
            unit: "signals",
            truncated: cone.truncated || cone.cycles_truncated,
            warnings,
        });
    }

    if let (Some(from), Some(to)) = (&args.trace_from, &args.trace_to) {
        let from_sig = resolve_kdb_signal(kdb, mapping, fst, from)
            .ok_or_else(|| format!("KDB signal not found: {from}"))?;
        let to_sig = resolve_kdb_signal(kdb, mapping, fst, to)
            .ok_or_else(|| format!("KDB signal not found: {to}"))?;
        let graph = TraceGraph::from_kdb(kdb);
        let base = trace_path(
            &graph,
            from_sig.gid,
            to_sig.gid,
            TraceOptions {
                max_stages: args.trace_stages,
                max_loops: args.trace_max_loops,
                max_explored_per_stage: args.trace_max_explored,
            },
        );
        let (paths, flop_leaves, path_count, truncated, explored_nodes, saw_kind_data) =
            if args.trace_mode == "all" {
                let all = trace_all_paths(
                    &graph,
                    from_sig.gid,
                    to_sig.gid,
                    AllPathsOptions {
                        max_stages: args.trace_stages,
                        max_paths: args.trace_max_paths,
                        max_hops: args.trace_max_hops,
                        max_edge_visits: args.trace_max_edge_visits,
                        max_flop_leaves: args.trace_max_flop_leaves,
                    },
                );
                let path_count = all.paths.len();
                let truncated = base.truncated || all.truncated;
                let explored_nodes = all.explored_nodes;
                let saw_kind_data = base.saw_kind_data || all.saw_kind_data;
                (
                    all.paths,
                    all.flop_leaves,
                    path_count,
                    truncated,
                    explored_nodes,
                    saw_kind_data,
                )
            } else {
                let paths = if base.found {
                    vec![base.path.clone()]
                } else {
                    Vec::new()
                };
                let path_count = paths.len();
                (
                    paths,
                    Vec::new(),
                    path_count,
                    base.truncated,
                    base.explored_nodes,
                    base.saw_kind_data,
                )
            };
        let trie = build_path_trie(&paths, &flop_leaves);
        let out = TraceOutput {
            from_gid: from_sig.gid,
            to_gid: to_sig.gid,
            mode: &args.trace_mode,
            max_stages: args.trace_stages,
            base: &base,
            paths: &paths,
            flop_leaves: &flop_leaves,
            trie: trie.as_ref(),
            path_count,
            truncated,
            explored_nodes,
            saw_kind_data,
        };
        text.push_str(&trace_text(kdb, &out));
        json_fields.push(json::field("trace", trace_json(kdb, &out)));
        let mut warnings = Vec::new();
        if !base.found {
            warnings.push("no path found".to_string());
        }
        if truncated {
            warnings.push("trace truncated by caps".to_string());
        }
        sections.push(SectionSummary {
            query: "kdb.trace_path",
            count: path_count,
            unit: "paths",
            truncated,
            warnings,
        });
    }

    if default_listing {
        let all_matches = kdb.match_signals(&args.patterns);
        let total = all_matches.len();
        let listed: Vec<&SignalInfo> = all_matches.into_iter().take(args.max_vars).collect();
        text.push_str(&format!("matched_signals={}\n", listed.len()));
        for sig in &listed {
            text.push_str(&format!(
                "  VAR {} width={} direction={} origin={} type={} signed={} gid={}\n",
                sig.path,
                sig.width,
                sig.direction_name(),
                sig.origin(),
                sig.type_display(),
                sig.is_signed,
                sig.gid
            ));
        }
        if total > listed.len() {
            text.push_str(&format!("  ... {} more\n", total - listed.len()));
        }
        if args.at_time.is_some() || args.range.is_some() {
            for sig in &listed {
                text.push_str(&format!("  {} = <no waveform mapping>\n", sig.path));
            }
        }
        json_fields.push(json::field("matched_total", json::usize(total)));
        json_fields.push(json::field(
            "matched_signals",
            json::array(
                listed
                    .iter()
                    .map(|sig| {
                        let mut fields = vec![
                            json::field("gid", json::usize(sig.gid)),
                            json::field("path", json::string(&sig.path)),
                            json::field("width", json::u32(sig.width)),
                            json::field("direction", json::string(sig.direction_name())),
                            json::field("origin", json::string(sig.origin())),
                            json::field("type", json::string(&sig.type_display())),
                            json::field("is_signed", json::bool(sig.is_signed)),
                        ];
                        if args.at_time.is_some() || args.range.is_some() {
                            fields.push(json::field("waveform_mapping", "null".to_string()));
                        }
                        json::object(fields)
                    })
                    .collect(),
            ),
        ));
        let mut warnings = Vec::new();
        if total > listed.len() {
            warnings.push(format!(
                "matched signals truncated to max_vars={}",
                args.max_vars
            ));
        }
        if args.at_time.is_some() || args.range.is_some() {
            warnings.push("no waveform mapping".to_string());
        }
        sections.push(SectionSummary {
            query: "kdb.match",
            count: total,
            unit: "signals",
            truncated: total > listed.len(),
            warnings,
        });
    }

    let summary = if sections.len() == 1 {
        let s = &sections[0];
        json::success_summary(s.query, s.count, s.unit, &s.warnings, s.truncated)
    } else if sections.len() > 1 {
        let query = sections
            .iter()
            .map(|s| s.query)
            .collect::<Vec<_>>()
            .join("+");
        let count = sections.iter().map(|s| s.count).sum();
        let truncated = sections.iter().any(|s| s.truncated);
        let mut warnings = Vec::new();
        for s in &sections {
            warnings.extend(s.warnings.iter().cloned());
        }
        json::success_summary(&query, count, "items", &warnings, truncated)
    } else {
        json::success_summary("kdb.query", 0, "items", &[], false)
    };
    json_fields.insert(0, json::field("summary", summary));

    if args.json {
        println!("{}", json::object(json_fields));
    } else {
        print!("{text}");
    }
    Ok(())
}

fn main() {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            if std::env::args().any(|a| a == "--json") {
                let fields = vec![
                    json::field(
                        "summary",
                        json::failure_summary("cli", "items", &e, &[], false),
                    ),
                    json::field("error", json::string(&e)),
                ];
                println!("{}", json::object(fields));
            } else {
                eprintln!("error: {e}");
            }
            std::process::exit(2);
        }
    };

    if args.mcp {
        if let Err(e) = mcp::serve(&args) {
            eprintln!("mcp error: {e}");
            std::process::exit(1);
        }
        return;
    }

    match (&args.fst_path, &args.kdb_path) {
        (Some(fst_path), None) => {
            let header = match read_fst_header(fst_path) {
                Ok(h) => h,
                Err(e) => {
                    let (q, u) = fst_query_hint(&args);
                    fail(&args, q, u, &e, Some(fst_path), None);
                }
            };
            let hierarchy = header.hierarchy;
            let body_cont = header.body;
            if args.list_scopes {
                print_fst_scopes(fst_path, &hierarchy, args.json);
                return;
            }
            let mut all_matched = Vec::new();
            for item in hierarchy.items() {
                collect_vars(
                    &hierarchy,
                    String::new(),
                    item,
                    &args.patterns,
                    usize::MAX,
                    &mut all_matched,
                );
            }
            let total_matched = all_matched.len();
            let matched: Vec<FstVar> = all_matched.into_iter().take(args.max_vars).collect();
            let mut body = if args.at_time.is_some() || args.range.is_some() {
                match read_fst_body(body_cont, &hierarchy) {
                    Ok(b) => Some(b),
                    Err(e) => {
                        let (q, u) = fst_query_hint(&args);
                        fail(&args, q, u, &e, Some(fst_path), None);
                    }
                }
            } else {
                None
            };
            run_fst_query(
                fst_path,
                &hierarchy,
                body.as_mut(),
                &matched,
                total_matched,
                &[],
                &args,
                None,
                None,
            );
        }
        (None, Some(kdb_path)) => {
            let kdb = match Kdb::read(kdb_path) {
                Ok(k) => k,
                Err(e) => {
                    let (q, u) = kdb_query_hint(&args);
                    fail(&args, q, u, &e, None, Some(kdb_path));
                }
            };
            if let Err(e) = handle_kdb_queries(&kdb, kdb_path, &args, None, None, None) {
                let (q, u) = kdb_query_hint(&args);
                fail(&args, q, u, &e, None, Some(kdb_path));
            }
        }
        (Some(fst_path), Some(kdb_path)) => {
            let header = match read_fst_header(fst_path) {
                Ok(h) => h,
                Err(e) => {
                    let (q, u) = both_query_hint(&args);
                    fail(&args, q, u, &e, Some(fst_path), Some(kdb_path));
                }
            };
            let hierarchy = header.hierarchy;
            let body_cont = header.body;
            let all_fst_vars = collect_all_vars(&hierarchy);
            let kdb = match Kdb::read(kdb_path) {
                Ok(k) => k,
                Err(e) => {
                    let (q, u) = both_query_hint(&args);
                    fail(&args, q, u, &e, Some(fst_path), Some(kdb_path));
                }
            };
            let wave_root = args.wave_hier.clone().unwrap_or_default();
            let kdb_root = args.kdb_hier.clone().unwrap_or_default();
            let wave_signals: Vec<WaveSignal> = all_fst_vars
                .iter()
                .map(|v| WaveSignal {
                    name: v.map_name.clone(),
                    width: v.width,
                })
                .collect();
            let mapping = build_mapping(
                &wave_signals,
                &kdb,
                &wave_root,
                &kdb_root,
                &args.ignore,
                args.min_match_ratio,
            );

            if args.map {
                if args.json {
                    println!("{}", mapping.report_json(args.max_unmatched));
                } else {
                    print!("{}", mapping.report_text(args.max_unmatched));
                }
                if !mapping.passed {
                    std::process::exit(1);
                }
                return;
            }

            let mut fst_by_map_name: HashMap<String, usize> = HashMap::new();
            for (idx, v) in all_fst_vars.iter().enumerate() {
                fst_by_map_name.insert(v.map_name.clone(), idx);
            }

            let trace_active = args.trace_from.is_some() && args.trace_to.is_some();
            let kdb_specific = args.signal.is_some()
                || args.drivers.is_some()
                || args.fanout.is_some()
                || args.cone.is_some()
                || trace_active
                || args.types
                || args.modules;
            let need_body = args.at_time.is_some() || args.range.is_some();
            let mut body = if need_body {
                match read_fst_body(body_cont, &hierarchy) {
                    Ok(b) => Some(b),
                    Err(e) => {
                        let (q, u) = both_query_hint(&args);
                        fail(&args, q, u, &e, Some(fst_path), Some(kdb_path));
                    }
                }
            } else {
                None
            };

            if kdb_specific {
                let fst_ctx = FstContext {
                    hierarchy: &hierarchy,
                    vars_by_map_name: Some(&fst_by_map_name),
                    all_vars: Some(&all_fst_vars),
                };
                if let Err(e) = handle_kdb_queries(
                    &kdb,
                    kdb_path,
                    &args,
                    Some(&mapping),
                    Some(&fst_ctx),
                    body.as_mut(),
                ) {
                    let (q, u) = kdb_query_hint(&args);
                    fail(&args, q, u, &e, Some(fst_path), Some(kdb_path));
                }
                return;
            }

            if args.list_scopes {
                if args.json {
                    let fst_scopes = fst_scopes_data_json(fst_path, &hierarchy);
                    let kdb_scopes = kdb_scopes_json(&kdb);
                    let count = hierarchy.scopes().count() + kdb.instance_scopes().len();
                    let summary =
                        json::success_summary("both.list_scopes", count, "scopes", &[], false);
                    let obj = json::object(vec![
                        json::field("summary", summary),
                        json::field("fst", fst_scopes),
                        json::field("kdb", kdb_scopes),
                    ]);
                    println!("{obj}");
                } else {
                    print_fst_scopes(fst_path, &hierarchy, false);
                    println!(
                        "kdb_file={:?} scopes={} definitions={}",
                        kdb_path,
                        kdb.instance_scopes().len(),
                        kdb.definition_modules().len()
                    );
                    for s in kdb.instance_scopes() {
                        println!(
                            "  SCOPE {} def={} signals={}",
                            s.path, s.definition, s.signal_count
                        );
                    }
                    for d in kdb.definition_modules() {
                        println!("  DEF {} signals={}", d.name, d.signal_count);
                    }
                }
                return;
            }

            let mut matched_indices: Vec<usize> = Vec::new();
            let mut seen: HashSet<usize> = HashSet::new();
            let mut unmapped_kdb: Vec<UnmappedKdb> = Vec::new();
            let mut seen_unmapped: HashSet<String> = HashSet::new();

            let total_matched = if args.patterns.is_empty() {
                let total = all_fst_vars.len();
                for idx in 0..total {
                    if matched_indices.len() >= args.max_vars {
                        break;
                    }
                    matched_indices.push(idx);
                }
                total
            } else {
                for sig in kdb.signals.iter().filter(|s| s.is_instance) {
                    if args.patterns.iter().any(|p| sig.path.contains(p)) {
                        if let Some(wave_name) = mapping.kdb_to_wave(&sig.path) {
                            if let Some(&idx) = fst_by_map_name.get(wave_name) {
                                if seen.insert(idx) {
                                    matched_indices.push(idx);
                                }
                            }
                        } else if seen_unmapped.insert(sig.path.clone()) {
                            unmapped_kdb.push(UnmappedKdb {
                                path: sig.path.clone(),
                                width: sig.width,
                            });
                        }
                    }
                }
                for (idx, v) in all_fst_vars.iter().enumerate() {
                    let mapped_kdb = mapping.wave_to_kdb(&v.map_name);
                    let matches = args.patterns.iter().any(|p| {
                        v.display_name.contains(p)
                            || v.map_name.contains(p)
                            || mapped_kdb.map(|k| k.contains(p)).unwrap_or(false)
                    });
                    if matches && seen.insert(idx) {
                        matched_indices.push(idx);
                    }
                }
                let total = matched_indices.len();
                matched_indices.sort_unstable();
                matched_indices.truncate(args.max_vars);
                unmapped_kdb.sort_by(|a, b| a.path.cmp(&b.path));
                unmapped_kdb.truncate(args.max_vars);
                total
            };

            let matched: Vec<FstVar> = matched_indices
                .iter()
                .filter_map(|&idx| all_fst_vars.get(idx).cloned())
                .collect();

            run_fst_query(
                fst_path,
                &hierarchy,
                body.as_mut(),
                &matched,
                total_matched,
                &unmapped_kdb,
                &args,
                Some(&mapping),
                Some(kdb_path),
            );
        }
        (None, None) => unreachable!(),
    }
}
