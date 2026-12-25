use std::collections::{HashMap, VecDeque};
use std::fs;
use std::io::Cursor;
use std::path::Path;

#[derive(Debug, Clone)]
pub struct Header {
    pub version: String,
    pub project: String,
    pub created: String,
}

#[derive(Debug, Clone)]
pub struct EnumLiteral {
    pub name: String,
    pub value: u32,
}

#[derive(Debug, Clone)]
pub struct SignalDef {
    pub name: String,
    pub ty: u32,
    pub decl_file_id: u32,
    pub decl_line: u32,
    pub direction: u32,
    pub type_name: String,
    pub msb: u32,
    pub is_signed: bool,
    pub enum_literals: Vec<EnumLiteral>,
}

#[derive(Debug, Clone)]
pub struct Module {
    pub id: usize,
    pub name: String,
    pub parent: u32,
    pub def_file_id: u32,
    pub def_file: String,
    pub def_line: u32,
    pub signal_defs: Vec<SignalDef>,
    pub is_instance: bool,
    pub children: Vec<u32>,
    pub def_module: u32,
    pub start_id: u32,
}

#[derive(Debug, Clone)]
pub struct SignalInst {
    pub msb: u32,
    pub module_id: u32,
    pub driver_start: u32,
    pub driver_count: u32,
}

#[derive(Debug, Clone)]
pub struct DriverLoc {
    pub gid: u64,
    pub line: u32,
    pub kind: u32,
    pub edge: bool,
}

#[derive(Debug, Clone)]
pub struct TypeDef {
    pub name: String,
    pub ty: u32,
    pub width: u32,
    pub decl_line: u32,
    pub def_line: u32,
    pub enum_literals: Vec<EnumLiteral>,
}

#[derive(Debug, Clone)]
pub struct Hierarchy {
    pub top_module_id: u32,
    pub all_modules: Vec<u32>,
}

#[derive(Debug, Clone)]
pub struct DriverRecord {
    pub source_gid: u64,
    pub source_name: String,
    pub kind: u32,
    pub edge: bool,
    pub file_id: u32,
    pub file_path: String,
    pub line: u32,
    pub line_text: String,
}

#[derive(Debug, Clone)]
pub struct FanoutRecord {
    pub target_gid: usize,
    pub target_name: String,
    pub kind: u32,
    pub edge: bool,
    pub file_id: u32,
    pub file_path: String,
    pub line: u32,
    pub line_text: String,
}

#[derive(Debug, Clone)]
pub struct SignalInfo {
    pub gid: usize,
    pub path: String,
    pub local_name: String,
    pub width: u32,
    pub decl_file_id: u32,
    pub decl_file: String,
    pub decl_line: u32,
    pub direction: u32,
    pub ty: u32,
    pub type_name: String,
    pub is_signed: bool,
    pub enum_literals: Vec<EnumLiteral>,
    pub module_id: usize,
    pub module_name: String,
    pub definition: String,
    pub is_instance: bool,
    pub drivers: Vec<DriverRecord>,
    pub fanout: Vec<FanoutRecord>,
}

impl SignalInfo {
    pub fn origin(&self) -> &'static str {
        if self.direction == 0 {
            "field"
        } else {
            "interface"
        }
    }

    pub fn direction_name(&self) -> &'static str {
        direction_name(self.direction)
    }

    pub fn type_display(&self) -> String {
        if self.type_name.is_empty() {
            type_kind_name(self.ty).to_string()
        } else {
            self.type_name.clone()
        }
    }
}

#[derive(Debug, Clone)]
pub struct ScopeInfo {
    pub module_id: usize,
    pub path: String,
    pub name: String,
    pub is_instance: bool,
    pub definition: String,
    pub signal_count: usize,
    pub parent: u32,
}

#[derive(Debug, Clone)]
pub struct Kdb {
    pub header: Header,
    pub modules: Vec<Module>,
    pub hierarchies: Vec<Hierarchy>,
    pub signals: Vec<SignalInfo>,
    pub type_defs: Vec<TypeDef>,
    pub signals_by_path: HashMap<String, usize>,
    pub signals_by_module_local: HashMap<(usize, String), usize>,
    pub module_paths: Vec<String>,
}

pub fn is_kdb(path: &Path) -> bool {
    match fs::read(path) {
        Ok(bytes) => bytes.len() >= 4 && &bytes[..4] == b"CWDK",
        Err(_) => false,
    }
}

pub fn driver_kind_name(kind: u32) -> &'static str {
    match kind {
        0 => "const",
        1 => "comb",
        2 => "reg",
        4 => "port",
        _ => "unknown",
    }
}

pub fn type_kind_name(ty: u32) -> &'static str {
    match ty {
        3 => "LOGIC",
        4 => "BIT",
        12 => "ENUM",
        _ => "UNKNOWN",
    }
}

pub fn direction_name(direction: u32) -> &'static str {
    match direction {
        0 => "field",
        1 => "interface_arg",
        2 => "interface_ret",
        _ => "unknown",
    }
}

impl Kdb {
    pub fn read(path: &Path) -> Result<Kdb, String> {
        let bytes = fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
        if bytes.len() < 8 {
            return Err(format!(
                "{}: file too short for CWDK container",
                path.display()
            ));
        }
        if &bytes[..4] != b"CWDK" {
            return Err(format!("{}: missing CWDK magic", path.display()));
        }
        let expected = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
        let frame = &bytes[8..];
        let decoded = zstd::stream::decode_all(Cursor::new(frame))
            .map_err(|e| format!("{}: zstd decode failed: {e}", path.display()))?;
        if decoded.len() != expected {
            return Err(format!(
                "{}: decoded size {} does not match container size {}",
                path.display(),
                decoded.len(),
                expected
            ));
        }
        parse_kb(&decoded).map_err(|e| format!("{}: {e}", path.display()))
    }

    pub fn find_signal(&self, path: &str) -> Option<&SignalInfo> {
        if let Some(&gid) = self.signals_by_path.get(path) {
            return self.signals.get(gid);
        }
        if !path.starts_with("TOP.") {
            let with_top = format!("TOP.{path}");
            if let Some(&gid) = self.signals_by_path.get(&with_top) {
                return self.signals.get(gid);
            }
        }
        if let Some(stripped) = path.strip_prefix("TOP.") {
            if let Some(&gid) = self.signals_by_path.get(stripped) {
                return self.signals.get(gid);
            }
        }
        None
    }

