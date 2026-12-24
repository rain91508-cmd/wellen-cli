use std::path::PathBuf;
use wellen::{viewers, Hierarchy, LoadOptions, ScopeOrVarRef, SignalRef, SignalValueRef, TimeTableIdx};

fn usage() {
    eprintln!(
        "Usage: wellen-cli <fst_path> [options]\n  --match <substr>       Substring filter (repeatable)\n  --max-vars <N>         Max matched vars (default: 512)\n  --at-time <idx>        Dump all matched vars at one time index\n  --range <s> <e> <step> Dump matched vars across range\n  --changes-only         Only print ticks where any matched var changed\n  --non-zero-only        Only print vars whose value is non-zero / non-X\n  --group-by-time        Compact one-line per tick summary\n  --list-scopes          Print top-level/nested scopes and exit"
    );
}

fn collect_vars(
    hier: &Hierarchy,
    prefix: String,
    item: ScopeOrVarRef,
    patterns: &[String],
    max_vars: usize,
    out: &mut Vec<(String, SignalRef)>,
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
            out.push((full, var.signal_ref()));
        }
    }
}

fn decode_signal_val(val: SignalValueRef<'_>) -> String {
    match val {
        SignalValueRef::String(s) => format!("{s:?}"),
        SignalValueRef::Real(r) => format!("{r}"),
        SignalValueRef::BitVec(bv) => {
            let s = format!("{bv:?}");
            // Detect 4-state all-0xAA (uninitialized/X) pattern in debug output.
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
                        // FST stores big-endian byte chunks in wellen's BitVecRef debug dump.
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
    matches!(s, "0" | "0x0") || s.starts_with("X(")
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        usage();
        std::process::exit(2);
    }
    let fst_path = PathBuf::from(&args[0]);
    let mut patterns: Vec<String> = Vec::new();
    let mut max_vars: usize = 512;
    let mut at_time: Option<TimeTableIdx> = None;
    let mut range: Option<(TimeTableIdx, TimeTableIdx, TimeTableIdx)> = None;
    let mut changes_only = false;
    let mut non_zero_only = false;
    let mut group_by_time = false;
    let mut list_scopes = false;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--match" => {
                i += 1;
                if let Some(p) = args.get(i) {
                    patterns.push(p.clone());
                }
            }
            "--max-vars" => {
                i += 1;
                max_vars = args.get(i).and_then(|s| s.parse().ok()).unwrap_or(512);
            }
            "--at-time" => {
                i += 1;
                at_time = args.get(i).and_then(|s| s.parse::<TimeTableIdx>().ok());
            }
            "--range" => {
                if i + 3 < args.len() {
                    let a = args[i + 1].parse::<TimeTableIdx>().unwrap_or(0);
                    let b = args[i + 2].parse::<TimeTableIdx>().unwrap_or(0);
                    let c = args[i + 3].parse::<TimeTableIdx>().unwrap_or(1).max(1);
                    range = Some((a, b, c));
                    i += 3;
                }
            }
            "--changes-only" => changes_only = true,
            "--non-zero-only" => non_zero_only = true,
            "--group-by-time" => group_by_time = true,
            "--list-scopes" => list_scopes = true,
            _ => {}
        }
        i += 1;
    }

    let opts = LoadOptions::default();
    let header = viewers::read_header_from_file(&fst_path, &opts)
        .unwrap_or_else(|e| panic!("read_header: {e}"));
    let hier = &header.hierarchy;
    println!("file={:?} scopes={}", fst_path, hier.scopes().count());

    if list_scopes {
        for sref in hier.scopes() {
            let sc = &hier[sref];
            println!("  SCOPE {}", sc.name(hier));
        }
        return;
    }

    let mut matched = Vec::new();
    for item in hier.items() {
        collect_vars(hier, String::new(), item, &patterns, max_vars, &mut matched);
        if matched.len() >= max_vars {
            break;
        }
    }
    println!("matched_vars={}", matched.len());
    if at_time.is_none() && range.is_none() {
        for (full, _) in &matched {
            println!("  VAR {full}");
        }
        return;
    }

    let mut body = viewers::read_body(header.body, &header.hierarchy, None)
        .unwrap_or_else(|e| panic!("read_body: {e}"));
    let refs: Vec<_> = matched.iter().map(|(_, r)| *r).collect();
    let signals = body.source.load_signals(&refs, &header.hierarchy, true);
    let tlen = body.time_table.len() as TimeTableIdx;
    println!("time_table_len={tlen}");

    if let Some(t_idx) = at_time {
        for ((full, _), sig) in matched.iter().zip(signals.iter()) {
            if let Some(offset) = sig.get_offset(t_idx) {
                let val = decode_signal_val(sig.get_value_at(&offset, 0));
                if non_zero_only && is_zero_or_x(&val) {
                    continue;
                }
                println!("  {full} @t{t_idx} = {val}");
            }
        }
    }

    if let Some((start, end, step)) = range {
        let end = end.min(tlen.saturating_sub(1));
        let mut prev: Vec<String> = vec![String::new(); matched.len()];
        let mut t = start;
        while t <= end {
            let mut cur_vals = Vec::with_capacity(matched.len());
            let mut any_chg = false;
            for (idx, ((full, _), sig)) in matched.iter().zip(signals.iter()).enumerate() {
                if let Some(offset) = sig.get_offset(t) {
                    let val = decode_signal_val(sig.get_value_at(&offset, 0));
                    if val != prev[idx] {
                        any_chg = true;
                        prev[idx] = val.clone();
                    }
                    cur_vals.push((full.as_str(), val));
                }
            }
            if !changes_only || any_chg {
                if group_by_time {
                    let parts: Vec<String> = cur_vals
                        .iter()
                        .filter(|(_, v)| !non_zero_only || !is_zero_or_x(v))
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
                        if non_zero_only && is_zero_or_x(&val) {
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
