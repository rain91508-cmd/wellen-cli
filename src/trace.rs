use std::collections::HashSet;

use crate::kdb::Kdb;

#[derive(Debug, Clone)]
pub struct LoadRecord {
    pub target_gid: usize,
    pub line: u32,
    pub kind: u32,
    pub edge: bool,
    pub file_id: u32,
    pub file_path: String,
    pub line_text: String,
}

#[derive(Debug, Clone)]
pub struct TraceGraph {
    pub signal_count: usize,
    pub loads: Vec<Vec<LoadRecord>>,
}

impl TraceGraph {
    pub fn from_kdb(kdb: &Kdb) -> TraceGraph {
        let n = kdb.signals.len();
        let mut loads: Vec<Vec<LoadRecord>> = vec![Vec::new(); n];
        for target_gid in 0..n {
            for d in kdb.effective_drivers(target_gid) {
                if d.source_gid == 0 || d.source_gid as usize >= n {
                    continue;
                }
                let source_gid = d.source_gid as usize;
                if loads[source_gid]
                    .iter()
                    .any(|r| r.target_gid == target_gid && r.line == d.line)
                {
                    continue;
                }
                loads[source_gid].push(LoadRecord {
                    target_gid,
                    line: d.line,
                    kind: d.kind,
                    edge: d.edge,
                    file_id: d.file_id,
                    file_path: d.file_path.clone(),
                    line_text: d.line_text.clone(),
                });
            }
        }
        TraceGraph {
            signal_count: n,
            loads,
        }
    }
}

#[derive(Debug, Clone)]
pub struct TraceHop {
    pub gid: usize,
    pub line: u32,
    pub kind: u32,
    pub edge_triggered: bool,
    pub stage: usize,
    pub sequential: bool,
    pub file_id: u32,
    pub file_path: String,
    pub line_text: String,
}

#[derive(Debug, Clone)]
pub struct BoundaryHit {
    pub gid: usize,
    pub from_gid: usize,
    pub line: u32,
    pub stage: usize,
    pub file_id: u32,
    pub file_path: String,
    pub line_text: String,
}

