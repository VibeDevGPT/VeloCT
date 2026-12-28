use std::io::{self, BufRead};
use std::sync::atomic::Ordering;

use crate::benchmark;
use crate::evaluate;
use crate::misc::{compiler_info, dbg_print, engine_info, now, sync_println};
use crate::movegen::MoveList;
use crate::position::{Position, StateInfo, StateList};
use crate::search::{self, LimitsType};
use crate::thread::THREADS;
use crate::types::*;
use crate::ucioption;

const START_FEN: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

fn position_cmd(pos: &mut Position, tokens: &mut std::str::SplitWhitespace, states: &mut Option<StateList>) {
    let Some(first) = tokens.next() else { return; };
    let fen: String;
    let mut next_tok: Option<&str> = None;

    if first == "startpos" {
        fen = START_FEN.to_string();
        let _ = tokens.next(); // consume "moves" if any
    } else if first == "fen" {
        let mut f = String::new();
        for t in tokens.by_ref() {
            if t == "moves" {
                break;
            }
            if !f.is_empty() {
                f.push(' ');
            }
            f.push_str(t);
        }
        fen = f;
    } else {
        return;
    }

    let mut list = StateList::new();
    list.push_back(Box::new(StateInfo::default()));
    let back_ptr = &mut **list.back_mut().unwrap() as *mut StateInfo;
    let main_th = unsafe { THREADS.main() };
    pos.set(&fen, ucioption::get_bool("UCI_Chess960"), back_ptr, main_th);

    let _ = next_tok;
    for tok in tokens {
        let m = to_move(pos, tok);
        if m == MOVE_NONE {
            break;
        }
        list.push_back(Box::new(StateInfo::default()));
        let ptr = &mut **list.back_mut().unwrap() as *mut StateInfo;
        pos.do_move(m, ptr);
    }

    *states = Some(list);
}

fn setoption_cmd(tokens: &mut std::str::SplitWhitespace) {
    let _ = tokens.next(); // consume "name"
    let mut name = String::new();
    let mut value = String::new();

    for t in tokens.by_ref() {
        if t == "value" {
            break;
        }
        if !name.is_empty() {
            name.push(' ');
        }
        name.push_str(t);
    }

    for t in tokens {
        if !value.is_empty() {
            value.push(' ');
        }
        value.push_str(t);
    }

    if !ucioption::set_option(&name, &value) {
        sync_println(&format!("No such option: {}", name));
    }
}

fn go_cmd(pos: &Position, tokens: &mut std::str::SplitWhitespace, states: &mut Option<StateList>) {
    let mut limits = LimitsType::default();
    let mut ponder_mode = false;
    limits.start_time = now();

    while let Some(tok) = tokens.next() {
        match tok {
            "searchmoves" => {
                for m_str in tokens.by_ref() {
                    limits.searchmoves.push(to_move(pos, m_str));
                }
            }
            "wtime" => limits.time[WHITE] = tokens.next().and_then(|s| s.parse().ok()).unwrap_or(0),
            "btime" => limits.time[BLACK] = tokens.next().and_then(|s| s.parse().ok()).unwrap_or(0),
            "winc" => limits.inc[WHITE] = tokens.next().and_then(|s| s.parse().ok()).unwrap_or(0),
            "binc" => limits.inc[BLACK] = tokens.next().and_then(|s| s.parse().ok()).unwrap_or(0),
            "movestogo" => limits.movestogo = tokens.next().and_then(|s| s.parse().ok()).unwrap_or(0),
            "depth" => limits.depth = tokens.next().and_then(|s| s.parse().ok()).unwrap_or(0),
            "nodes" => limits.nodes = tokens.next().and_then(|s| s.parse().ok()).unwrap_or(0),
            "movetime" => limits.movetime = tokens.next().and_then(|s| s.parse().ok()).unwrap_or(0),
            "mate" => limits.mate = tokens.next().and_then(|s| s.parse().ok()).unwrap_or(0),
            "perft" => limits.perft = tokens.next().and_then(|s| s.parse().ok()).unwrap_or(0),
            "infinite" => limits.infinite = 1,
            "ponder" => ponder_mode = true,
            _ => {}
        }
    }

    unsafe {
        THREADS.start_thinking(pos, states.take(), limits, ponder_mode);
    }
}

