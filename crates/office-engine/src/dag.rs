//! Task-graph and collaboration-topology checks (TC-DAG-01, TC-DAG-04).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use office_protocol::{
    CollaborationTopology, PREVIOUS_SENDER, ROUTE_DONE, Task, TaskStatus, is_ceo_target,
};

/// A dependency cycle among `(id, depends_on)` pairs, if any.
pub fn find_cycle(nodes: &[(String, Vec<String>)]) -> Option<Vec<String>> {
    let edges: HashMap<&str, &Vec<String>> =
        nodes.iter().map(|(id, deps)| (id.as_str(), deps)).collect();
    #[derive(Clone, Copy, PartialEq)]
    enum Mark {
        New,
        Active,
        Done,
    }
    let mut marks: HashMap<&str, Mark> = nodes
        .iter()
        .map(|(id, _)| (id.as_str(), Mark::New))
        .collect();
    fn visit<'a>(
        id: &'a str,
        edges: &HashMap<&'a str, &'a Vec<String>>,
        marks: &mut HashMap<&'a str, Mark>,
        stack: &mut Vec<&'a str>,
    ) -> Option<Vec<String>> {
        marks.insert(id, Mark::Active);
        stack.push(id);
        if let Some(deps) = edges.get(id) {
            for dep in deps.iter() {
                match marks.get(dep.as_str()).copied() {
                    Some(Mark::Active) => {
                        let start = stack.iter().position(|s| *s == dep.as_str()).unwrap_or(0);
                        let mut cycle: Vec<String> =
                            stack[start..].iter().map(|s| (*s).to_owned()).collect();
                        cycle.push(dep.clone());
                        return Some(cycle);
                    }
                    Some(Mark::New) => {
                        if let Some(c) = visit(dep.as_str(), edges, marks, stack) {
                            return Some(c);
                        }
                    }
                    _ => {}
                }
            }
        }
        stack.pop();
        marks.insert(id, Mark::Done);
        None
    }
    let ids: Vec<&str> = nodes.iter().map(|(id, _)| id.as_str()).collect();
    for id in ids {
        if marks.get(id) == Some(&Mark::New) {
            let mut stack = Vec::new();
            if let Some(c) = visit(id, &edges, &mut marks, &mut stack) {
                return Some(c);
            }
        }
    }
    None
}

/// All dependencies of `task` are `DONE`.
pub fn deps_done(task: &Task, tasks: &BTreeMap<String, Task>) -> bool {
    task.depends_on
        .iter()
        .all(|d| tasks.get(d).is_none_or(|t| t.status == TaskStatus::Done))
}

/// Result of a topology check.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TopologyCheck {
    /// Roles of an unguarded cycle (routes that can never leave it), empty when valid.
    pub cycle: Vec<String>,
    /// Route targets no current agent fills.
    pub unfilled: Vec<String>,
}