    pub fn match_signals(&self, patterns: &[String]) -> Vec<&SignalInfo> {
        self.signals
            .iter()
            .filter(|s| {
                s.is_instance
                    && (patterns.is_empty() || patterns.iter().any(|p| s.path.contains(p)))
            })
            .collect()
    }

    pub fn instance_scopes(&self) -> Vec<ScopeInfo> {
        let order: Vec<usize> = if let Some(h) = self.hierarchies.first() {
            h.all_modules
                .iter()
                .filter_map(|id| {
                    let idx = (*id as usize).checked_sub(1)?;
                    (idx < self.modules.len()).then_some(idx)
                })
                .collect()
        } else {
            (0..self.modules.len()).collect()
        };
        let mut out = Vec::new();
        for idx in order {
            let m = &self.modules[idx];
            if !m.is_instance {
                continue;
            }
            let def = self
                .modules
                .get(m.def_module.saturating_sub(1) as usize)
                .unwrap_or(m);
            out.push(ScopeInfo {
                module_id: m.id,
                path: self.module_paths[idx].clone(),
                name: m.name.clone(),
                is_instance: true,
                definition: def.name.clone(),
                signal_count: def.signal_defs.len(),
                parent: m.parent,
            });
        }
        out
    }

    pub fn definition_modules(&self) -> Vec<ScopeInfo> {
        self.modules
            .iter()
            .enumerate()
            .filter(|(_, m)| !m.is_instance)
            .map(|(idx, m)| ScopeInfo {
                module_id: m.id,
                path: self.module_paths[idx].clone(),
                name: m.name.clone(),
                is_instance: false,
                definition: m.name.clone(),
                signal_count: m.signal_defs.len(),
                parent: m.parent,
            })
            .collect()
    }

    pub fn instance_signal_count(&self) -> usize {
        self.signals.iter().filter(|s| s.is_instance).count()
    }

    pub fn has_definition_drivers(&self) -> bool {
        self.signals
            .iter()
            .any(|s| !s.is_instance && !s.drivers.is_empty())
    }

    pub fn effective_drivers(&self, gid: usize) -> Vec<DriverRecord> {
        let Some(sig) = self.signals.get(gid) else {
            return Vec::new();
        };
        let mut merged = sig.drivers.clone();
        if !sig.is_instance {
            return merged;
        }
        let Some(module) = self.modules.get(sig.module_id.saturating_sub(1)) else {
            return merged;
        };
        if !module.is_instance || module.def_module == 0 {
            return merged;
        }
        let Some(src_mod) = self.modules.get((module.def_module - 1) as usize) else {
            return merged;
        };
        if src_mod.id == module.id {
            return merged;
        }
        let local_idx = gid.saturating_sub(module.start_id as usize);
        let src_gid = src_mod.start_id as usize + local_idx;
        let src_sig = match self.signals.get(src_gid) {
            Some(s) if s.module_id == src_mod.id && s.local_name == sig.local_name => s,
            _ => match self
                .signals_by_module_local
                .get(&(src_mod.id, sig.local_name.clone()))
                .and_then(|&g| self.signals.get(g))
            {
                Some(s) => s,
                None => return merged,
            },
        };
        for dl in &src_sig.drivers {
            if dl.source_gid == 0 {
                if !merged
                    .iter()
                    .any(|m| m.source_gid == 0 && m.line == dl.line)
                {
                    merged.push(dl.clone());
                }
                continue;
            }
            let Some(drv_sig) = self.signals.get(dl.source_gid as usize) else {
                continue;
            };
            if drv_sig.module_id != src_mod.id {
                continue;
            }
            let inst_gid = self
                .signals_by_module_local
                .get(&(module.id, drv_sig.local_name.clone()))
                .copied()
                .unwrap_or(0);
            let source_name = if inst_gid != 0 {
                self.signals[inst_gid].path.clone()
            } else {
                "CONST".to_string()
            };
            let out = DriverRecord {
                source_gid: inst_gid as u64,
                source_name,
                kind: dl.kind,
                edge: dl.edge,
                file_id: dl.file_id,
                file_path: dl.file_path.clone(),
                line: dl.line,
                line_text: dl.line_text.clone(),
            };
            if !merged
                .iter()
                .any(|m| m.source_gid == out.source_gid && m.line == out.line)
            {
                merged.push(out);
            }
        }
        merged
    }

    pub fn effective_fanout(&self, source_gid: usize) -> Vec<FanoutRecord> {
        if !self.has_definition_drivers() {
            return self
                .signals
                .get(source_gid)
                .map(|s| s.fanout.clone())
                .unwrap_or_default();
        }
        let mut out = Vec::new();
        for (target_gid, sig) in self.signals.iter().enumerate() {
            if !sig.is_instance {
                continue;
            }
            for d in self.effective_drivers(target_gid) {
                if d.source_gid as usize == source_gid {
                    out.push(FanoutRecord {
                        target_gid,
                        target_name: sig.path.clone(),
                        kind: d.kind,
                        edge: d.edge,
                        file_id: d.file_id,
                        file_path: d.file_path.clone(),
                        line: d.line,
                        line_text: d.line_text,
                    });
                }
            }
        }
        out
    }

    pub fn signal_with_effective_drivers(&self, gid: usize) -> Option<SignalInfo> {
        let mut sig = self.signals.get(gid)?.clone();
        sig.drivers = self.effective_drivers(gid);
        Some(sig)
    }

    pub fn signal_with_effective_fanout(&self, gid: usize) -> Option<SignalInfo> {
        let mut sig = self.signals.get(gid)?.clone();
        sig.fanout = self.effective_fanout(gid);
        Some(sig)
    }

    pub fn signal_with_effective(&self, gid: usize) -> Option<SignalInfo> {
        let mut sig = self.signal_with_effective_drivers(gid)?;
        sig.fanout = self.effective_fanout(gid);
        Some(sig)
    }