fn bench_cmd(pos: &mut Position, args: &str, states: &mut Option<StateList>) {
    let list = benchmark::setup_bench(pos, args);
    let num = list.iter().filter(|s| s.starts_with("go ") || s.starts_with("eval")).count();
    let mut cnt = 1usize;
    let mut nodes: u64 = 0;
    let mut elapsed = now();

    for cmd in &list {
        let mut tokens = cmd.split_whitespace();
        let Some(tok) = tokens.next() else { continue; };

        if tok == "go" || tok == "eval" {
            eprintln!("\nPosition: {}/{}", cnt, num);
            cnt += 1;
            if tok == "go" {
                go_cmd(pos, &mut tokens, states);
                unsafe {
                    (*THREADS.main()).wait_for_search_finished();
                    nodes += THREADS.nodes_searched();
                }
            } else {
                sync_println(&format!("\n{}", evaluate::trace(pos)));
            }
        } else if tok == "setoption" {
            setoption_cmd(&mut tokens);
        } else if tok == "position" {
            position_cmd(pos, &mut tokens, states);
        } else if tok == "ucinewgame" {
            search::clear();
            elapsed = now();
        }
    }

    elapsed = now() - elapsed + 1;
    dbg_print();

    eprintln!(
        "\n===========================\nTotal time (ms) : {}\nNodes searched  : {}\nNodes/second    : {}",
        elapsed,
        nodes,
        1000 * nodes / elapsed as u64
    );
}

pub fn loop_cmd(args: &[String]) {
    let mut pos = Position::default();
    let mut states: Option<StateList> = Some({
        let mut l = StateList::new();
        l.push_back(Box::new(StateInfo::default()));
        l
    });

    let back_ptr = &mut **states.as_mut().unwrap().back_mut().unwrap() as *mut StateInfo;
    unsafe {
        pos.set(START_FEN, false, back_ptr, THREADS.main());
    }

    let one_shot = args.len() > 1;
    let mut cmd = if one_shot {
        args[1..].join(" ")
    } else {
        String::new()
    };

    let stdin = io::stdin();
    let mut lines = stdin.lock().lines();

    loop {
        if !one_shot {
            cmd = match lines.next() {
                Some(Ok(l)) => l,
                _ => "quit".to_string(),
            };
        }

        let mut tokens = cmd.split_whitespace();
        let token = tokens.next().unwrap_or("");

        match token {
            "quit" | "stop" => unsafe {
                THREADS.stop.store(true, Ordering::Relaxed);
            },
            "ponderhit" => unsafe {
                (*THREADS.main()).ponder.store(false, Ordering::Relaxed);
            },
            "uci" => {
                sync_println(&format!(
                    "id name {}{}\nuciok",
                    engine_info(true),
                    ucioption::print_options()
                ));
            }
            "setoption" => setoption_cmd(&mut tokens),
            "go" => go_cmd(&pos, &mut tokens, &mut states),
            "position" => position_cmd(&mut pos, &mut tokens, &mut states),
            "ucinewgame" => search::clear(),
            "isready" => sync_println("readyok"),
            "flip" => pos.flip(),
            "bench" => {
                let rest: Vec<&str> = tokens.collect();
                bench_cmd(&mut pos, &rest.join(" "), &mut states);
            }
            "d" => sync_println(&format!("{}", pos)),
            "eval" => sync_println(&evaluate::trace(&pos)),
            "compiler" => sync_println(&compiler_info()),
            "" => {}
            _ => sync_println(&format!("Unknown command: {}", cmd)),
        }

        if token == "quit" || one_shot {
            break;
        }
    }
}

pub fn value(v: Value) -> String {
    if v.abs() < VALUE_MATE - MAX_PLY as Value {
        format!("cp {}", v * 100 / PAWN_VALUE_EG)
    } else {
        format!("mate {}", (if v > 0 { VALUE_MATE - v + 1 } else { -VALUE_MATE - v }) / 2)
    }
}

pub fn square(s: Square) -> String {
    let f = (b'a' + file_of(s) as u8) as char;
    let r = (b'1' + rank_of(s) as u8) as char;
    format!("{}{}", f, r)
}

pub fn move_str(m: Move, chess960: bool) -> String {
    if m == MOVE_NONE {
        return "(none)".to_string();
    }
    if m == MOVE_NULL {
        return "0000".to_string();
    }

    let from = from_sq(m);
    let mut to = to_sq(m);
    if type_of_move(m) == CASTLING && !chess960 {
        to = make_square(if to > from { FILE_G } else { FILE_C }, rank_of(from));
    }

    let mut s = format!("{}{}", square(from), square(to));
    if type_of_move(m) == PROMOTION {
        s.push(b" pnbrqk"[promotion_type(m)] as char);
    }
    s
}

pub fn to_move(pos: &Position, s: &str) -> Move {
    let target = if s.len() == 5 {
        format!("{}{}", &s[..4], s[4..].to_lowercase())
    } else {
        s.to_string()
    };

    for m in MoveList::legal(pos).as_slice() {
        if target == move_str(m.mv, pos.is_chess960()) {
            return m.mv;
        }
    }
    MOVE_NONE
}
