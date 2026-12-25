use std::io::{BufRead, Write};
use std::process::{Command, Stdio};

use serde_json::{json, Value};

use crate::Args;

enum ToolCallError {
    Rpc(i64, String),
}

pub fn serve(args: &Args) -> Result<(), String> {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut reader = std::io::BufReader::new(stdin.lock());
    let mut writer = stdout.lock();
    let mut line = String::new();
    loop {
        line.clear();
        let n = reader
            .read_line(&mut line)
            .map_err(|e| format!("read stdin: {e}"))?;
        if n == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let response = match serde_json::from_str::<Value>(trimmed) {
            Ok(msg) => handle_message(args, msg),
            Err(e) => Some(rpc_error(Value::Null, -32700, &format!("parse error: {e}"))),
        };
        if let Some(response) = response {
            writeln!(writer, "{response}").map_err(|e| format!("write stdout: {e}"))?;
            writer.flush().map_err(|e| format!("flush stdout: {e}"))?;
        }
    }
    Ok(())
}

fn handle_message(args: &Args, msg: Value) -> Option<Value> {
    let obj = match msg.as_object() {
        Some(obj) => obj,
        None => return Some(rpc_error(Value::Null, -32600, "invalid request")),
    };
    let id = obj.get("id").cloned();
    let method = match obj.get("method").and_then(Value::as_str) {
        Some(method) => method,
        None => return id.map(|id| rpc_error(id, -32600, "missing method")),
    };
    let params = obj.get("params").cloned().unwrap_or(Value::Null);
    let id = id?;
    let result = match method {
        "initialize" => Ok(initialize_result(&params)),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools() })),
        "tools/call" => match call_tool(args, &params) {
            Ok(result) => Ok(result),
            Err(ToolCallError::Rpc(code, message)) => Err((code, message)),
        },
        "notifications/initialized" => Ok(json!({})),
        _ => Err((-32601, format!("method not found: {method}"))),
    };
    Some(match result {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err((code, message)) => rpc_error(id, code, &message),
    })
}

fn initialize_result(params: &Value) -> Value {
    let protocol = params
        .get("protocolVersion")
        .and_then(Value::as_str)
        .unwrap_or("2024-11-05");
    json!({
        "protocolVersion": protocol,
        "capabilities": { "tools": {} },
        "serverInfo": {
            "name": "wellen-cli",
            "version": env!("CARGO_PKG_VERSION")
        },
        "instructions": "Query the FST/KDB files configured at server startup. Every tool returns JSON with a standard summary envelope."
    })
}

fn rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message }
    })
}

fn call_tool(args: &Args, params: &Value) -> Result<Value, ToolCallError> {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| ToolCallError::Rpc(-32602, "tools/call requires name".to_string()))?;
    let arguments = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    if !arguments.is_object() {
        return Ok(tool_error(name, "arguments must be an object"));
    }
    let result = match name {
        "wellen_list_scopes" => tool_list_scopes(args),
        "wellen_match" => tool_match(args, &arguments),
        "wellen_at_time" => tool_at_time(args, &arguments),
        "wellen_range" => tool_range(args, &arguments),
        "wellen_signal" => tool_signal(args, &arguments),
        "wellen_drivers" => tool_drivers(args, &arguments),
        "wellen_fanout" => tool_fanout(args, &arguments),
        "wellen_cone" => tool_cone(args, &arguments),
        "wellen_trace_path" => tool_trace_path(args, &arguments),
        "wellen_types" => tool_types(args),
        "wellen_modules" => tool_modules(args),
        "wellen_map" => tool_map(args, &arguments),
        _ => return Err(ToolCallError::Rpc(-32602, format!("unknown tool: {name}"))),
    };
    Ok(result)
}

fn tool_list_scopes(args: &Args) -> Value {
    finish_cli(
        "wellen_list_scopes",
        run_cli(args, &["--list-scopes".to_string()], true),
    )
}

fn tool_match(args: &Args, arguments: &Value) -> Value {
    with_extra("wellen_match", args, || {
        let mut extra = Vec::new();
        push_patterns(&mut extra, arguments)?;
        push_opt_u64(&mut extra, arguments, "max_vars", "--max-vars")?;
        Ok(extra)
    })
}