    pub fn driver_cone(
        &self,
        gid: usize,
        max_depth: usize,
        max_nodes: usize,
        max_cycles: usize,
        comb_only: bool,
    ) -> Option<DriverCone> {
        let target = self.signals.get(gid)?;
        let mut nodes: Vec<ConeNode> = Vec::new();
        let mut node_index: HashMap<usize, usize> = HashMap::new();
        let mut edges: Vec<ConeEdge> = Vec::new();
        let mut queue: VecDeque<(usize, usize)> = VecDeque::new();
        let mut queued: std::collections::HashSet<usize> = std::collections::HashSet::new();
        let mut expanded: std::collections::HashSet<usize> = std::collections::HashSet::new();
        nodes.push(ConeNode {
            gid,
            path: target.path.clone(),
            depth: 0,
            is_const: false,
            is_unknown: false,
        });
        node_index.insert(gid, 0);
        queued.insert(gid);
        queue.push_back((gid, 0));
        let mut truncated = false;

        while let Some((cur_gid, depth)) = queue.pop_front() {
            queued.remove(&cur_gid);
            if !expanded.insert(cur_gid) {
                continue;
            }
            let drivers = self.effective_drivers(cur_gid);
            if depth >= max_depth {
                if !drivers.is_empty() {
                    truncated = true;
                }
                continue;
            }
            let to_path = self
                .signals
                .get(cur_gid)
                .map(|s| s.path.clone())
                .unwrap_or_else(|| format!("gid{cur_gid}"));
            for d in drivers {
                let from_gid = d.source_gid as usize;
                let from_is_const = from_gid == 0;
                let from_is_unknown = !from_is_const && self.signals.get(from_gid).is_none();
                let from_path = if from_is_const {
                    "CONST".to_string()
                } else if let Some(s) = self.signals.get(from_gid) {
                    s.path.clone()
                } else {
                    d.source_name.clone()
                };
                let driver_depth = depth + 1;
                let sequential = d.kind == 2 && d.edge;
                let should_expand =
                    !from_is_const && !from_is_unknown && !(comb_only && sequential);
                if let Some(&idx) = node_index.get(&from_gid) {
                    if driver_depth < nodes[idx].depth {
                        nodes[idx].depth = driver_depth;
                    }
                } else {
                    if nodes.len() >= max_nodes {
                        truncated = true;
                        continue;
                    }
                    let idx = nodes.len();
                    nodes.push(ConeNode {
                        gid: from_gid,
                        path: from_path.clone(),
                        depth: driver_depth,
                        is_const: from_is_const,
                        is_unknown: from_is_unknown,
                    });
                    node_index.insert(from_gid, idx);
                }
                if should_expand && !expanded.contains(&from_gid) && queued.insert(from_gid) {
                    queue.push_back((from_gid, driver_depth));
                }
                edges.push(ConeEdge {
                    from_gid,
                    from_path,
                    to_gid: cur_gid,
                    to_path: to_path.clone(),
                    kind: d.kind,
                    edge: d.edge,
                    file_id: d.file_id,
                    file_path: d.file_path.clone(),
                    line: d.line,
                    line_text: d.line_text,
                    depth: driver_depth,
                });
            }
        }

        nodes.sort_by(|a, b| a.depth.cmp(&b.depth).then(a.path.cmp(&b.path)));
        edges.sort_by(|a, b| {
            a.depth
                .cmp(&b.depth)
                .then(a.from_path.cmp(&b.from_path))
                .then(a.to_path.cmp(&b.to_path))
                .then(a.line.cmp(&b.line))
        });

        let mut adjacency: HashMap<usize, Vec<usize>> = HashMap::new();
        for e in &edges {
            adjacency.entry(e.to_gid).or_default().push(e.from_gid);
        }
        for v in adjacency.values_mut() {
            v.sort_unstable();
            v.dedup();
        }
        let mut state: HashMap<usize, u8> = HashMap::new();
        let mut path: Vec<usize> = Vec::new();
        let mut stack: Vec<(usize, usize)> = Vec::new();
        let mut cycles: Vec<Vec<usize>> = Vec::new();
        let mut cycles_truncated = false;
        state.insert(gid, 1);
        path.push(gid);
        stack.push((gid, 0));
        loop {
            let (u, next_idx) = match stack.last() {
                Some(&(u, idx)) => (u, idx),
                None => break,
            };
            let neighbors = adjacency.get(&u).map(|v| v.as_slice()).unwrap_or(&[]);
            if next_idx >= neighbors.len() {
                state.insert(u, 2);
                path.pop();
                stack.pop();
                continue;
            }
            let v = neighbors[next_idx];
            if let Some(last) = stack.last_mut() {
                last.1 += 1;
            }
            match state.get(&v).copied().unwrap_or(0) {
                0 => {
                    state.insert(v, 1);
                    path.push(v);
                    stack.push((v, 0));
                }
                1 => {
                    if let Some(pos) = path.iter().position(|&x| x == v) {
                        let mut unique = path[pos..].to_vec();
                        if let Some(min_pos) = unique
                            .iter()
                            .enumerate()
                            .min_by_key(|(_, &g)| g)
                            .map(|(i, _)| i)
                        {
                            unique.rotate_left(min_pos);
                        }
                        unique.push(unique[0]);
                        if !cycles.contains(&unique) {
                            if cycles.len() < max_cycles {
                                cycles.push(unique);
                            } else {
                                cycles_truncated = true;
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        let max_depth_seen = nodes.iter().map(|n| n.depth).max().unwrap_or(0);
        Some(DriverCone {
            target_gid: gid,
            target_path: target.path.clone(),
            nodes,
            edges,
            cycles,
            max_depth: max_depth_seen,
            truncated,
            cycles_truncated,
            comb_only,
        })
    }
}

#[derive(Debug, Clone)]
pub struct ConeNode {
    pub gid: usize,
    pub path: String,
    pub depth: usize,
    pub is_const: bool,
    pub is_unknown: bool,
}

#[derive(Debug, Clone)]
pub struct ConeEdge {
    pub from_gid: usize,
    pub from_path: String,
    pub to_gid: usize,
    pub to_path: String,
    pub kind: u32,
    pub edge: bool,
    pub file_id: u32,
    pub file_path: String,
    pub line: u32,
    pub line_text: String,
    pub depth: usize,
}

#[derive(Debug, Clone)]
pub struct DriverCone {
    pub target_gid: usize,
    pub target_path: String,
    pub nodes: Vec<ConeNode>,
    pub edges: Vec<ConeEdge>,
    pub cycles: Vec<Vec<usize>>,
    pub max_depth: usize,
    pub truncated: bool,
    pub cycles_truncated: bool,
    pub comb_only: bool,
}

#[derive(Debug, Clone, Copy)]
enum Value<'a> {
    Varint(u64),
    Bytes(&'a [u8]),
    Fixed32,
    Fixed64,
}

fn read_varint(buf: &[u8], pos: &mut usize) -> Result<u64, String> {
    let mut result = 0u64;
    let mut shift = 0u32;
    loop {
        if *pos >= buf.len() {
            return Err("truncated varint".to_string());
        }
        let b = buf[*pos];
        *pos += 1;
        result |= ((b & 0x7f) as u64) << shift;
        if b & 0x80 == 0 {
            return Ok(result);
        }
        shift += 7;
        if shift >= 64 {
            return Err("varint too long".to_string());
        }
    }
}

fn read_fixed32(buf: &[u8], pos: &mut usize) -> Result<u32, String> {
    if *pos + 4 > buf.len() {
        return Err("truncated fixed32".to_string());
    }
    let v = u32::from_le_bytes([buf[*pos], buf[*pos + 1], buf[*pos + 2], buf[*pos + 3]]);
    *pos += 4;
    Ok(v)
}

fn read_fixed64(buf: &[u8], pos: &mut usize) -> Result<u64, String> {
    if *pos + 8 > buf.len() {
        return Err("truncated fixed64".to_string());
    }
    let v = u64::from_le_bytes([
        buf[*pos],
        buf[*pos + 1],
        buf[*pos + 2],
        buf[*pos + 3],
        buf[*pos + 4],
        buf[*pos + 5],
        buf[*pos + 6],
        buf[*pos + 7],
    ]);
    *pos += 8;
    Ok(v)
}

fn parse_msg<'a>(buf: &'a [u8]) -> Result<Vec<(u32, Value<'a>)>, String> {
    let mut pos = 0usize;
    let mut out = Vec::new();
    while pos < buf.len() {
        let key = read_varint(buf, &mut pos)?;
        let field = (key >> 3) as u32;
        let wire = (key & 7) as u8;
        let value = match wire {
            0 => Value::Varint(read_varint(buf, &mut pos)?),
            1 => {
                read_fixed64(buf, &mut pos)?;
                Value::Fixed64
            }
            2 => {
                let len = read_varint(buf, &mut pos)? as usize;
                if pos + len > buf.len() {
                    return Err("truncated length-delimited field".to_string());
                }
                let bytes = &buf[pos..pos + len];
                pos += len;
                Value::Bytes(bytes)
            }
            5 => {
                read_fixed32(buf, &mut pos)?;
                Value::Fixed32
            }
            _ => {
                return Err(format!(
                    "unsupported protobuf wire type {wire} for field {field}"
                ))
            }
        };
        out.push((field, value));
    }
    Ok(out)
}

fn get_var(fields: &[(u32, Value<'_>)], num: u32) -> u64 {
    fields
        .iter()
        .rev()
        .find_map(|(f, v)| {
            if *f == num {
                match v {
                    Value::Varint(x) => Some(*x),
                    _ => None,
                }
            } else {
                None
            }
        })
        .unwrap_or(0)
}

fn get_bytes<'a>(fields: &[(u32, Value<'a>)], num: u32) -> Option<&'a [u8]> {
    fields.iter().rev().find_map(|(f, v)| {
        if *f == num {
            match v {
                Value::Bytes(b) => Some(*b),
                _ => None,
            }
        } else {
            None
        }
    })
}

fn get_str(fields: &[(u32, Value<'_>)], num: u32) -> String {
    get_bytes(fields, num)
        .map(|b| String::from_utf8_lossy(b).into_owned())
        .unwrap_or_default()
}

fn get_msgs<'a>(
    fields: &'a [(u32, Value<'a>)],
    num: u32,
) -> Result<Vec<Vec<(u32, Value<'a>)>>, String> {
    let mut out = Vec::new();
    for (f, v) in fields {
        if *f == num {
            if let Value::Bytes(b) = v {
                out.push(parse_msg(b)?);
            }
        }
    }
    Ok(out)
}

fn get_packed(fields: &[(u32, Value<'_>)], num: u32) -> Result<Vec<u64>, String> {
    let mut out = Vec::new();
    for (f, v) in fields {
        if *f != num {
            continue;
        }
        match v {
            Value::Varint(x) => out.push(*x),
            Value::Bytes(b) => {
                let mut pos = 0usize;
                while pos < b.len() {
                    out.push(read_varint(b, &mut pos)?);
                }
            }
            _ => {}
        }
    }
    Ok(out)
}

fn parse_enum_literals(fields: &[(u32, Value<'_>)], num: u32) -> Result<Vec<EnumLiteral>, String> {
    let msgs = get_msgs(fields, num)?;
    Ok(msgs
        .iter()
        .map(|m| EnumLiteral {
            name: get_str(m, 1),
            value: get_var(m, 2) as u32,
        })
        .collect())
}

fn parse_signal_def(fields: &[(u32, Value<'_>)]) -> Result<SignalDef, String> {
    let decl = get_msgs(fields, 4)?.into_iter().next().unwrap_or_default();
    let decl_file_id = get_var(&decl, 1) as u32;
    let decl_line = get_var(&decl, 2) as u32;
    Ok(SignalDef {
        name: get_str(fields, 2),
        ty: get_var(fields, 3) as u32,
        decl_file_id,
        decl_line,
        direction: get_var(fields, 5) as u32,
        type_name: get_str(fields, 6),
        msb: get_var(fields, 10) as u32,
        is_signed: get_var(fields, 13) != 0,
        enum_literals: parse_enum_literals(fields, 12)?,
    })
}

fn parse_module(id: usize, fields: &[(u32, Value<'_>)]) -> Result<Module, String> {
    let mut signal_defs = Vec::new();
    for sd in get_msgs(fields, 4)? {
        signal_defs.push(parse_signal_def(&sd)?);
    }
    let children = get_packed(fields, 7)?
        .into_iter()
        .map(|x| x as u32)
        .collect();
    let def_loc = get_msgs(fields, 3)?.into_iter().next().unwrap_or_default();
    let def_file_id = get_var(&def_loc, 1) as u32;
    let def_line = get_var(&def_loc, 2) as u32;
    Ok(Module {
        id,
        name: get_str(fields, 1),
        parent: get_var(fields, 2) as u32,
        def_file_id,
        def_file: String::new(),
        def_line,
        signal_defs,
        is_instance: get_var(fields, 6) != 0,
        children,
        def_module: get_var(fields, 8) as u32,
        start_id: get_var(fields, 9) as u32,
    })
}

fn parse_type_def(fields: &[(u32, Value<'_>)]) -> Result<TypeDef, String> {
    Ok(TypeDef {
        name: get_str(fields, 1),
        ty: get_var(fields, 2) as u32,
        width: get_var(fields, 3) as u32,
        decl_line: get_var(fields, 4) as u32,
        def_line: get_var(fields, 5) as u32,
        enum_literals: parse_enum_literals(fields, 7)?,
    })
}

fn compute_module_paths(modules: &[Module]) -> Vec<String> {
    fn rec(idx: usize, modules: &[Module], memo: &mut [Option<String>]) -> String {
        if let Some(p) = &memo[idx] {
            return p.clone();
        }
        let m = &modules[idx];
        let path = if m.is_instance && m.parent != 0 {
            let parent_idx = (m.parent - 1) as usize;
            if parent_idx < modules.len() {
                format!("{}.{}", rec(parent_idx, modules, memo), m.name)
            } else {
                m.name.clone()
            }
        } else {
            m.name.clone()
        };
        memo[idx] = Some(path.clone());
        path
    }
    let mut memo: Vec<Option<String>> = vec![None; modules.len()];
    (0..modules.len())
        .map(|i| rec(i, modules, &mut memo))
        .collect()
}

fn file_line_text(file_contents: &[String], file_id: u32, line: u32) -> String {
    if file_id == 0 || line == 0 {
        return String::new();
    }
    file_contents
        .get((file_id - 1) as usize)
        .and_then(|content| content.lines().nth((line - 1) as usize))
        .unwrap_or("")
        .trim()
        .to_string()
}

fn file_path(file_paths: &[String], file_id: u32) -> String {
    if file_id == 0 {
        return String::new();
    }
    file_paths
        .get((file_id - 1) as usize)
        .cloned()
        .unwrap_or_default()
}

fn parse_kb(buf: &[u8]) -> Result<Kdb, String> {
    let kb = parse_msg(buf)?;

    let header_msg = get_msgs(&kb, 1)?.into_iter().next().unwrap_or_default();
    let header = Header {
        version: get_str(&header_msg, 1),
        project: get_str(&header_msg, 2),
        created: get_str(&header_msg, 3),
    };

    let mut file_paths = Vec::new();
    for fi in get_msgs(&kb, 2)? {
        file_paths.push(get_str(&fi, 1));
    }
    let mut file_contents = Vec::new();
    for fc in get_msgs(&kb, 3)? {
        let content = get_bytes(&fc, 1)
            .map(|b| String::from_utf8_lossy(b).into_owned())
            .unwrap_or_default();
        file_contents.push(content);
    }
    while file_paths.len() < file_contents.len() {
        file_paths.push(format!("file{}", file_paths.len() + 1));
    }

    let mut modules = Vec::new();
    for (idx, m) in get_msgs(&kb, 4)?.iter().enumerate() {
        modules.push(parse_module(idx + 1, m)?);
    }
    for m in &mut modules {
        m.def_file = file_path(&file_paths, m.def_file_id);
    }
    let module_paths = compute_module_paths(&modules);

    let mut hierarchies = Vec::new();
    for h in get_msgs(&kb, 5)? {
        let all_modules = get_packed(&h, 2)?.into_iter().map(|x| x as u32).collect();
        hierarchies.push(Hierarchy {
            top_module_id: get_var(&h, 1) as u32,
            all_modules,
        });
    }

    let mut insts = Vec::new();
    for m in get_msgs(&kb, 6)? {
        insts.push(SignalInst {
            msb: get_var(&m, 3) as u32,
            module_id: get_var(&m, 5) as u32,
            driver_start: get_var(&m, 6) as u32,
            driver_count: get_var(&m, 7) as u32,
        });
    }

    let mut pool = Vec::new();
    for d in get_msgs(&kb, 7)? {
        pool.push(DriverLoc {
            gid: get_var(&d, 1),
            line: get_var(&d, 2) as u32,
            kind: get_var(&d, 3) as u32,
            edge: get_var(&d, 4) != 0,
        });
    }

    let mut type_defs = Vec::new();
    for td in get_msgs(&kb, 8)? {
        type_defs.push(parse_type_def(&td)?);
    }

    let mut signals: Vec<Option<SignalInfo>> = vec![None; insts.len()];
    for (mi, m) in modules.iter().enumerate() {
        let def_idx = if m.is_instance {
            if m.def_module == 0 || m.def_module as usize > modules.len() {
                return Err(format!(
                    "module {} ({}) has invalid def_module {}",
                    m.id, m.name, m.def_module
                ));
            }
            (m.def_module - 1) as usize
        } else {
            mi
        };
        let def = &modules[def_idx];
        for (pos, sd) in def.signal_defs.iter().enumerate() {
            let gid = m.start_id as usize + pos;
            if gid >= insts.len() {
                return Err(format!(
                    "module {} ({}) signal {} gid {} out of range (insts={})",
                    m.id,
                    m.name,
                    sd.name,
                    gid,
                    insts.len()
                ));
            }
            if signals[gid].is_some() {
                return Err(format!("duplicate signal gid {gid}"));
            }
            let inst = &insts[gid];
            if inst.module_id != m.id as u32 {
                return Err(format!(
                    "signal gid {gid} belongs to module {} but is listed under module {}",
                    inst.module_id, m.id
                ));
            }
            if sd.msb != inst.msb {
                return Err(format!(
                    "signal gid {gid} ({}) definition width {} disagrees with instance width {}",
                    sd.name,
                    sd.msb + 1,
                    inst.msb + 1
                ));
            }
            let path = format!("{}.{}", module_paths[mi], sd.name);
            signals[gid] = Some(SignalInfo {
                gid,
                path,
                local_name: sd.name.clone(),
                width: inst.msb + 1,
                decl_file_id: sd.decl_file_id,
                decl_file: file_path(&file_paths, sd.decl_file_id),
                decl_line: sd.decl_line,
                direction: sd.direction,
                ty: sd.ty,
                type_name: sd.type_name.clone(),
                is_signed: sd.is_signed,
                enum_literals: sd.enum_literals.clone(),
                module_id: m.id,
                module_name: m.name.clone(),
                definition: def.name.clone(),
                is_instance: m.is_instance,
                drivers: Vec::new(),
                fanout: Vec::new(),
            });
        }
    }

    let mut signals: Vec<SignalInfo> = signals
        .into_iter()
        .enumerate()
        .map(|(gid, s)| s.ok_or_else(|| format!("signal gid {gid} is not covered by any module")))
        .collect::<Result<_, _>>()?;

    let mut fanout_map: HashMap<u64, Vec<FanoutRecord>> = HashMap::new();
    for gid in 0..signals.len() {
        let inst = &insts[gid];
        let start = inst.driver_start as usize;
        let count = inst.driver_count as usize;
        if start + count > pool.len() {
            return Err(format!(
                "signal gid {gid} driver slice {}..{} out of range (pool={})",
                start,
                start + count,
                pool.len()
            ));
        }
        let target_file_id = modules
            .get(signals[gid].module_id.saturating_sub(1))
            .map(|m| m.def_file_id)
            .unwrap_or(0);
        let mut drivers = Vec::with_capacity(count);
        for d in &pool[start..start + count] {
            let source_name = if d.gid == 0 {
                "CONST".to_string()
            } else if (d.gid as usize) < signals.len() {
                signals[d.gid as usize].path.clone()
            } else {
                format!("gid{}", d.gid)
            };
            let driver_file_id = if d.gid == 0 {
                target_file_id
            } else if let Some(drv_sig) = signals.get(d.gid as usize) {
                modules
                    .get(drv_sig.module_id.saturating_sub(1))
                    .map(|m| m.def_file_id)
                    .unwrap_or(target_file_id)
            } else {
                target_file_id
            };
            let driver_file_path = file_path(&file_paths, driver_file_id);
            let line_text = file_line_text(&file_contents, driver_file_id, d.line);
            drivers.push(DriverRecord {
                source_gid: d.gid,
                source_name: source_name.clone(),
                kind: d.kind,
                edge: d.edge,
                file_id: driver_file_id,
                file_path: driver_file_path.clone(),
                line: d.line,
                line_text: line_text.clone(),
            });
            if d.gid != 0 && (d.gid as usize) < signals.len() {
                fanout_map.entry(d.gid).or_default().push(FanoutRecord {
                    target_gid: gid,
                    target_name: signals[gid].path.clone(),
                    kind: d.kind,
                    edge: d.edge,
                    file_id: driver_file_id,
                    file_path: driver_file_path,
                    line: d.line,
                    line_text,
                });
            }
        }
        signals[gid].drivers = drivers;
    }
    for (source_gid, records) in fanout_map {
        if let Some(sig) = signals.get_mut(source_gid as usize) {
            sig.fanout = records;
        }
    }

    let mut signals_by_path = HashMap::new();
    let mut signals_by_module_local = HashMap::new();
    for (gid, sig) in signals.iter().enumerate() {
        signals_by_path.insert(sig.path.clone(), gid);
        signals_by_module_local.insert((sig.module_id, sig.local_name.clone()), gid);
    }

    Ok(Kdb {
        header,
        modules,
        hierarchies,
        signals,
        type_defs,
        signals_by_path,
        signals_by_module_local,
        module_paths,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    struct Msg(Vec<u8>);

    impl Msg {
        fn new() -> Self {
            Msg(Vec::new())
        }
        fn raw_varint(&mut self, mut v: u64) -> &mut Self {
            loop {
                let mut b = (v & 0x7f) as u8;
                v >>= 7;
                if v != 0 {
                    b |= 0x80;
                }
                self.0.push(b);
                if v == 0 {
                    break;
                }
            }
            self
        }
        fn key(&mut self, field: u32, wire: u8) -> &mut Self {
            self.raw_varint(((field as u64) << 3) | wire as u64)
        }
        fn varint(&mut self, field: u32, v: u64) -> &mut Self {
            self.key(field, 0).raw_varint(v)
        }
        fn bytes(&mut self, field: u32, data: &[u8]) -> &mut Self {
            self.key(field, 2).raw_varint(data.len() as u64);
            self.0.extend_from_slice(data);
            self
        }
        fn str(&mut self, field: u32, s: &str) -> &mut Self {
            self.bytes(field, s.as_bytes())
        }
        fn msg(&mut self, field: u32, m: &Msg) -> &mut Self {
            self.bytes(field, &m.0)
        }
        fn packed(&mut self, field: u32, values: &[u64]) -> &mut Self {
            let mut b = Msg::new();
            for v in values {
                b.raw_varint(*v);
            }
            self.bytes(field, &b.0)
        }
    }

    fn enum_lit(name: &str, value: u32) -> Msg {
        let mut m = Msg::new();
        m.str(1, name).varint(2, value as u64);
        m
    }

    fn signal_def(name: &str, ty: u32, msb: u32, direction: u32, type_name: &str) -> Msg {
        let mut m = Msg::new();
        let mut decl = Msg::new();
        decl.varint(1, 1).varint(2, 7);
        m.str(2, name)
            .varint(3, ty as u64)
            .msg(4, &decl)
            .varint(5, direction as u64)
            .str(6, type_name)
            .varint(10, msb as u64);
        if ty == 12 {
            m.msg(12, &enum_lit("X", 0));
            m.msg(12, &enum_lit("Y", 1));
        }
        m
    }

    fn module(
        name: &str,
        parent: u32,
        is_instance: bool,
        def_module: u32,
        start_id: u32,
        children: &[u64],
        defs: &[Msg],
    ) -> Msg {
        let mut m = Msg::new();
        let mut defloc = Msg::new();
        defloc.varint(1, 1).varint(2, 3);
        m.str(1, name).varint(2, parent as u64).msg(3, &defloc);
        for d in defs {
            m.msg(4, d);
        }
        m.varint(6, is_instance as u64)
            .packed(7, children)
            .varint(8, def_module as u64)
            .varint(9, start_id as u64);
        m
    }

    fn inst(msb: u32, module_id: u32, driver_start: u32, driver_count: u32) -> Msg {
        let mut m = Msg::new();
        m.varint(3, msb as u64)
            .varint(5, module_id as u64)
            .varint(6, driver_start as u64)
            .varint(7, driver_count as u64);
        m
    }

    fn driver(gid: u64, line: u32, kind: u32, edge: bool) -> Msg {
        let mut m = Msg::new();
        m.varint(1, gid)
            .varint(2, line as u64)
            .varint(3, kind as u64)
            .varint(4, edge as u64);
        m
    }

    fn minimal_kdb_bytes() -> Vec<u8> {
        let mut kb = Msg::new();
        let mut header = Msg::new();
        header.str(1, "1.0").str(2, "test").str(3, "0");
        kb.msg(1, &header);
        let mut fi = Msg::new();
        fi.str(1, "test.sv").varint(2, 3).packed(3, &[0]);
        kb.msg(2, &fi);
        let mut fc = Msg::new();
        fc.bytes(1, b"line1\nline2\nline3\n");
        kb.msg(3, &fc);

        let defs = vec![
            signal_def("a", 3, 0, 0, ""),
            signal_def("b", 3, 7, 0, ""),
            signal_def("e", 12, 1, 0, "__ratchet_enum_0"),
        ];
        let def = module("work@Top", 0, false, 0, 0, &[], &defs);
        let top = module("TOP", 0, true, 1, 3, &[3], &[]);
        let sub = module("sub", 2, true, 1, 6, &[], &[]);
        kb.msg(4, &def);
        kb.msg(4, &top);
        kb.msg(4, &sub);

        let mut hier = Msg::new();
        hier.varint(1, 2).packed(2, &[1, 2, 3]);
        kb.msg(5, &hier);

        kb.msg(6, &inst(0, 1, 0, 0));
        kb.msg(6, &inst(7, 1, 0, 0));
        kb.msg(6, &inst(1, 1, 0, 0));
        kb.msg(6, &inst(0, 2, 0, 0));
        kb.msg(6, &inst(7, 2, 0, 1));
        kb.msg(6, &inst(1, 2, 1, 1));
        kb.msg(6, &inst(0, 3, 2, 1));
        kb.msg(6, &inst(7, 3, 3, 1));
        kb.msg(6, &inst(1, 3, 4, 0));

        kb.msg(7, &driver(3, 1, 1, false));
        kb.msg(7, &driver(0, 2, 0, false));
        kb.msg(7, &driver(4, 2, 2, true));
        kb.msg(7, &driver(6, 3, 4, false));

        let mut td = Msg::new();
        td.str(1, "__ratchet_enum_0")
            .varint(2, 12)
            .varint(3, 2)
            .varint(4, 1)
            .varint(5, 1)
            .msg(7, &enum_lit("X", 0))
            .msg(7, &enum_lit("Y", 1));
        kb.msg(8, &td);

        let payload = kb.0;
        let frame = zstd::stream::encode_all(Cursor::new(&payload), 0).expect("zstd encode");
        let mut out = Vec::new();
        out.extend_from_slice(b"CWDK");
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(&frame);
        out
    }

    fn write_temp(name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let path =
            std::env::temp_dir().join(format!("wellen-cli-kdb-test-{}-{name}", std::process::id()));
        std::fs::write(&path, bytes).expect("write temp kdb");
        path
    }

    fn merged_kdb_bytes() -> Vec<u8> {
        let mut kb = Msg::new();
        let mut header = Msg::new();
        header.str(1, "1.0").str(2, "merge").str(3, "0");
        kb.msg(1, &header);
        let mut fi = Msg::new();
        fi.str(1, "merge.sv").varint(2, 2).packed(3, &[0]);
        kb.msg(2, &fi);
        let mut fc = Msg::new();
        fc.bytes(1, b"line1\nline2\n");
        kb.msg(3, &fc);

        let defs = vec![
            signal_def("a", 3, 0, 0, ""),
            signal_def("b", 3, 0, 0, ""),
            signal_def("c", 3, 0, 0, ""),
        ];
        let def = module("work@Top", 0, false, 0, 0, &[], &defs);
        let top = module("TOP", 0, true, 1, 3, &[], &[]);
        kb.msg(4, &def);
        kb.msg(4, &top);

        let mut hier = Msg::new();
        hier.varint(1, 2).packed(2, &[1, 2]);
        kb.msg(5, &hier);

        kb.msg(6, &inst(0, 1, 0, 0));
        kb.msg(6, &inst(0, 1, 0, 1));
        kb.msg(6, &inst(0, 1, 1, 1));
        kb.msg(6, &inst(0, 2, 2, 0));
        kb.msg(6, &inst(0, 2, 2, 0));
        kb.msg(6, &inst(0, 2, 2, 0));

        kb.msg(7, &driver(2, 2, 1, false));
        kb.msg(7, &driver(1, 1, 1, false));

        let payload = kb.0;
        let frame = zstd::stream::encode_all(Cursor::new(&payload), 0).expect("zstd encode");
        let mut out = Vec::new();
        out.extend_from_slice(b"CWDK");
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(&frame);
        out
    }

    #[test]
    fn merges_definition_drivers_and_builds_cone() {
        let path = write_temp("merge.kdb", &merged_kdb_bytes());
        let kdb = Kdb::read(&path).expect("read kdb");
        let _ = std::fs::remove_file(&path);

        assert!(kdb.has_definition_drivers());
        let c = kdb.find_signal("TOP.c").expect("TOP.c");
        let b = kdb.find_signal("TOP.b").expect("TOP.b");
        assert_eq!(c.drivers.len(), 0);
        assert_eq!(b.drivers.len(), 0);

        let c_drivers = kdb.effective_drivers(c.gid);
        assert_eq!(c_drivers.len(), 1);
        assert_eq!(c_drivers[0].source_gid, b.gid as u64);
        assert_eq!(c_drivers[0].source_name, "TOP.b");
        assert_eq!(c_drivers[0].kind, 1);
        assert_eq!(c_drivers[0].file_path, "merge.sv");
        assert_eq!(c_drivers[0].line, 1);
        assert_eq!(c_drivers[0].line_text, "line1");

        let b_drivers = kdb.effective_drivers(b.gid);
        assert_eq!(b_drivers.len(), 1);
        assert_eq!(b_drivers[0].source_gid, c.gid as u64);
        assert_eq!(b_drivers[0].source_name, "TOP.c");
        assert_eq!(b_drivers[0].line, 2);

        let b_fanout = kdb.effective_fanout(b.gid);
        assert_eq!(b_fanout.len(), 1);
        assert_eq!(b_fanout[0].target_gid, c.gid);
        assert_eq!(b_fanout[0].target_name, "TOP.c");

        let cone = kdb.driver_cone(c.gid, 8, 100, 16, false).expect("cone");
        assert_eq!(cone.nodes.len(), 2);
        assert_eq!(cone.edges.len(), 2);
        assert_eq!(cone.cycles.len(), 1);
        assert_eq!(cone.cycles[0], vec![b.gid, c.gid, b.gid]);
        assert_eq!(cone.edges[0].file_path, "merge.sv");
        assert_eq!(cone.edges[0].line, 1);
        assert_eq!(cone.edges[0].line_text, "line1");
        assert!(!cone.truncated);
        assert!(!cone.cycles_truncated);
        assert!(!cone.comb_only);

        let graph = crate::trace::TraceGraph::from_kdb(&kdb);
        let path =
            crate::trace::trace_path(&graph, c.gid, b.gid, crate::trace::TraceOptions::default());
        assert!(path.found);
        assert_eq!(path.path.len(), 2);
        assert_eq!(path.path[0].gid, c.gid);
        assert_eq!(path.path[1].gid, b.gid);
        assert_eq!(path.path[1].line, 2);
        assert_eq!(path.path[1].file_path, "merge.sv");
    }

    #[test]
    fn parses_minimal_kdb() {
        let bytes = minimal_kdb_bytes();
        let path = write_temp("minimal.kdb", &bytes);
        assert!(is_kdb(&path));
        let kdb = Kdb::read(&path).expect("read kdb");
        let _ = std::fs::remove_file(&path);

        assert_eq!(kdb.header.version, "1.0");
        assert_eq!(kdb.header.project, "test");
        assert_eq!(kdb.modules.len(), 3);
        assert_eq!(kdb.modules[0].def_file, "test.sv");
        assert_eq!(kdb.modules[0].def_file_id, 1);
        assert_eq!(kdb.modules[0].def_line, 3);
        assert_eq!(kdb.module_paths, vec!["work@Top", "TOP", "TOP.sub"]);
        assert_eq!(kdb.signals.len(), 9);
        assert_eq!(kdb.instance_signal_count(), 6);

        let a = kdb.find_signal("TOP.a").expect("TOP.a");
        assert_eq!(a.width, 1);
        assert_eq!(a.decl_file, "test.sv");
        assert_eq!(a.decl_file_id, 1);
        assert_eq!(a.decl_line, 7);
        assert_eq!(a.origin(), "field");
        assert_eq!(a.drivers.len(), 0);
        assert_eq!(a.fanout.len(), 1);
        assert_eq!(a.fanout[0].target_name, "TOP.b");
        assert_eq!(a.fanout[0].kind, 1);

        let b = kdb.find_signal("b").expect("TOP.b via fallback");
        assert_eq!(b.path, "TOP.b");
        assert_eq!(b.width, 8);
        assert_eq!(b.drivers.len(), 1);
        assert_eq!(b.drivers[0].source_name, "TOP.a");
        assert_eq!(b.drivers[0].kind, 1);
        assert_eq!(b.drivers[0].file_id, 1);
        assert_eq!(b.drivers[0].file_path, "test.sv");
        assert_eq!(b.drivers[0].line, 1);
        assert_eq!(b.drivers[0].line_text, "line1");

        let e = kdb.find_signal("TOP.e").expect("TOP.e");
        assert_eq!(e.type_display(), "__ratchet_enum_0");
        assert_eq!(e.enum_literals.len(), 2);
        assert_eq!(e.enum_literals[1].name, "Y");

        let sub_a = kdb.find_signal("TOP.sub.a").expect("TOP.sub.a");
        assert_eq!(sub_a.drivers.len(), 1);
        assert_eq!(sub_a.drivers[0].source_name, "TOP.b");
        assert_eq!(sub_a.drivers[0].kind, 2);
        assert!(sub_a.drivers[0].edge);
        assert_eq!(sub_a.drivers[0].file_path, "test.sv");
        assert_eq!(sub_a.drivers[0].line_text, "line2");

        let sub_b = kdb.find_signal("TOP.sub.b").expect("TOP.sub.b");
        assert_eq!(sub_b.drivers[0].source_name, "TOP.sub.a");
        assert_eq!(sub_b.drivers[0].kind, 4);

        let scopes = kdb.instance_scopes();
        assert_eq!(scopes.len(), 2);
        assert_eq!(scopes[0].path, "TOP");
        assert_eq!(scopes[1].path, "TOP.sub");
        assert_eq!(kdb.definition_modules().len(), 1);
        assert_eq!(kdb.type_defs.len(), 1);
        assert_eq!(kdb.type_defs[0].enum_literals.len(), 2);
        assert_eq!(kdb.match_signals(&["sub".to_string()]).len(), 3);
    }
}
