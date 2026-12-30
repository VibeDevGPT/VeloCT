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

#[wasm_bindgen]
pub fn engine_info() -> String {
    misc::engine_info(false)
}