fn tool_at_time(args: &Args, arguments: &Value) -> Value {
    with_extra("wellen_at_time", args, || {
        let mut extra = Vec::new();
        let time = get_req_u64(arguments, "time")?;
        extra.push("--at-time".to_string());
        extra.push(time.to_string());
        push_patterns(&mut extra, arguments)?;
        push_opt_u64(&mut extra, arguments, "max_vars", "--max-vars")?;
        if get_opt_bool(arguments, "non_zero_only")?.unwrap_or(false) {
            extra.push("--non-zero-only".to_string());
        }
        Ok(extra)
    })
}

fn tool_range(args: &Args, arguments: &Value) -> Value {
    with_extra("wellen_range", args, || {
        let mut extra = Vec::new();
        let start = get_req_u64(arguments, "start")?;
        let end = get_req_u64(arguments, "end")?;
        let step = get_opt_u64(arguments, "step")?.unwrap_or(1);
        if step == 0 {
            return Err("step must be >= 1".to_string());
        }
        extra.push("--range".to_string());
        extra.push(start.to_string());
        extra.push(end.to_string());
        extra.push(step.to_string());
        push_patterns(&mut extra, arguments)?;
        push_opt_u64(&mut extra, arguments, "max_vars", "--max-vars")?;
        if get_opt_bool(arguments, "changes_only")?.unwrap_or(false) {
            extra.push("--changes-only".to_string());
        }
        if get_opt_bool(arguments, "non_zero_only")?.unwrap_or(false) {
            extra.push("--non-zero-only".to_string());
        }
        if get_opt_bool(arguments, "group_by_time")?.unwrap_or(false) {
            extra.push("--group-by-time".to_string());
        }
        Ok(extra)
    })
}

fn tool_signal(args: &Args, arguments: &Value) -> Value {
    with_extra("wellen_signal", args, || {
        let mut extra = Vec::new();
        let signal = get_req_str(arguments, "signal")?;
        extra.push("--signal".to_string());
        extra.push(signal);
        push_time_options(&mut extra, arguments)?;
        Ok(extra)
    })
}

fn tool_drivers(args: &Args, arguments: &Value) -> Value {
    with_extra("wellen_drivers", args, || {
        let mut extra = Vec::new();
        let signal = get_req_str(arguments, "signal")?;
        extra.push("--drivers".to_string());
        extra.push(signal);
        Ok(extra)
    })
}

fn tool_fanout(args: &Args, arguments: &Value) -> Value {
    with_extra("wellen_fanout", args, || {
        let mut extra = Vec::new();
        let signal = get_req_str(arguments, "signal")?;
        extra.push("--fanout".to_string());
        extra.push(signal);
        Ok(extra)
    })
}

fn tool_cone(args: &Args, arguments: &Value) -> Value {
    with_extra("wellen_cone", args, || {
        let mut extra = Vec::new();
        let signal = get_req_str(arguments, "signal")?;
        extra.push("--cone".to_string());
        extra.push(signal);
        push_opt_u64(&mut extra, arguments, "depth", "--cone-depth")?;
        push_opt_u64(&mut extra, arguments, "max_nodes", "--cone-max-nodes")?;
        if get_opt_bool(arguments, "comb")?.unwrap_or(false) {
            extra.push("--cone-comb".to_string());
        }
        push_time_options(&mut extra, arguments)?;
        Ok(extra)
    })
}