/// Checks the team's routing graph (TC-DAG-04): a cycle is allowed only when some role in it
/// has a route that leaves it (to another role, `DONE` or the CEO). `$PREVIOUS_SENDER` edges
/// are rework loops bounded by `max_rework_cycles` and do not count as edges here.
pub fn validate_topology(team: &[(String, &CollaborationTopology)]) -> TopologyCheck {
    let roles: BTreeSet<&str> = team.iter().map(|(r, _)| r.as_str()).collect();
    let mut edges: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    let mut exits: BTreeMap<&str, bool> = BTreeMap::new();
    let mut unfilled = BTreeSet::new();
    for (role, topo) in team {
        let entry = edges.entry(role.as_str()).or_default();
        for route in &topo.hands_off_to {
            let target = route.target_role.as_str();
            if target == PREVIOUS_SENDER {
                continue;
            }
            if target.eq_ignore_ascii_case(ROUTE_DONE)
                || is_ceo_target(target)
                || route.require_human_gate
            {
                exits.insert(role.as_str(), true);
                continue;
            }
            if !roles.contains(target) {
                unfilled.insert(target.to_owned());
                exits.insert(role.as_str(), true);
                continue;
            }
            entry.insert(target);
        }
    }
    // Tarjan's strongly connected components.
    struct Tarjan<'a> {
        index: usize,
        indices: BTreeMap<&'a str, usize>,
        low: BTreeMap<&'a str, usize>,
        stack: Vec<&'a str>,
        on_stack: BTreeSet<&'a str>,
        sccs: Vec<Vec<&'a str>>,
    }
    fn strong<'a>(v: &'a str, edges: &BTreeMap<&'a str, BTreeSet<&'a str>>, t: &mut Tarjan<'a>) {
        t.indices.insert(v, t.index);
        t.low.insert(v, t.index);
        t.index += 1;
        t.stack.push(v);
        t.on_stack.insert(v);
        if let Some(targets) = edges.get(v) {
            for &w in targets {
                if !t.indices.contains_key(w) {
                    strong(w, edges, t);
                    let lw = t.low[w];
                    let lv = t.low[v];
                    t.low.insert(v, lv.min(lw));
                } else if t.on_stack.contains(w) {
                    let iw = t.indices[w];
                    let lv = t.low[v];
                    t.low.insert(v, lv.min(iw));
                }
            }
        }
        if t.low[v] == t.indices[v] {
            let mut scc = Vec::new();
            while let Some(w) = t.stack.pop() {
                t.on_stack.remove(w);
                scc.push(w);
                if w == v {
                    break;
                }
            }
            t.sccs.push(scc);
        }
    }
    let mut t = Tarjan {
        index: 0,
        indices: BTreeMap::new(),
        low: BTreeMap::new(),
        stack: Vec::new(),
        on_stack: BTreeSet::new(),
        sccs: Vec::new(),
    };
    for &role in &roles {
        if !t.indices.contains_key(role) {
            strong(role, &edges, &mut t);
        }
    }
    for scc in &t.sccs {
        let members: BTreeSet<&str> = scc.iter().copied().collect();
        let is_cycle = scc.len() > 1 || edges.get(scc[0]).is_some_and(|e| e.contains(scc[0]));
        if !is_cycle {
            continue;
        }
        let can_leave = scc.iter().any(|r| {
            exits.get(r).copied().unwrap_or(false)
                || edges
                    .get(r)
                    .is_some_and(|targets| targets.iter().any(|x| !members.contains(x)))
        });
        if !can_leave {
            let mut cycle: Vec<String> = scc.iter().rev().map(|s| (*s).to_owned()).collect();
            cycle.push(cycle[0].clone());
            return TopologyCheck {
                cycle,
                unfilled: unfilled.into_iter().collect(),
            };
        }
    }
    TopologyCheck {
        cycle: Vec::new(),
        unfilled: unfilled.into_iter().collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use office_protocol::HandsOffTo;

    fn topo(routes: &[(&str, &str)]) -> CollaborationTopology {
        CollaborationTopology {
            hands_off_to: routes
                .iter()
                .map(|(c, t)| HandsOffTo {
                    condition: (*c).into(),
                    target_role: (*t).into(),
                    handoff_type: "X".into(),
                    require_human_gate: false,
                })
                .collect(),
            ..CollaborationTopology::default()
        }
    }

    #[test]
    fn task_cycles() {
        let ok = vec![
            ("a".into(), vec![]),
            ("b".into(), vec!["a".into()]),
            ("c".into(), vec!["a".into(), "b".into()]),
        ];
        assert!(find_cycle(&ok).is_none());
        let bad = vec![
            ("a".into(), vec!["c".into()]),
            ("b".into(), vec!["a".into()]),
            ("c".into(), vec!["b".into()]),
        ];
        let cycle = find_cycle(&bad).unwrap();
        assert_eq!(cycle.first(), cycle.last());
    }

    #[test]
    fn tc_dag_04_unguarded_role_cycle_is_rejected() {
        let a = topo(&[("COMPLETED", "B")]);
        let b = topo(&[("COMPLETED", "A")]);
        let check = validate_topology(&[("A".into(), &a), ("B".into(), &b)]);
        assert_eq!(check.cycle.len(), 3, "{check:?}");

        // A cycle with an exit (B can finish) is fine.
        let b_exit = topo(&[("REJECTED", "A"), ("APPROVED", "DONE")]);
        assert!(
            validate_topology(&[("A".into(), &a), ("B".into(), &b_exit)])
                .cycle
                .is_empty()
        );

        // Rework back to the sender is not an edge.
        let qa = topo(&[("APPROVED", "DONE"), ("REJECTED", PREVIOUS_SENDER)]);
        let dev = topo(&[("COMPLETED", "QA")]);
        let check = validate_topology(&[("DEV".into(), &dev), ("QA".into(), &qa)]);
        assert!(
            check.cycle.is_empty() && check.unfilled.is_empty(),
            "{check:?}"
        );

        // Unknown targets are reported, not cycles.
        let lone = topo(&[("COMPLETED", "PERF_OPTIMIZER")]);
        assert_eq!(
            validate_topology(&[("DEV".into(), &lone)]).unfilled,
            vec!["PERF_OPTIMIZER".to_owned()]
        );
    }
}