#[derive(Debug, Clone)]
pub struct TraceResult {
    pub found: bool,
    pub path: Vec<TraceHop>,
    pub stages_crossed: usize,
    pub explored_nodes: usize,
    pub boundary_hits: Vec<BoundaryHit>,
    pub loops: Vec<Vec<usize>>,
    pub truncated: bool,
    pub saw_kind_data: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct TraceOptions {
    pub max_stages: usize,
    pub max_loops: usize,
    pub max_explored_per_stage: usize,
}

impl Default for TraceOptions {
    fn default() -> Self {
        TraceOptions {
            max_stages: 1,
            max_loops: 8,
            max_explored_per_stage: 4_000_000,
        }
    }
}

#[derive(Debug, Clone)]
pub struct FlopLeaf {
    pub prefix: Vec<usize>,
    pub flop_gid: usize,
    pub line: u32,
    pub file_id: u32,
    pub file_path: String,
    pub line_text: String,
}

#[derive(Debug, Clone)]
pub struct AllPathsResult {
    pub paths: Vec<Vec<TraceHop>>,
    pub truncated: bool,
    pub explored_nodes: usize,
    pub flop_leaves: Vec<FlopLeaf>,
    pub saw_kind_data: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct AllPathsOptions {
    pub max_stages: usize,
    pub max_paths: usize,
    pub max_hops: usize,
    pub max_edge_visits: usize,
    pub max_flop_leaves: usize,
}

impl Default for AllPathsOptions {
    fn default() -> Self {
        AllPathsOptions {
            max_stages: 1,
            max_paths: 100,
            max_hops: 64,
            max_edge_visits: 2_000_000,
            max_flop_leaves: 1000,
        }
    }
}

#[derive(Debug, Clone)]
pub struct TrieFlopLeaf {
    pub gid: usize,
    pub line: u32,
    pub file_id: u32,
    pub file_path: String,
    pub line_text: String,
}

#[derive(Debug, Clone)]
pub struct TrieNode {
    pub gid: usize,
    pub line: u32,
    pub kind: u32,
    pub edge_triggered: bool,
    pub sequential: bool,
    pub stage: usize,
    pub file_id: u32,
    pub file_path: String,
    pub line_text: String,
    pub through: usize,
    pub ends_here: usize,
    pub children: Vec<TrieNode>,
    pub flop_leaves: Vec<TrieFlopLeaf>,
}

pub fn is_sequential(kind: u32, edge_triggered: bool) -> bool {
    kind == 2 && edge_triggered
}

fn start_hop(gid: usize) -> TraceHop {
    TraceHop {
        gid,
        line: 0,
        kind: 0,
        edge_triggered: false,
        stage: 0,
        sequential: false,
        file_id: 0,
        file_path: String::new(),
        line_text: String::new(),
    }
}

fn hop_from_load(gid: usize, rec: &LoadRecord, stage: usize, sequential: bool) -> TraceHop {
    TraceHop {
        gid,
        line: rec.line,
        kind: rec.kind,
        edge_triggered: rec.edge,
        stage,
        sequential,
        file_id: rec.file_id,
        file_path: rec.file_path.clone(),
        line_text: rec.line_text.clone(),
    }
}

pub fn trace_path(
    graph: &TraceGraph,
    from: usize,
    to: usize,
    options: TraceOptions,
) -> TraceResult {
    let max_stages = options.max_stages.max(1);
    let max_loops = options.max_loops;
    let max_explored_per_stage = options.max_explored_per_stage;
    let n = graph.signal_count;
    let mut result = TraceResult {
        found: false,
        path: Vec::new(),
        stages_crossed: 0,
        explored_nodes: 0,
        boundary_hits: Vec::new(),
        loops: Vec::new(),
        truncated: false,
        saw_kind_data: false,
    };
    if from >= n || to >= n {
        return result;
    }
    if from == to {
        result.found = true;
        result.path = vec![start_hop(from)];
        return result;
    }

    let mut visited = vec![false; n];
    let mut parent: Vec<Option<usize>> = vec![None; n];
    let mut parent_line = vec![0u32; n];
    let mut parent_kind = vec![0u32; n];
    let mut parent_edge = vec![false; n];
    let mut parent_file_id = vec![0u32; n];
    let mut parent_file_path: Vec<String> = vec![String::new(); n];
    let mut parent_line_text: Vec<String> = vec![String::new(); n];
    let mut node_stage = vec![0usize; n];

    let mut seeds: Vec<usize> = vec![from];
    visited[from] = true;
    node_stage[from] = 0;
    let mut crossed_seeds: Vec<usize> = vec![from];
    let mut found_stage: Option<usize> = None;

    'stage_loop: for stage in 0..max_stages {
        let mut queue: Vec<usize> = seeds.clone();
        let mut q_head = 0usize;
        let mut stage_boundary: Vec<BoundaryHit> = Vec::new();
        let mut stage_boundary_seen: HashSet<usize> = HashSet::new();
        let mut explored_this_stage = 0usize;

        while q_head < queue.len() {
            let u = queue[q_head];
            q_head += 1;
            explored_this_stage += 1;
            if explored_this_stage > max_explored_per_stage {
                result.truncated = true;
                result.explored_nodes += explored_this_stage;
                break 'stage_loop;
            }
            for rec in &graph.loads[u] {
                let v = rec.target_gid;
                if rec.kind != 0 {
                    result.saw_kind_data = true;
                }
                if is_sequential(rec.kind, rec.edge) {
                    if v == to && stage + 1 < max_stages {
                        parent[v] = Some(u);
                        parent_line[v] = rec.line;
                        parent_kind[v] = rec.kind;
                        parent_edge[v] = true;
                        parent_file_id[v] = rec.file_id;
                        parent_file_path[v] = rec.file_path.clone();
                        parent_line_text[v] = rec.line_text.clone();
                        node_stage[v] = stage + 1;
                        visited[v] = true;
                        found_stage = Some(stage + 1);
                        result.explored_nodes += explored_this_stage;
                        break 'stage_loop;
                    }
                    if !visited[v] && stage_boundary_seen.insert(v) {
                        stage_boundary.push(BoundaryHit {
                            gid: v,
                            from_gid: u,
                            line: rec.line,
                            stage,
                            file_id: rec.file_id,
                            file_path: rec.file_path.clone(),
                            line_text: rec.line_text.clone(),
                        });
                    }
                    continue;
                }
                if visited[v] {
                    continue;
                }
                visited[v] = true;
                parent[v] = Some(u);
                parent_line[v] = rec.line;
                parent_kind[v] = rec.kind;
                parent_edge[v] = rec.edge;
                parent_file_id[v] = rec.file_id;
                parent_file_path[v] = rec.file_path.clone();
                parent_line_text[v] = rec.line_text.clone();
                node_stage[v] = stage;
                if v == to {
                    found_stage = Some(stage);
                    result.explored_nodes += explored_this_stage;
                    break 'stage_loop;
                }
                queue.push(v);
            }
        }
        result.explored_nodes += explored_this_stage;

        if stage + 1 >= max_stages {
            result.boundary_hits = stage_boundary;
            break;
        }
        let mut next_seeds = Vec::new();
        for hit in &stage_boundary {
            if visited[hit.gid] {
                continue;
            }
            visited[hit.gid] = true;
            parent[hit.gid] = Some(hit.from_gid);
            parent_line[hit.gid] = hit.line;
            parent_kind[hit.gid] = 2;
            parent_edge[hit.gid] = true;
            parent_file_id[hit.gid] = hit.file_id;
            parent_file_path[hit.gid] = hit.file_path.clone();
            parent_line_text[hit.gid] = hit.line_text.clone();
            node_stage[hit.gid] = stage + 1;
            next_seeds.push(hit.gid);
            crossed_seeds.push(hit.gid);
        }
        result.boundary_hits = stage_boundary;
        if next_seeds.is_empty() {
            break;
        }
        seeds = next_seeds;
    }