fn tool_trace_path(args: &Args, arguments: &Value) -> Value {
    with_extra("wellen_trace_path", args, || {
        let mut extra = Vec::new();
        let from = get_req_str(arguments, "from")?;
        let to = get_req_str(arguments, "to")?;
        extra.push("--trace-path".to_string());
        extra.push(from);
        extra.push(to);
        if let Some(stages) = get_opt_u64(arguments, "stages")? {
            if stages == 0 {
                return Err("stages must be >= 1".to_string());
            }
            extra.push("--trace-stages".to_string());
            extra.push(stages.to_string());
        }
        if let Some(mode) = get_opt_str(arguments, "mode")? {
            if mode != "shortest" && mode != "all" {
                return Err("mode must be 'shortest' or 'all'".to_string());
            }
            extra.push("--trace-mode".to_string());
            extra.push(mode);
        }
        push_opt_u64(&mut extra, arguments, "max_paths", "--trace-max-paths")?;
        push_opt_u64(&mut extra, arguments, "max_hops", "--trace-max-hops")?;
        push_opt_u64(&mut extra, arguments, "max_loops", "--trace-max-loops")?;
        push_opt_u64(
            &mut extra,
            arguments,
            "max_flop_leaves",
            "--trace-max-flop-leaves",
        )?;
        push_opt_u64(
            &mut extra,
            arguments,
            "max_edge_visits",
            "--trace-max-edge-visits",
        )?;
        push_opt_u64(
            &mut extra,
            arguments,
            "max_explored",
            "--trace-max-explored",
        )?;
        Ok(extra)
    })
}

fn tool_types(args: &Args) -> Value {
    finish_cli(
        "wellen_types",
        run_cli(args, &["--types".to_string()], true),
    )
}

fn tool_modules(args: &Args) -> Value {
    finish_cli(
        "wellen_modules",
        run_cli(args, &["--modules".to_string()], true),
    )
}

fn tool_map(args: &Args, arguments: &Value) -> Value {
    let result = (|| -> Result<Vec<String>, String> {
        let mut extra = vec!["--map".to_string()];
        let min_ratio = get_opt_f64(arguments, "min_match_ratio")?.unwrap_or(args.min_match_ratio);
        let max_unmatched =
            get_opt_u64(arguments, "max_unmatched")?.unwrap_or(args.max_unmatched as u64);
        let ignore = get_opt_strings(arguments, "ignore")?.unwrap_or_else(|| args.ignore.clone());
        extra.push("--min-match-ratio".to_string());
        extra.push(min_ratio.to_string());
        extra.push("--max-unmatched".to_string());
        extra.push(max_unmatched.to_string());
        for ig in ignore {
            extra.push("--ignore".to_string());
            extra.push(ig);
        }
        Ok(extra)
    })();
    match result {
        Ok(extra) => finish_cli("wellen_map", run_cli(args, &extra, false)),
        Err(e) => tool_error("wellen_map", &e),
    }
}

fn with_extra<F>(tool: &str, args: &Args, build: F) -> Value
where
    F: FnOnce() -> Result<Vec<String>, String>,
{
    match build() {
        Ok(extra) => finish_cli(tool, run_cli(args, &extra, true)),
        Err(e) => tool_error(tool, &e),
    }
}

fn push_patterns(extra: &mut Vec<String>, arguments: &Value) -> Result<(), String> {
    if let Some(patterns) = get_opt_strings(arguments, "patterns")? {
        for pattern in patterns {
            extra.push("--match".to_string());
            extra.push(pattern);
        }
    }
    Ok(())
}

fn push_opt_u64(
    extra: &mut Vec<String>,
    arguments: &Value,
    key: &str,
    flag: &str,
) -> Result<(), String> {
    if let Some(value) = get_opt_u64(arguments, key)? {
        extra.push(flag.to_string());
        extra.push(value.to_string());
    }
    Ok(())
}

fn push_time_options(extra: &mut Vec<String>, arguments: &Value) -> Result<(), String> {
    if let Some(time) = get_opt_u64(arguments, "at_time")? {
        extra.push("--at-time".to_string());
        extra.push(time.to_string());
    }
    if let Some((start, end, step)) = get_opt_range(arguments, "range")? {
        extra.push("--range".to_string());
        extra.push(start.to_string());
        extra.push(end.to_string());
        extra.push(step.to_string());
    }
    Ok(())
}

