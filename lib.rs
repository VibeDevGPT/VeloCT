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

struct EnginePosition {
    pos: Position,
    states: StateList,
}

fn validate_fen(fen: &str) -> Result<(), JsValue> {
    let fields: Vec<&str> = fen.split_whitespace().collect();
    if fields.len() != 6 || (fields[1] != "w" && fields[1] != "b") {
        return Err(JsValue::from_str("FEN must contain six valid fields"));
    }

    let mut board = [[b'.'; 8]; 8];
    let mut counts = [0; 2];
    let mut kings = [0; 2];
    let ranks: Vec<&str> = fields[0].split('/').collect();
    if ranks.len() != 8 {
        return Err(JsValue::from_str("FEN piece placement must have eight ranks"));
    }
    for (row, rank) in ranks.iter().enumerate() {
        let mut file = 0usize;
        for piece in rank.bytes() {
            if (b'1'..=b'8').contains(&piece) {
                file += (piece - b'0') as usize;
            } else if b"pnbrqkPNBRQK".contains(&piece) && file < 8 {
                board[row][file] = piece;
                let color = usize::from(piece.is_ascii_lowercase());
                counts[color] += 1;
                if piece.eq_ignore_ascii_case(&b'k') {
                    kings[color] += 1;
                }
                file += 1;
            } else {
                return Err(JsValue::from_str("FEN contains an invalid piece placement"));
            }
            if file > 8 {
                return Err(JsValue::from_str("FEN rank contains more than eight squares"));
            }
        }
        if file != 8 {
            return Err(JsValue::from_str("FEN rank must describe exactly eight squares"));
        }
    }
    if counts.iter().any(|count| *count > 16) || kings != [1, 1] {
        return Err(JsValue::from_str("FEN must have at most 16 pieces and one king per side"));
    }

    if fields[2] != "-" {
        let mut seen = [false; 4];
        for right in fields[2].bytes() {
            let (index, king, rook) = match right {
                b'K' => (0, (7, 4), (7, 7)),
                b'Q' => (1, (7, 4), (7, 0)),
                b'k' => (2, (0, 4), (0, 7)),
                b'q' => (3, (0, 4), (0, 0)),
                _ => return Err(JsValue::from_str("FEN contains invalid castling rights")),
            };
            if seen[index] || board[king.0][king.1] != if right.is_ascii_lowercase() { b'k' } else { b'K' }
                || board[rook.0][rook.1] != if right.is_ascii_lowercase() { b'r' } else { b'R' }
            {
                return Err(JsValue::from_str("FEN castling rights do not match king and rook placement"));
            }
            seen[index] = true;
        }
    }

    if fields[3] != "-" {
        let target = fields[3].as_bytes();
        let expected_rank = if fields[1] == "w" { b'6' } else { b'3' };
        if target.len() != 2 || !(b'a'..=b'h').contains(&target[0]) || target[1] != expected_rank {
            return Err(JsValue::from_str("FEN contains an invalid en-passant square"));
        }
    }
    if fields[4].parse::<u32>().is_err()
        || fields[5].parse::<u32>().is_err()
        || fields[5] == "0"
    {
        return Err(JsValue::from_str("FEN move counters must be non-negative integers"));
    }
    Ok(())
}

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

fn make_position(fen: &str, moves: &str) -> Result<EnginePosition, JsValue> {
    init_engine();

    let fen = if fen == "startpos" { START_FEN } else { fen };
    validate_fen(fen)?;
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

    Ok(EnginePosition { pos, states })
}

#[wasm_bindgen]
pub fn analyze(
    fen: &str,
    moves: &str,
    limit_type: &str,
    limit_value: u32,
) -> Result<String, JsValue> {
    let limits = match limit_type {
        "time" if (50..=5000).contains(&limit_value) => LimitsType {
            movetime: limit_value as i64,
            ..LimitsType::default()
        },
        "depth" if (1..=32).contains(&limit_value) => LimitsType {
            depth: limit_value as i32,
            ..LimitsType::default()
        },
        "time" => {
            return Err(JsValue::from_str(
                "Time limit must be between 50 and 5000 milliseconds",
            ));
        }
        "depth" => {
            return Err(JsValue::from_str("Depth must be between 1 and 32"));
        }
        _ => return Err(JsValue::from_str("Limit type must be time or depth")),
    };

    let EnginePosition { pos, states } = make_position(fen, moves)?;
    let started = misc::now();
    let limits = LimitsType {
        start_time: started,
        ..limits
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
        let score = uci::value(root.score);
        let pv = root.pv.iter()
            .map(|mv| format!("\"{}\"", uci::move_str(*mv, th.root_pos.is_chess960())))
            .collect::<Vec<_>>()
            .join(",");
        Ok(format!(
            "{{\"bestMove\":\"{}\",\"depth\":{},\"selDepth\":{},\"nodes\":{},\"nps\":{},\"elapsedMs\":{},\"evalCp\":{},\"scoreCp\":{},\"score\":\"{}\",\"pv\":[{}]}}",
            uci::move_str(root.pv[0], th.root_pos.is_chess960()),
            th.completed_depth,
            th.sel_depth,
            nodes,
            nps,
            elapsed_ms,
            eval_cp,
            score_cp,
            score,
            pv
        ))
    }
}

#[wasm_bindgen]
pub fn position_fen(fen: &str, moves: &str) -> Result<String, JsValue> {
    let EnginePosition { pos, .. } = make_position(fen, moves)?;
    Ok(pos.fen())
}