    if let Some(found_stage) = found_stage {
        result.found = true;
        result.stages_crossed = found_stage;
        let mut hops = Vec::new();
        let mut cur = to;
        loop {
            let is_start = cur == from;
            hops.push(TraceHop {
                gid: cur,
                line: if is_start { 0 } else { parent_line[cur] },
                kind: if is_start { 0 } else { parent_kind[cur] },
                edge_triggered: if is_start { false } else { parent_edge[cur] },
                stage: node_stage[cur],
                sequential: !is_start && is_sequential(parent_kind[cur], parent_edge[cur]),
                file_id: if is_start { 0 } else { parent_file_id[cur] },
                file_path: if is_start {
                    String::new()
                } else {
                    parent_file_path[cur].clone()
                },
                line_text: if is_start {
                    String::new()
                } else {
                    parent_line_text[cur].clone()
                },
            });
            if is_start {
                break;
            }
            cur = match parent[cur] {
                Some(p) => p,
                None => break,
            };
        }
        hops.reverse();
        result.path = hops;
    }

    let mut color = vec![0u8; n];
    let mut dfs_parent: Vec<Option<usize>> = vec![None; n];
    let mut seen_cycles: HashSet<Vec<usize>> = HashSet::new();
    let mut stack: Vec<(usize, usize)> = Vec::new();