fn base_args(args: &Args, include_mapping: bool) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(fst) = &args.fst_path {
        out.push("--fst".to_string());
        out.push(fst.display().to_string());
    }
    if let Some(kdb) = &args.kdb_path {
        out.push("--kdb".to_string());
        out.push(kdb.display().to_string());
    }
    if let Some(wave_hier) = &args.wave_hier {
        out.push("--wave-hier".to_string());
        out.push(wave_hier.clone());
    }
    if let Some(kdb_hier) = &args.kdb_hier {
        out.push("--kdb-hier".to_string());
        out.push(kdb_hier.clone());
    }
    if include_mapping {
        out.push("--min-match-ratio".to_string());
        out.push(args.min_match_ratio.to_string());
        out.push("--max-unmatched".to_string());
        out.push(args.max_unmatched.to_string());
        for ignore in &args.ignore {
            out.push("--ignore".to_string());
            out.push(ignore.clone());
        }
    }
    out
}

fn run_cli(args: &Args, extra: &[String], include_mapping: bool) -> Result<(bool, String), String> {
    let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let mut cmd = Command::new(exe);
    for arg in base_args(args, include_mapping) {
        cmd.arg(arg);
    }
    cmd.arg("--json");
    for arg in extra {
        cmd.arg(arg);
    }
    cmd.stdin(Stdio::null());
    let output = cmd
        .output()
        .map_err(|e| format!("spawn query process: {e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if stdout.is_empty() {
        let reason = if stderr.is_empty() {
            format!("query exited with status {}", output.status)
        } else {
            stderr
        };
        return Err(reason);
    }
    Ok((output.status.success(), stdout))
}

fn finish_cli(tool: &str, result: Result<(bool, String), String>) -> Value {
    match result {
        Ok((success, stdout)) => {
            let is_error = !success || summary_failed(&stdout);
            tool_result(stdout, is_error)
        }
        Err(reason) => tool_error(tool, &reason),
    }
}

fn summary_failed(text: &str) -> bool {
    serde_json::from_str::<Value>(text)
        .ok()
        .and_then(|value| {
            value
                .get("summary")
                .and_then(|summary| summary.get("status"))
                .and_then(Value::as_str)
                .map(|status| status == "failed")
        })
        .unwrap_or(false)
}

fn tool_result(text: String, is_error: bool) -> Value {
    let mut result = json!({
        "content": [{ "type": "text", "text": text }],
        "isError": is_error
    });
    if let Ok(value) = serde_json::from_str::<Value>(&text) {
        if value.is_object() {
            result["structuredContent"] = value;
        }
    }
    result
}

fn tool_error(tool: &str, reason: &str) -> Value {
    let obj = json!({
        "summary": {
            "schema": "wellen-cli.query.v1",
            "query": format!("mcp.{tool}"),
            "status": "failed",
            "ok": false,
            "result_count": 0,
            "result_unit": "items",
            "reason": reason,
            "warnings": [],
            "truncated": false
        },
        "error": reason
    });
    tool_result(obj.to_string(), true)
}

fn get_opt_str(arguments: &Value, key: &str) -> Result<Option<String>, String> {
    match arguments.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(format!("{key} must be a string")),
    }
}

fn get_req_str(arguments: &Value, key: &str) -> Result<String, String> {
    get_opt_str(arguments, key)?.ok_or_else(|| format!("missing required argument: {key}"))
}

fn get_opt_u64(arguments: &Value, key: &str) -> Result<Option<u64>, String> {
    match arguments.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => n
            .as_u64()
            .map(Some)
            .ok_or_else(|| format!("{key} must be a non-negative integer")),
        Some(_) => Err(format!("{key} must be a non-negative integer")),
    }
}

fn get_req_u64(arguments: &Value, key: &str) -> Result<u64, String> {
    get_opt_u64(arguments, key)?.ok_or_else(|| format!("missing required argument: {key}"))
}

fn get_opt_bool(arguments: &Value, key: &str) -> Result<Option<bool>, String> {
    match arguments.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(format!("{key} must be a boolean")),
    }
}

fn get_opt_f64(arguments: &Value, key: &str) -> Result<Option<f64>, String> {
    match arguments.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => n
            .as_f64()
            .map(Some)
            .ok_or_else(|| format!("{key} must be a number")),
        Some(_) => Err(format!("{key} must be a number")),
    }
}

