// Port of KiCad 11.0.0-rc1 pcbnew/pcb_io/sprint_layout/sprint_layout_parser.cpp: buildOutline.

use std::collections::BTreeSet;

use crate::geom::V2;

const PROXIMITY_DELTA: i64 = 100;

fn close_enough(a: V2, b: V2) -> bool {
    let near = |a: i32, b: i32| (i64::from(a) - i64::from(b)).abs() < PROXIMITY_DELTA;
    near(a.x, b.x) && near(a.y, b.y)
}

fn join_next(chains: &mut [Vec<V2>], index: usize) -> bool {
    let Some(&back) = chains[index].last().filter(|_| chains[index].len() >= 2) else { return false };
    for other in (0..chains.len()).filter(|&other| other != index) {
        let (Some(&other_front), Some(&other_back)) = (chains[other].first(), chains[other].last()) else { continue };
        if !close_enough(back, other_front) {
            if !close_enough(back, other_back) {
                continue;
            }
            chains[other].reverse();
        }
        let joined = std::mem::take(&mut chains[other]);
        let shared = usize::from(joined[0] == back);
        chains[index].extend_from_slice(&joined[shared..]);
        return true;
    }
    false
}

fn join_chains(chains: &mut [Vec<V2>]) {
    for _ in 0..chains.len() {
        let mut joined = false;
        for index in 0..chains.len() {
            joined |= join_next(chains, index);
        }
        if !joined {
            break;
        }
    }
}

pub fn build_outline(mut chains: Vec<Vec<V2>>, board_size: V2) -> Vec<(V2, V2)> {
    join_chains(&mut chains);
    chains.retain(|chain| chain.len() >= 2);
    if chains.is_empty() {
        let V2 { x: w, y: h } = board_size;
        if w <= 0 || h <= 0 {
            return Vec::new();
        }
        chains.push(vec![V2::ZERO, V2::new(w, 0), V2::new(w, h), V2::new(0, h), V2::ZERO]);
    }
    let mut drawn = BTreeSet::new();
    let key = |point: V2| (point.x, point.y);
    let edges = chains.iter().flat_map(|chain| chain.windows(2).map(|pair| (pair[0], pair[1])));
    edges.filter(|&(a, b)| drawn.insert((key(a), key(b)).min((key(b), key(a))))).collect()
}