    for seed in &crossed_seeds {
        if color[*seed] != 0 {
            continue;
        }
        color[*seed] = 1;
        stack.push((*seed, 0));
        while let Some(&(u, next_idx)) = stack.last() {
            let loads = &graph.loads[u];
            if next_idx >= loads.len() {
                color[u] = 2;
                stack.pop();
                continue;
            }
            if let Some(last) = stack.last_mut() {
                last.1 += 1;
            }
            let rec = &loads[next_idx];
            let v = rec.target_gid;
            if is_sequential(rec.kind, rec.edge) {
                continue;
            }
            if color[v] == 1 {
                let mut chain = Vec::new();
                let mut cur = Some(u);
                while let Some(c) = cur {
                    if c == v {
                        break;
                    }
                    chain.push(c);
                    cur = dfs_parent[c];
                }
                if cur == Some(v) {
                    chain.reverse();
                    let mut full = vec![v];
                    full.extend(chain);
                    let mut key = full.clone();
                    key.sort_unstable();
                    if seen_cycles.insert(key) {
                        if result.loops.len() < max_loops {
                            result.loops.push(full);
                        } else {
                            result.truncated = true;
                        }
                    }
                }
                continue;
            }
            if color[v] == 2 {
                continue;
            }
            color[v] = 1;
            dfs_parent[v] = Some(u);
            stack.push((v, 0));
        }
    }