fn get_opt_strings(arguments: &Value, key: &str) -> Result<Option<Vec<String>>, String> {
    match arguments.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(vec![s.clone()])),
        Some(Value::Array(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                match item {
                    Value::String(s) => out.push(s.clone()),
                    _ => return Err(format!("{key} must be an array of strings")),
                }
            }
            Ok(Some(out))
        }
        Some(_) => Err(format!("{key} must be an array of strings")),
    }
}

fn get_opt_range(arguments: &Value, key: &str) -> Result<Option<(u64, u64, u64)>, String> {
    match arguments.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Object(obj)) => {
            let start = obj
                .get("start")
                .and_then(Value::as_u64)
                .ok_or_else(|| format!("{key}.start must be a non-negative integer"))?;
            let end = obj
                .get("end")
                .and_then(Value::as_u64)
                .ok_or_else(|| format!("{key}.end must be a non-negative integer"))?;
            let step = match obj.get("step") {
                None | Some(Value::Null) => 1,
                Some(Value::Number(n)) => n
                    .as_u64()
                    .filter(|v| *v >= 1)
                    .ok_or_else(|| format!("{key}.step must be a positive integer"))?,
                Some(_) => return Err(format!("{key}.step must be a positive integer")),
            };
            Ok(Some((start, end, step)))
        }
        Some(_) => Err(format!(
            "{key} must be an object with start, end, and optional step"
        )),
    }
}

fn range_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "start": { "type": "integer", "minimum": 0 },
            "end": { "type": "integer", "minimum": 0 },
            "step": { "type": "integer", "minimum": 1, "default": 1 }
        },
        "required": ["start", "end"]
    })
}

fn patterns_schema() -> Value {
    json!({
        "type": "array",
        "items": { "type": "string" },
        "description": "Substring filters; omit to match all."
    })
}

fn tool(name: &str, description: &str, input_schema: Value) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": input_schema
    })
}

