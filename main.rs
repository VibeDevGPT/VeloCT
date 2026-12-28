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

fn main() {
    println!("{}", misc::engine_info(false));

    ucioption::init();
    psqt::init();
    bitboard::init();
    position::init();
    bitbase::init();
    endgame::init();
    thread::set_threads(ucioption::get_int("Threads") as usize);
    search::clear();

    let args: Vec<String> = std::env::args().collect();
    uci::loop_cmd(&args);

    thread::set_threads(0);
}