    result
}

struct AllPathsFrame {
    node: usize,
    next_edge: usize,
    stage: usize,
    seen_targets: HashSet<usize>,
}

pub fn trace_all_paths(
    graph: &TraceGraph,
    from: usize,
    to: usize,
    options: AllPathsOptions,
) -> AllPathsResult {
    let max_stages = options.max_stages.max(1);
    let max_paths = options.max_paths;
    let max_hops = options.max_hops;
    let max_edge_visits = options.max_edge_visits;
    let max_flop_leaves = options.max_flop_leaves;
    let n = graph.signal_count;
    let mut result = AllPathsResult {
        paths: Vec::new(),
        truncated: false,
        explored_nodes: 0,
        flop_leaves: Vec::new(),
        saw_kind_data: false,
    };
    if from >= n || to >= n {
        return result;
    }
    if from == to {
        result.paths = vec![vec![start_hop(from)]];
        return result;
    }

    let mut on_path = vec![false; n];
    let mut ever_entered = vec![false; n];
    let mut hop_stack: Vec<TraceHop> = vec![start_hop(from)];
    let mut flop_keys: HashSet<(Vec<usize>, usize)> = HashSet::new();
    let mut edge_visits = 0usize;
    let mut aborted = false;
    let mut stack: Vec<AllPathsFrame> = vec![AllPathsFrame {
        node: from,
        next_edge: 0,
        stage: 0,
        seen_targets: HashSet::new(),
    }];
    on_path[from] = true;
    ever_entered[from] = true;
    result.explored_nodes = 1;

    while !stack.is_empty() && !aborted {
        let frame_idx = stack.len() - 1;
        let u = stack[frame_idx].node;
        let next_edge = stack[frame_idx].next_edge;
        let loads = &graph.loads[u];
        if next_edge >= loads.len() {
            stack.pop();
            hop_stack.pop();
            on_path[u] = false;
            continue;
        }
        stack[frame_idx].next_edge += 1;
        edge_visits += 1;
        if edge_visits > max_edge_visits {
            result.truncated = true;
            break;
        }
        let rec = &loads[next_edge];
        let v = rec.target_gid;
        if stack[frame_idx].seen_targets.contains(&v) {
            continue;
        }
        stack[frame_idx].seen_targets.insert(v);
        if rec.kind != 0 {
            result.saw_kind_data = true;
        }
        let seq = is_sequential(rec.kind, rec.edge);
        let frame_stage = stack[frame_idx].stage;
        if seq && frame_stage + 1 >= max_stages {
            if result.flop_leaves.len() < max_flop_leaves {
                let prefix: Vec<usize> = hop_stack.iter().map(|h| h.gid).collect();
                let key = (prefix.clone(), v);
                if flop_keys.insert(key) {
                    result.flop_leaves.push(FlopLeaf {
                        prefix,
                        flop_gid: v,
                        line: rec.line,
                        file_id: rec.file_id,
                        file_path: rec.file_path.clone(),
                        line_text: rec.line_text.clone(),
                    });
                }
            } else {
                result.truncated = true;
            }
            continue;
        }
        if on_path[v] {
            continue;
        }
        let depth = hop_stack.len();
        if depth > max_hops {
            result.truncated = true;
            continue;
        }
        let next_stage = if seq { frame_stage + 1 } else { frame_stage };
        let hop = hop_from_load(v, rec, next_stage, seq);
        if v == to {
            let mut path = hop_stack.clone();
            path.push(hop);
            result.paths.push(path);
            if result.paths.len() >= max_paths {
                result.truncated = true;
                aborted = true;
            }
            continue;
        }
        if !ever_entered[v] {
            ever_entered[v] = true;
            result.explored_nodes += 1;
        }
        on_path[v] = true;
        hop_stack.push(hop);
        stack.push(AllPathsFrame {
            node: v,
            next_edge: 0,
            stage: next_stage,
            seen_targets: HashSet::new(),
        });
    }

    result
}

fn trie_node_from_hop(hop: &TraceHop) -> TrieNode {
    TrieNode {
        gid: hop.gid,
        line: hop.line,
        kind: hop.kind,
        edge_triggered: hop.edge_triggered,
        sequential: hop.sequential,
        stage: hop.stage,
        file_id: hop.file_id,
        file_path: hop.file_path.clone(),
        line_text: hop.line_text.clone(),
        through: 0,
        ends_here: 0,
        children: Vec::new(),
        flop_leaves: Vec::new(),
    }
}

fn sort_trie(node: &mut TrieNode) {
    node.children.sort_by(|a, b| b.through.cmp(&a.through));
    for child in &mut node.children {
        sort_trie(child);
    }
}

pub fn build_path_trie(paths: &[Vec<TraceHop>], flop_leaves: &[FlopLeaf]) -> Option<TrieNode> {
    if paths.is_empty() && flop_leaves.is_empty() {
        return None;
    }
    let mut root: Option<TrieNode> = None;
    for path in paths {
        if path.is_empty() {
            continue;
        }
        if root.is_none() {
            root = Some(trie_node_from_hop(&path[0]));
        }
        let root_node = root.as_mut().unwrap();
        root_node.through += 1;
        let mut node = root_node;
        for hop in &path[1..] {
            let child_idx = match node.children.iter().position(|c| c.gid == hop.gid) {
                Some(i) => i,
                None => {
                    node.children.push(trie_node_from_hop(hop));
                    node.children.len() - 1
                }
            };
            node = &mut node.children[child_idx];
            node.through += 1;
        }
        node.ends_here += 1;
    }
    for leaf in flop_leaves {
        if leaf.prefix.is_empty() {
            continue;
        }
        let hops: Vec<TraceHop> = leaf.prefix.iter().map(|&gid| start_hop(gid)).collect();
        if root.is_none() {
            root = Some(trie_node_from_hop(&hops[0]));
        }
        let root_node = root.as_mut().unwrap();
        let mut node = root_node;
        for hop in &hops[1..] {
            let child_idx = match node.children.iter().position(|c| c.gid == hop.gid) {
                Some(i) => i,
                None => {
                    node.children.push(trie_node_from_hop(hop));
                    node.children.len() - 1
                }
            };
            node = &mut node.children[child_idx];
        }
        if !node.flop_leaves.iter().any(|f| f.gid == leaf.flop_gid) {
            node.flop_leaves.push(TrieFlopLeaf {
                gid: leaf.flop_gid,
                line: leaf.line,
                file_id: leaf.file_id,
                file_path: leaf.file_path.clone(),
                line_text: leaf.line_text.clone(),
            });
        }
    }
    if let Some(mut root_node) = root {
        sort_trie(&mut root_node);
        Some(root_node)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(target_gid: usize, line: u32, kind: u32, edge: bool) -> LoadRecord {
        LoadRecord {
            target_gid,
            line,
            kind,
            edge,
            file_id: 1,
            file_path: "test.sv".to_string(),
            line_text: format!("line{line}"),
        }
    }

    fn graph(loads: Vec<Vec<LoadRecord>>) -> TraceGraph {
        TraceGraph {
            signal_count: loads.len(),
            loads,
        }
    }

    #[test]
    fn shortest_path_and_all_paths() {
        // 0 -> 1 -> 3, 0 -> 2 -> 3
        let g = graph(vec![
            vec![rec(1, 1, 1, false), rec(2, 2, 1, false)],
            vec![rec(3, 3, 1, false)],
            vec![rec(3, 4, 1, false)],
            vec![],
        ]);
        let shortest = trace_path(&g, 0, 3, TraceOptions::default());
        assert!(shortest.found);
        assert_eq!(shortest.path.len(), 3);
        assert_eq!(shortest.path[0].gid, 0);
        assert_eq!(shortest.path[1].gid, 1);
        assert_eq!(shortest.path[2].gid, 3);
        assert_eq!(shortest.path[2].line, 3);
        assert_eq!(shortest.path[2].file_path, "test.sv");
        assert_eq!(shortest.stages_crossed, 0);

        let all = trace_all_paths(&g, 0, 3, AllPathsOptions::default());
        assert_eq!(all.paths.len(), 2);
        assert!(all.paths.iter().any(|p| p[1].gid == 1));
        assert!(all.paths.iter().any(|p| p[1].gid == 2));
        let trie = build_path_trie(&all.paths, &all.flop_leaves).expect("trie");
        assert_eq!(trie.gid, 0);
        assert_eq!(trie.through, 2);
        assert_eq!(trie.children.len(), 2);
    }

    #[test]
    fn stage_limit_and_flop_leaves() {
        // 0 -> 1 (comb), 1 -> 2 (sequential), 2 -> 3 (comb)
        let g = graph(vec![
            vec![rec(1, 1, 1, false)],
            vec![rec(2, 2, 2, true)],
            vec![rec(3, 3, 1, false)],
            vec![],
        ]);
        let one_stage = trace_path(&g, 0, 3, TraceOptions::default());
        assert!(!one_stage.found);
        assert_eq!(one_stage.boundary_hits.len(), 1);
        assert_eq!(one_stage.boundary_hits[0].gid, 2);
        assert_eq!(one_stage.boundary_hits[0].from_gid, 1);

        let two_stage = trace_path(
            &g,
            0,
            3,
            TraceOptions {
                max_stages: 2,
                ..TraceOptions::default()
            },
        );
        assert!(two_stage.found);
        assert_eq!(two_stage.stages_crossed, 1);
        assert_eq!(two_stage.path.len(), 4);
        assert!(two_stage.path[2].sequential);
        assert_eq!(two_stage.path[2].stage, 1);

        let all = trace_all_paths(&g, 0, 3, AllPathsOptions::default());
        assert_eq!(all.paths.len(), 0);
        assert_eq!(all.flop_leaves.len(), 1);
        assert_eq!(all.flop_leaves[0].flop_gid, 2);
        let trie = build_path_trie(&all.paths, &all.flop_leaves).expect("trie");
        assert_eq!(trie.gid, 0);
        assert_eq!(trie.children[0].gid, 1);
        assert_eq!(trie.children[0].flop_leaves[0].gid, 2);
    }

    #[test]
    fn detects_combinational_loop() {
        // 0 -> 1 -> 2 -> 1 (loop), 2 -> 3 target
        let g = graph(vec![
            vec![rec(1, 1, 1, false)],
            vec![rec(2, 2, 1, false)],
            vec![rec(1, 3, 1, false), rec(3, 4, 1, false)],
            vec![],
        ]);
        let r = trace_path(&g, 0, 3, TraceOptions::default());
        assert!(r.found);
        assert_eq!(r.loops.len(), 1);
        assert_eq!(r.loops[0], vec![1, 2]);
    }
}
