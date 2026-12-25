pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

pub fn string(s: &str) -> String {
    format!("\"{}\"", escape(s))
}

pub fn bool(v: bool) -> String {
    if v {
        "true".to_string()
    } else {
        "false".to_string()
    }
}

pub fn usize(v: usize) -> String {
    v.to_string()
}

pub fn u32(v: u32) -> String {
    v.to_string()
}

pub fn u64(v: u64) -> String {
    v.to_string()
}

pub fn f64(v: f64) -> String {
    if v.is_finite() {
        format!("{v}")
    } else {
        "null".to_string()
    }
}

pub fn array(items: Vec<String>) -> String {
    format!("[{}]", items.join(","))
}

pub fn object(fields: Vec<(String, String)>) -> String {
    let parts: Vec<String> = fields
        .into_iter()
        .map(|(k, v)| format!("{}:{}", string(&k), v))
        .collect();
    format!("{{{}}}", parts.join(","))
}

pub fn field(key: &str, value: String) -> (String, String) {
    (key.to_string(), value)
}

pub fn summary(
    query: &str,
    status: &str,
    ok: bool,
    result_count: usize,
    result_unit: &str,
    reason: Option<&str>,
    warnings: &[String],
    truncated: bool,
) -> String {
    object(vec![
        field("schema", string("wellen-cli.query.v1")),
        field("query", string(query)),
        field("status", string(status)),
        field("ok", bool(ok)),
        field("result_count", usize(result_count)),
        field("result_unit", string(result_unit)),
        field("reason", opt_string(reason)),
        field(
            "warnings",
            array(warnings.iter().map(|w| string(w)).collect()),
        ),
        field("truncated", bool(truncated)),
    ])
}

pub fn success_summary(
    query: &str,
    result_count: usize,
    result_unit: &str,
    warnings: &[String],
    truncated: bool,
) -> String {
    summary(
        query,
        "success",
        true,
        result_count,
        result_unit,
        None,
        warnings,
        truncated,
    )
}

pub fn failure_summary(
    query: &str,
    result_unit: &str,
    reason: &str,
    warnings: &[String],
    truncated: bool,
) -> String {
    summary(
        query,
        "failed",
        false,
        0,
        result_unit,
        Some(reason),
        warnings,
        truncated,
    )
}

pub fn opt_string(s: Option<&str>) -> String {
    match s {
        Some(s) => string(s),
        None => "null".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_envelope_has_standard_fields() {
        let s = success_summary("kdb.match", 3, "signals", &["warn".to_string()], true);
        assert!(s.contains("\"schema\":\"wellen-cli.query.v1\""));
        assert!(s.contains("\"query\":\"kdb.match\""));
        assert!(s.contains("\"status\":\"success\""));
        assert!(s.contains("\"ok\":true"));
        assert!(s.contains("\"result_count\":3"));
        assert!(s.contains("\"result_unit\":\"signals\""));
        assert!(s.contains("\"reason\":null"));
        assert!(s.contains("\"warnings\":[\"warn\"]"));
        assert!(s.contains("\"truncated\":true"));
        let f = failure_summary("kdb.signal", "signals", "not found", &[], false);
        assert!(f.contains("\"status\":\"failed\""));
        assert!(f.contains("\"ok\":false"));
        assert!(f.contains("\"reason\":\"not found\""));
    }
}