fn tools() -> Vec<Value> {
    vec![
        tool(
            "wellen_list_scopes",
            "List waveform and/or KDB scopes for the files configured at server startup.",
            json!({ "type": "object", "properties": {} }),
        ),
        tool(
            "wellen_match",
            "Find waveform vars and/or KDB signals matching substring patterns.",
            json!({
                "type": "object",
                "properties": {
                    "patterns": patterns_schema(),
                    "max_vars": { "type": "integer", "minimum": 0 }
                }
            }),
        ),
        tool(
            "wellen_at_time",
            "Read waveform values at one time index for matching signals.",
            json!({
                "type": "object",
                "properties": {
                    "time": { "type": "integer", "minimum": 0 },
                    "patterns": patterns_schema(),
                    "max_vars": { "type": "integer", "minimum": 0 },
                    "non_zero_only": { "type": "boolean" }
                },
                "required": ["time"]
            }),
        ),
        tool(
            "wellen_range",
            "Read waveform values over a time range for matching signals.",
            json!({
                "type": "object",
                "properties": {
                    "start": { "type": "integer", "minimum": 0 },
                    "end": { "type": "integer", "minimum": 0 },
                    "step": { "type": "integer", "minimum": 1, "default": 1 },
                    "patterns": patterns_schema(),
                    "max_vars": { "type": "integer", "minimum": 0 },
                    "changes_only": { "type": "boolean" },
                    "non_zero_only": { "type": "boolean" },
                    "group_by_time": { "type": "boolean" }
                },
                "required": ["start", "end"]
            }),
        ),
        tool(
            "wellen_signal",
            "Get KDB signal metadata, drivers, fanout, and optional waveform values.",
            json!({
                "type": "object",
                "properties": {
                    "signal": { "type": "string" },
                    "at_time": { "type": "integer", "minimum": 0 },
                    "range": range_schema()
                },
                "required": ["signal"]
            }),
        ),
        tool(
            "wellen_drivers",
            "List effective driver records for a KDB signal.",
            json!({
                "type": "object",
                "properties": { "signal": { "type": "string" } },
                "required": ["signal"]
            }),
        ),
        tool(
            "wellen_fanout",
            "List signals driven by a KDB signal.",
            json!({
                "type": "object",
                "properties": { "signal": { "type": "string" } },
                "required": ["signal"]
            }),
        ),
        tool(
            "wellen_cone",
            "Build the recursive driver cone for a KDB signal, with optional time values.",
            json!({
                "type": "object",
                "properties": {
                    "signal": { "type": "string" },
                    "depth": { "type": "integer", "minimum": 0 },
                    "max_nodes": { "type": "integer", "minimum": 0 },
                    "comb": { "type": "boolean" },
                    "at_time": { "type": "integer", "minimum": 0 },
                    "range": range_schema()
                },
                "required": ["signal"]
            }),
        ),
        tool(
            "wellen_trace_path",
            "Trace data-flow paths between two KDB signals.",
            json!({
                "type": "object",
                "properties": {
                    "from": { "type": "string" },
                    "to": { "type": "string" },
                    "stages": { "type": "integer", "minimum": 1 },
                    "mode": { "type": "string", "enum": ["shortest", "all"] },
                    "max_paths": { "type": "integer", "minimum": 0 },
                    "max_hops": { "type": "integer", "minimum": 0 },
                    "max_loops": { "type": "integer", "minimum": 0 },
                    "max_flop_leaves": { "type": "integer", "minimum": 0 },
                    "max_edge_visits": { "type": "integer", "minimum": 0 },
                    "max_explored": { "type": "integer", "minimum": 0 }
                },
                "required": ["from", "to"]
            }),
        ),
        tool(
            "wellen_types",
            "List KDB type definitions and enum literals.",
            json!({ "type": "object", "properties": {} }),
        ),
        tool(
            "wellen_modules",
            "List KDB modules and hierarchy metadata.",
            json!({ "type": "object", "properties": {} }),
        ),
        tool(
            "wellen_map",
            "Report waveform/KDB signal mapping and match ratio.",
            json!({
                "type": "object",
                "properties": {
                    "min_match_ratio": { "type": "number" },
                    "max_unmatched": { "type": "integer", "minimum": 0 },
                    "ignore": {
                        "type": "array",
                        "items": { "type": "string" }
                    }
                }
            }),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tools_list_has_expected_names() {
        let names: Vec<String> = tools()
            .iter()
            .filter_map(|tool| tool.get("name").and_then(Value::as_str).map(str::to_string))
            .collect();
        assert_eq!(
            names,
            vec![
                "wellen_list_scopes",
                "wellen_match",
                "wellen_at_time",
                "wellen_range",
                "wellen_signal",
                "wellen_drivers",
                "wellen_fanout",
                "wellen_cone",
                "wellen_trace_path",
                "wellen_types",
                "wellen_modules",
                "wellen_map",
            ]
        );
    }

    #[test]
    fn initialize_echoes_protocol_and_advertises_tools() {
        let result = initialize_result(&json!({ "protocolVersion": "2025-06-18" }));
        assert_eq!(result["protocolVersion"], "2025-06-18");
        assert_eq!(result["capabilities"]["tools"], json!({}));
        assert_eq!(result["serverInfo"]["name"], "wellen-cli");
    }

    #[test]
    fn tool_error_has_failed_summary() {
        let result = tool_error("wellen_signal", "missing signal");
        assert_eq!(result["isError"], true);
        let text = result["content"][0]["text"].as_str().unwrap();
        let parsed: Value = serde_json::from_str(text).unwrap();
        assert_eq!(parsed["summary"]["status"], "failed");
        assert_eq!(parsed["summary"]["query"], "mcp.wellen_signal");
        assert_eq!(parsed["summary"]["reason"], "missing signal");
    }

    #[test]
    fn range_parser_validates_shape() {
        let args = json!({ "range": { "start": 0, "end": 4 } });
        assert_eq!(get_opt_range(&args, "range").unwrap(), Some((0, 4, 1)));
        let bad = json!({ "range": { "start": 0, "end": 4, "step": 0 } });
        assert!(get_opt_range(&bad, "range").is_err());
    }
}
