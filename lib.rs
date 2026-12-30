#![allow(dangerous_implicit_autorefs, static_mut_refs, dead_code, unused_imports, unused_mut)]

mod benchmark;
mod bitbase;
mod bitboard;
mod endgame;
mod evaluate;
mod material;
mod misc;
mod movegen;
mod movepick;
mod pawns;
mod position;
mod psqt;
mod search;
mod thread;
mod timeman;
mod tt;
mod types;
mod uci;
mod ucioption;

use wasm_bindgen::prelude::*;

use std::collections::VecDeque;
use std::sync::Once;

use crate::position::{Position, StateInfo, StateList};
use crate::search::LimitsType;
use crate::thread::THREADS;
use crate::types::{MOVE_NONE, PAWN_VALUE_EG};

const START_FEN: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
static ENGINE_INIT: Once = Once::new();

fn init_engine() {
    ENGINE_INIT.call_once(|| {
        crate::ucioption::init();
        psqt::init();
        bitboard::init();
        position::init();
        bitbase::init();
        endgame::init();
        thread::set_threads(1);
        search::clear();
    });
}

#[wasm_bindgen]
pub fn engine_info() -> String {
    misc::engine_info(false)
}

#[wasm_bindgen]
pub fn analyze(fen: &str, moves: &str, depth: u32) -> Result<String, JsValue> {
    if !(1..=32).contains(&depth) {
        return Err(JsValue::from_str("Depth must be between 1 and 32"));
    }

    init_engine();

    let fen = if fen == "startpos" { START_FEN } else { fen };
    let mut states: StateList = VecDeque::new();
    states.push_back(Box::new(StateInfo::default()));
    let first_state = &mut **states.back_mut().unwrap() as *mut StateInfo;
    let mut pos = Position::default();
    unsafe { pos.set(fen, false, first_state, THREADS.main()); }

    for uci_move in moves.split_whitespace() {
        let mv = uci::to_move(&pos, uci_move);
        if mv == MOVE_NONE {
            return Err(JsValue::from_str("Invalid move in position history"));
        }
        states.push_back(Box::new(StateInfo::default()));
        let state = &mut **states.back_mut().unwrap() as *mut StateInfo;
        pos.do_move(mv, state);
    }

    let started = misc::now();
    let limits = LimitsType {
        depth: depth as i32,
        start_time: started,
        ..LimitsType::default()
    };
    unsafe { THREADS.start_thinking(&pos, Some(states), limits, false); }

    unsafe {
        let th = &*THREADS.main();
        let Some(root) = th.root_moves.first() else {
            return Err(JsValue::from_str("Engine found no legal move"));
        };
        let elapsed_ms = (misc::now() - started).max(0);
        let nodes = th.nodes.load(std::sync::atomic::Ordering::Relaxed);
        let nps = if elapsed_ms == 0 { nodes * 1000 } else { nodes * 1000 / elapsed_ms as u64 };
        let eval_cp = evaluate::evaluate(&th.root_pos) * 100 / PAWN_VALUE_EG;
        let score_cp = root.score * 100 / PAWN_VALUE_EG;
        let pv = root.pv.iter()
            .map(|mv| format!("\"{}\"", uci::move_str(*mv, th.root_pos.is_chess960())))
            .collect::<Vec<_>>()
            .join(",");
        Ok(format!(
            "{{\"bestMove\":\"{}\",\"depth\":{},\"nodes\":{},\"nps\":{},\"elapsedMs\":{},\"evalCp\":{},\"scoreCp\":{},\"pv\":[{}]}}",
            uci::move_str(root.pv[0], th.root_pos.is_chess960()),
            th.completed_depth,
            nodes,
            nps,
            elapsed_ms,
            eval_cp,
            score_cp,
            pv
        ))
    }
}
