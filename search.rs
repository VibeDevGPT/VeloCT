use std::collections::HashMap;
use std::sync::atomic::{AtomicPtr, AtomicU64, Ordering};

use crate::bitboard::clamp;
use crate::evaluate::{self, evaluate};
use crate::misc::{dbg_print, now, prefetch, sync_println, TimePoint, PRNG};
use crate::movegen::MoveList;
use crate::movepick::*;
use crate::position::{Position, StateInfo};
use crate::psqt::PIECE_VALUE;
use crate::thread::{self, Thread, THREADS};
use crate::timeman::TIME;
use crate::tt::TT;
use crate::types::*;
use crate::uci;
use crate::ucioption;

pub const COUNTER_MOVE_PRUNE_THRESHOLD: i32 = 0;

#[derive(Clone, Copy)]
pub struct Stack {
    pub pv: *mut Move,
    pub continuation_history: *mut PieceToHistory,
    pub ply: i32,
    pub current_move: Move,
    pub excluded_move: Move,
    pub killers: [Move; 2],
    pub static_eval: Value,
    pub stat_score: i32,
    pub move_count: i32,
}

impl Default for Stack {
    fn default() -> Self {
        Self {
            pv: std::ptr::null_mut(),
            continuation_history: std::ptr::null_mut(),
            ply: 0,
            current_move: MOVE_NONE,
            excluded_move: MOVE_NONE,
            killers: [MOVE_NONE; 2],
            static_eval: 0,
            stat_score: 0,
            move_count: 0,
        }
    }
}

#[derive(Clone)]
pub struct RootMove {
    pub score: Value,
    pub previous_score: Value,
    pub sel_depth: i32,
    pub tb_rank: i32,
    pub best_move_count: i32,
    pub tb_score: Value,
    pub pv: Vec<Move>,
}

impl RootMove {
    pub fn new(m: Move) -> Self {
        Self {
            score: -VALUE_INFINITE,
            previous_score: -VALUE_INFINITE,
            sel_depth: 0,
            tb_rank: 0,
            best_move_count: 0,
            tb_score: VALUE_ZERO,
            pv: vec![m],
        }
    }

    pub fn extract_ponder_from_tt(&mut self, pos: &mut Position) -> bool {
        debug_assert!(self.pv.len() == 1);
        if self.pv[0] == MOVE_NONE {
            return false;
        }
        let mut st = StateInfo::default();
        pos.do_move(self.pv[0], &mut st);
        let (tt_hit, tte, _ttw) = unsafe { TT.probe(pos.key()) };
        if tt_hit {
            let m = tte.mv;
            if MoveList::legal(pos).contains(m) {
                self.pv.push(m);
            }
        }
        pos.undo_move(self.pv[0]);
        self.pv.len() > 1
    }
}

pub type RootMoves = Vec<RootMove>;

#[derive(Clone, Default)]
pub struct LimitsType {
    pub searchmoves: Vec<Move>,
    pub time: [TimePoint; COLOR_NB],
    pub inc: [TimePoint; COLOR_NB],
    pub npmsec: TimePoint,
    pub movetime: TimePoint,
    pub start_time: TimePoint,
    pub movestogo: i32,
    pub depth: i32,
    pub mate: i32,
    pub perft: i32,
    pub infinite: i32,
    pub nodes: i64,
}

impl LimitsType {
    pub fn use_time_management(&self) -> bool {
        (self.mate | self.movetime as i32 | self.depth | (self.nodes != 0) as i32 | self.perft | self.infinite) == 0
    }
}

pub static mut LIMITS: LimitsType = LimitsType {
    searchmoves: Vec::new(),
    time: [0; COLOR_NB],
    inc: [0; COLOR_NB],
    npmsec: 0,
    movetime: 0,
    start_time: 0,
    movestogo: 0,
    depth: 0,
    mate: 0,
    perft: 0,
    infinite: 0,
    nodes: 0,
};

const TT_HIT_AVERAGE_WINDOW: u64 = 4096;
const TT_HIT_AVERAGE_RESOLUTION: u64 = 1024;
const RAZOR_MARGIN: i32 = 531;

static mut REDUCTIONS: [i32; MAX_MOVES] = [0; MAX_MOVES];

#[inline]
fn futility_margin(d: Depth, improving: bool) -> Value {
    217 * (d - if improving { 1 } else { 0 })
}

#[inline]
fn reduction(i: bool, d: Depth, mn: i32) -> Depth {
    let r = unsafe { REDUCTIONS[d as usize] * REDUCTIONS[mn as usize] };
    (r + 511) / 1024 + if !i && r > 1007 { 1 } else { 0 }
}

#[inline]
const fn futility_move_count(improving: bool, depth: Depth) -> i32 {
    (5 + depth * depth) * (1 + if improving { 1 } else { 0 }) / 2 - 1
}

#[inline]
fn stat_bonus(d: Depth) -> i32 {
    if d > 15 { -8 } else { 19 * d * d + 155 * d - 132 }
}

#[inline]
fn value_draw(this_thread: *mut Thread) -> Value {
    let nodes = unsafe { (*this_thread).nodes.load(Ordering::Relaxed) };
    VALUE_DRAW + (2 * (nodes & 1) as i32 - 1)
}

struct Skill {
    level: i32,
    best: Move,
}

impl Skill {
    fn new(l: i32) -> Self {
        Self { level: l, best: MOVE_NONE }
    }
    fn enabled(&self) -> bool { self.level < 20 }
    fn time_to_pick(&self, depth: Depth) -> bool { depth == 1 + self.level }
    fn pick_best(&mut self, multi_pv: usize) -> Move {
        let root_moves = unsafe { &(*THREADS.main()).root_moves };
        let mut rng = PRNG::new(now().max(1) as u64);
        let top_score = root_moves[0].score;
        let delta = (top_score - root_moves[multi_pv - 1].score).min(PAWN_VALUE_MG);
        let weakness = 120 - 2 * self.level;
        let mut max_score = -VALUE_INFINITE;

        for i in 0..multi_pv {
            let push = (weakness * (top_score - root_moves[i].score)
                + delta * ((rng.rand64() as u32 % weakness as u32) as i32))
                / 128;
            if root_moves[i].score + push >= max_score {
                max_score = root_moves[i].score + push;
                self.best = root_moves[i].pv[0];
            }
        }
        self.best
    }
}

struct Breadcrumb {
    thread: AtomicPtr<Thread>,
    key: AtomicU64,
}

static BREADCRUMBS: [Breadcrumb; 1024] = [const {
    Breadcrumb {
        thread: AtomicPtr::new(std::ptr::null_mut()),
        key: AtomicU64::new(0),
    }
}; 1024];

struct ThreadHolding {
    location: *const Breadcrumb,
    other_thread: bool,
    owning: bool,
}

impl ThreadHolding {
    fn new(this_thread: *mut Thread, pos_key: Key, ply: i32) -> Self {
        let location = if ply < 8 {
            &BREADCRUMBS[(pos_key as usize) & (BREADCRUMBS.len() - 1)] as *const Breadcrumb
        } else {
            std::ptr::null()
        };
        let mut other_thread = false;
        let mut owning = false;
        if !location.is_null() {
            unsafe {
                let tmp = (*location).thread.load(Ordering::Relaxed);
                if tmp.is_null() {
                    (*location).thread.store(this_thread, Ordering::Relaxed);
                    (*location).key.store(pos_key, Ordering::Relaxed);
                    owning = true;
                } else if tmp != this_thread && (*location).key.load(Ordering::Relaxed) == pos_key {
                    other_thread = true;
                }
            }
        }
        Self { location, other_thread, owning }
    }

    fn marked(&self) -> bool { self.other_thread }
}

impl Drop for ThreadHolding {
    fn drop(&mut self) {
        if self.owning {
            unsafe {
                (*self.location).thread.store(std::ptr::null_mut(), Ordering::Relaxed);
            }
        }
    }
}

fn perft<const ROOT: bool>(pos: &mut Position, depth: Depth) -> u64 {
    let mut st = StateInfo::default();
    let mut nodes: u64 = 0;
    let leaf = depth == 2;
    let list = MoveList::legal(pos);

    for m in list.as_slice() {
        let cnt = if ROOT && depth <= 1 {
            nodes += 1;
            1
        } else {
            pos.do_move(m.mv, &mut st);
            let c = if leaf {
                MoveList::legal(pos).len() as u64
            } else {
                perft::<false>(pos, depth - 1)
            };
            nodes += c;
            pos.undo_move(m.mv);
            c
        };
        if ROOT {
            sync_println(&format!("{}: {}", uci::move_str(m.mv, pos.is_chess960()), cnt));
        }
    }
    nodes
}

pub fn init() {
    let n = unsafe { THREADS.len().max(1) } as f64;
    unsafe {
        for i in 1..MAX_MOVES {
            REDUCTIONS[i] = ((24.8 + n.ln() / 2.0) * (i as f64).ln()) as i32;
        }
    }
}

pub fn clear() {
    unsafe {
        if !THREADS.is_empty() {
            (*THREADS.main()).wait_for_search_finished();
        }
        TIME.available_nodes = 0;
        TT.clear();
        THREADS.clear();
    }
}

pub fn main_thread_search(th: &mut Thread) {
    unsafe {
        if LIMITS.perft != 0 {
            let n = perft::<true>(&mut th.root_pos, LIMITS.perft);
            th.nodes.store(n, Ordering::Relaxed);
            sync_println(&format!("\nNodes searched: {}\n", n));
            return;
        }

        let us = th.root_pos.side_to_move();
        TIME.init(&mut LIMITS, us, th.root_pos.game_ply());
        TT.new_search();

        if th.root_moves.is_empty() {
            th.root_moves.push(RootMove::new(MOVE_NONE));
            sync_println(&format!(
                "info depth 0 score {}",
                uci::value(if th.root_pos.checkers() != 0 { -VALUE_MATE } else { VALUE_DRAW })
            ));
        } else {
            for i in 0..THREADS.len() {
                let t = THREADS.get(i);
                (*t).best_move_changes.store(0, Ordering::Relaxed);
                if t != th as *mut Thread {
                    (*t).start_searching();
                }
            }
            thread_search(th);
        }

        while !THREADS.stop.load(Ordering::Relaxed)
            && (th.ponder.load(Ordering::Relaxed) || LIMITS.infinite != 0)
        {
            std::thread::yield_now();
        }

        THREADS.stop.store(true, Ordering::Relaxed);

        for i in 0..THREADS.len() {
            let t = THREADS.get(i);
            if t != th as *mut Thread {
                (*t).wait_for_search_finished();
            }
        }

        if LIMITS.npmsec != 0 {
            TIME.available_nodes += LIMITS.inc[us] - THREADS.nodes_searched() as i64;
        }

        let mut best_thread: *mut Thread = th;

        if ucioption::get_int("MultiPV") == 1
            && LIMITS.depth == 0
            && !(Skill::new(ucioption::get_int("Skill Level")).enabled() || ucioption::get_bool("UCI_LimitStrength"))
            && th.root_moves[0].pv[0] != MOVE_NONE
        {
            let mut votes: HashMap<Move, i64> = HashMap::new();
            let mut min_score = th.root_moves[0].score;
            for i in 0..THREADS.len() {
                min_score = min_score.min((*THREADS.get(i)).root_moves[0].score);
            }
            for i in 0..THREADS.len() {
                let t = THREADS.get(i);
                let mv = (*t).root_moves[0].pv[0];
                let score_add = ((*t).root_moves[0].score - min_score + 14) as i64 * (*t).completed_depth as i64;
                *votes.entry(mv).or_insert(0) += score_add;

                if (*best_thread).root_moves[0].score >= VALUE_MATE_IN_MAX_PLY {
                    if (*t).root_moves[0].score > (*best_thread).root_moves[0].score {
                        best_thread = t;
                    }
                } else if (*t).root_moves[0].score >= VALUE_MATE_IN_MAX_PLY
                    || votes[&mv] > votes[&(*best_thread).root_moves[0].pv[0]]
                {
                    best_thread = t;
                }
            }
        }

        th.previous_score = (*best_thread).root_moves[0].score;

        if best_thread != th as *mut Thread {
            sync_println(&pv_info(
                &(*best_thread).root_pos,
                (*best_thread).completed_depth,
                -VALUE_INFINITE,
                VALUE_INFINITE,
            ));
        }

        let mut out = format!(
            "bestmove {}",
            uci::move_str((*best_thread).root_moves[0].pv[0], th.root_pos.is_chess960())
        );
        if (*best_thread).root_moves[0].pv.len() > 1
            || (*best_thread).root_moves[0].extract_ponder_from_tt(&mut th.root_pos)
        {
            out.push_str(&format!(
                " ponder {}",
                uci::move_str((*best_thread).root_moves[0].pv[1], th.root_pos.is_chess960())
            ));
        }
        sync_println(&out);
    }
}

pub fn thread_search(th: &mut Thread) {
    let mut stack = [Stack::default(); MAX_PLY + 10];
    let mut pv = [MOVE_NONE; MAX_PLY + 1];
    let ss = unsafe { stack.as_mut_ptr().add(7) };

    let is_main = unsafe { (th as *mut Thread) == THREADS.main() };
    let us = th.root_pos.side_to_move();

    unsafe {
        for i in 1..=7 {
            (*ss.sub(i)).continuation_history = &mut th.continuation_history[0][0][NO_PIECE][0];
        }
        (*ss).pv = pv.as_mut_ptr();
    }

    let mut best_value = -VALUE_INFINITE;
    let mut delta = -VALUE_INFINITE;
    let mut alpha = -VALUE_INFINITE;
    let mut beta = VALUE_INFINITE;
    let mut last_best_move = MOVE_NONE;
    let mut last_best_move_depth = 0;
    let mut time_reduction = 1.0f64;
    let mut tot_best_move_changes = 0.0f64;
    let mut iter_idx = 0usize;

    if is_main {
        let init_val = if th.previous_score == VALUE_INFINITE {
            VALUE_ZERO
        } else {
            th.previous_score
        };
        th.iter_value = [init_val; 4];
    }

    let mut multi_pv = ucioption::get_int("MultiPV") as usize;
    let mut rng = PRNG::new(now().max(1) as u64);
    let float_level = if ucioption::get_bool("UCI_LimitStrength") {
        (((ucioption::get_int("UCI_Elo") as f64 - 1346.6) / 143.4).powf(1.0 / 0.806)).clamp(0.0, 20.0)
    } else {
        ucioption::get_int("Skill Level") as f64
    };
    let int_level = float_level as i32
        + if (float_level - (float_level as i32) as f64) * 1024.0 > (rng.rand64() as u32 % 1024) as f64 {
            1
        } else {
            0
        };
    let mut skill = Skill::new(int_level);
    if skill.enabled() {
        multi_pv = multi_pv.max(4);
    }
    multi_pv = multi_pv.min(th.root_moves.len());
    th.tt_hit_average = TT_HIT_AVERAGE_WINDOW * TT_HIT_AVERAGE_RESOLUTION / 2;

    let mut ct = ucioption::get_int("Contempt") * PAWN_VALUE_EG / 100;
    unsafe {
        if LIMITS.infinite != 0 || ucioption::get_bool("UCI_AnalyseMode") {
            let ac = ucioption::get_string("Analysis Contempt");
            ct = match ac.as_str() {
                "Off" => 0,
                "Both" => ct,
                "White" if us == BLACK => -ct,
                "Black" if us == WHITE => -ct,
                _ => ct,
            };
        }
    }

    th.contempt = if us == WHITE {
        make_score(ct, ct / 2)
    } else {
        make_score(ct, ct / 2).wrapping_neg()
    };

    let mut search_again_counter = 0;

    unsafe {
        loop {
            th.root_depth += 1;
            if th.root_depth >= MAX_PLY as i32
                || THREADS.stop.load(Ordering::Relaxed)
                || (LIMITS.depth != 0 && is_main && th.root_depth > LIMITS.depth)
            {
                break;
            }

            if is_main {
                tot_best_move_changes /= 2.0;
            }

            for rm in &mut th.root_moves {
                rm.previous_score = rm.score;
            }

            let mut pv_first = 0usize;
            th.pv_last = 0;

            if !THREADS.increase_depth.load(Ordering::Relaxed) {
                search_again_counter += 1;
            }

            let mut pv_idx = 0usize;
            while pv_idx < multi_pv && !THREADS.stop.load(Ordering::Relaxed) {
                th.pv_idx = pv_idx;
                if pv_idx == th.pv_last {
                    pv_first = th.pv_last;
                    th.pv_last += 1;
                    while th.pv_last < th.root_moves.len() {
                        if th.root_moves[th.pv_last].tb_rank != th.root_moves[pv_first].tb_rank {
                            break;
                        }
                        th.pv_last += 1;
                    }
                }

                th.sel_depth = 0;

                if th.root_depth >= 4 {
                    let prev = th.root_moves[pv_idx].previous_score;
                    delta = 21 + prev.abs() / 256;
                    alpha = (prev - delta).max(-VALUE_INFINITE);
                    beta = (prev + delta).min(VALUE_INFINITE);

                    let dct = ct + (102 - ct / 2) * prev / (prev.abs() + 157);
                    th.contempt = if us == WHITE {
                        make_score(dct, dct / 2)
                    } else {
                        make_score(dct, dct / 2).wrapping_neg()
                    };
                }

                let mut failed_high_cnt = 0;
                loop {
                    let adjusted_depth = (th.root_depth - failed_high_cnt - search_again_counter).max(1);
                    best_value = search::<true>(&mut th.root_pos, ss, alpha, beta, adjusted_depth, false);

                    th.root_moves[pv_idx..th.pv_last].sort_by(|a, b| {
                        if b.score != a.score {
                            b.score.cmp(&a.score)
                        } else {
                            b.previous_score.cmp(&a.previous_score)
                        }
                    });

                    if THREADS.stop.load(Ordering::Relaxed) {
                        break;
                    }

                    if is_main && multi_pv == 1 && (best_value <= alpha || best_value >= beta) && TIME.elapsed() > 3000 {
                        sync_println(&pv_info(&th.root_pos, th.root_depth, alpha, beta));
                    }

                    if best_value <= alpha {
                        beta = (alpha + beta) / 2;
                        alpha = (best_value - delta).max(-VALUE_INFINITE);
                        failed_high_cnt = 0;
                        if is_main {
                            th.stop_on_ponderhit = false;
                        }
                    } else if best_value >= beta {
                        beta = (best_value + delta).min(VALUE_INFINITE);
                        failed_high_cnt += 1;
                    } else {
                        th.root_moves[pv_idx].best_move_count += 1;
                        break;
                    }

                    delta += delta / 4 + 5;
                }

                th.root_moves[pv_first..=pv_idx].sort_by(|a, b| {
                    if b.score != a.score {
                        b.score.cmp(&a.score)
                    } else {
                        b.previous_score.cmp(&a.previous_score)
                    }
                });

                if is_main && (THREADS.stop.load(Ordering::Relaxed) || pv_idx + 1 == multi_pv || TIME.elapsed() > 3000) {
                    sync_println(&pv_info(&th.root_pos, th.root_depth, alpha, beta));
                }

                pv_idx += 1;
            }

            if !THREADS.stop.load(Ordering::Relaxed) {
                th.completed_depth = th.root_depth;
            }

            if th.root_moves[0].pv[0] != last_best_move {
                last_best_move = th.root_moves[0].pv[0];
                last_best_move_depth = th.root_depth;
            }

            if LIMITS.mate != 0
                && best_value >= VALUE_MATE_IN_MAX_PLY
                && VALUE_MATE - best_value <= 2 * LIMITS.mate
            {
                THREADS.stop.store(true, Ordering::Relaxed);
            }

            if !is_main {
                continue;
            }

            if skill.enabled() && skill.time_to_pick(th.root_depth) {
                skill.pick_best(multi_pv);
            }

            if LIMITS.use_time_management() && !THREADS.stop.load(Ordering::Relaxed) && !th.stop_on_ponderhit {
                let mut falling_eval = (332
                    + 6 * (th.previous_score - best_value)
                    + 6 * (th.iter_value[iter_idx] - best_value)) as f64
                    / 704.0;
                falling_eval = falling_eval.clamp(0.5, 1.5);

                time_reduction = if last_best_move_depth + 9 < th.completed_depth { 1.94 } else { 0.91 };
                let red = (1.41 + th.previous_time_reduction) / (2.27 * time_reduction);

                for i in 0..THREADS.len() {
                    let t = THREADS.get(i);
                    tot_best_move_changes += (*t).best_move_changes.swap(0, Ordering::Relaxed) as f64;
                }
                let best_move_instability = 1.0 + tot_best_move_changes / THREADS.len() as f64;

                let total_time = TIME.optimum() as f64 * falling_eval * red * best_move_instability;
                if th.root_moves.len() == 1 || (TIME.elapsed() as f64) > total_time {
                    if th.ponder.load(Ordering::Relaxed) {
                        th.stop_on_ponderhit = true;
                    } else {
                        THREADS.stop.store(true, Ordering::Relaxed);
                    }
                } else if THREADS.increase_depth.load(Ordering::Relaxed)
                    && !th.ponder.load(Ordering::Relaxed)
                    && (TIME.elapsed() as f64) > total_time * 0.6
                {
                    THREADS.increase_depth.store(false, Ordering::Relaxed);
                } else {
                    THREADS.increase_depth.store(true, Ordering::Relaxed);
                }
            }

            th.iter_value[iter_idx] = best_value;
            iter_idx = (iter_idx + 1) & 3;
        }
    }

    if !is_main {
        return;
    }

    th.previous_time_reduction = time_reduction;

    if skill.enabled() {
        let best = if skill.best != MOVE_NONE { skill.best } else { skill.pick_best(multi_pv) };
        if let Some(idx) = th.root_moves.iter().position(|rm| rm.pv[0] == best) {
            th.root_moves.swap(0, idx);
        }
    }
}

unsafe fn search<const PV_NODE: bool>(
    pos: &mut Position,
    ss: *mut Stack,
    mut alpha: Value,
    mut beta: Value,
    mut depth: Depth,
    cut_node: bool,
) -> Value {
    let root_node = PV_NODE && (*ss).ply == 0;

    if pos.rule50_count() >= 3 && alpha < VALUE_DRAW && !root_node && pos.has_game_cycle((*ss).ply) {
        alpha = value_draw(pos.this_thread());
        if alpha >= beta {
            return alpha;
        }
    }

    if depth <= 0 {
        return qsearch::<PV_NODE>(pos, ss, alpha, beta, 0);
    }

    let mut pv = [MOVE_NONE; MAX_PLY + 1];
    let mut captures_searched = [MOVE_NONE; 32];
    let mut quiets_searched = [MOVE_NONE; 64];
    let mut st = StateInfo::default();

    let this_thread = pos.this_thread();
    let in_check = pos.checkers() != 0;
    let prior_capture = pos.captured_piece() != NO_PIECE;
    let us = pos.side_to_move();
    let mut move_count = 0;
    let mut capture_count = 0;
    let mut quiet_count = 0;
    (*ss).move_count = 0;
    let mut best_value = -VALUE_INFINITE;
    let max_value = VALUE_INFINITE;

    if this_thread == THREADS.main() {
        check_time(&mut *this_thread);
    }

    if PV_NODE && (*this_thread).sel_depth < (*ss).ply + 1 {
        (*this_thread).sel_depth = (*ss).ply + 1;
    }

    if !root_node {
        if THREADS.stop.load(Ordering::Relaxed) || pos.is_draw((*ss).ply) || (*ss).ply >= MAX_PLY as i32 {
            return if (*ss).ply >= MAX_PLY as i32 && !in_check {
                evaluate(pos)
            } else {
                value_draw(this_thread)
            };
        }

        alpha = mated_in((*ss).ply).max(alpha);
        beta = mate_in((*ss).ply + 1).min(beta);
        if alpha >= beta {
            return alpha;
        }
    }

    (*ss.add(1)).ply = (*ss).ply + 1;
    (*ss.add(1)).excluded_move = MOVE_NONE;
    let mut best_move = MOVE_NONE;
    (*ss.add(2)).killers = [MOVE_NONE; 2];
    let prev_sq = to_sq((*ss.sub(1)).current_move);

    if root_node {
        (*ss.add(4)).stat_score = 0;
    } else {
        (*ss.add(2)).stat_score = 0;
    }

    let excluded_move = (*ss).excluded_move;
    let pos_key = pos.key() ^ ((excluded_move as Key) << 16);
    let (mut tt_hit, mut tte, ttw) = TT.probe(pos_key);
    let mut tt_value = if tt_hit {
        value_from_tt(tte.value, (*ss).ply, pos.rule50_count())
    } else {
        VALUE_NONE
    };
    let mut tt_move = if root_node {
        (*this_thread).root_moves[(*this_thread).pv_idx].pv[0]
    } else if tt_hit {
        tte.mv
    } else {
        MOVE_NONE
    };
    let tt_pv = PV_NODE || (tt_hit && tte.is_pv);
    (*this_thread).tt_hit_average = (TT_HIT_AVERAGE_WINDOW - 1) * (*this_thread).tt_hit_average / TT_HIT_AVERAGE_WINDOW
        + TT_HIT_AVERAGE_RESOLUTION * (tt_hit as u64);

    if !PV_NODE
        && tt_hit
        && tte.depth >= depth
        && tt_value != VALUE_NONE
        && (if tt_value >= beta {
            (tte.bound & BOUND_LOWER) != 0
        } else {
            (tte.bound & BOUND_UPPER) != 0
        })
    {
        if tt_move != MOVE_NONE {
            if tt_value >= beta {
                if !pos.capture_or_promotion(tt_move) {
                    update_quiet_stats(pos, ss, tt_move, stat_bonus(depth));
                }
                if (*ss.sub(1)).move_count <= 2 && !prior_capture {
                    update_continuation_histories(ss.sub(1), pos.piece_on(prev_sq), prev_sq, -stat_bonus(depth + 1));
                }
            } else if !pos.capture_or_promotion(tt_move) {
                let penalty = -stat_bonus(depth);
                stats_update(&mut (*this_thread).main_history[us][from_to(tt_move)], penalty, BUTTERFLY_D);
                update_continuation_histories(ss, pos.moved_piece(tt_move), to_sq(tt_move), penalty);
            }
        }

        if pos.rule50_count() < 90 {
            return tt_value;
        }
    }

    let improving;
    if in_check {
        (*ss).static_eval = VALUE_NONE;
        improving = false;
    } else {
        let mut eval;
        if tt_hit {
            eval = tte.eval;
            if eval == VALUE_NONE {
                eval = evaluate(pos);
            }
            (*ss).static_eval = eval;
            if eval == VALUE_DRAW {
                eval = value_draw(this_thread);
            }
            if tt_value != VALUE_NONE
                && (tte.bound & if tt_value > eval { BOUND_LOWER } else { BOUND_UPPER }) != 0
            {
                eval = tt_value;
            }
        } else {
            if (*ss.sub(1)).current_move != MOVE_NULL {
                let bonus = -(*ss.sub(1)).stat_score / 512;
                eval = evaluate(pos) + bonus;
            } else {
                eval = -(*ss.sub(1)).static_eval + 2 * evaluate::TEMPO;
            }
            (*ss).static_eval = eval;
            ttw.write(pos_key, VALUE_NONE, tt_pv, BOUND_NONE, DEPTH_NONE, MOVE_NONE, eval, TT.generation());
        }

        if !root_node && depth < 2 && eval <= alpha - RAZOR_MARGIN {
            return qsearch::<PV_NODE>(pos, ss, alpha, beta, 0);
        }

        improving = if (*ss.sub(2)).static_eval == VALUE_NONE {
            (*ss).static_eval >= (*ss.sub(4)).static_eval || (*ss.sub(4)).static_eval == VALUE_NONE
        } else {
            (*ss).static_eval >= (*ss.sub(2)).static_eval
        };

        if !PV_NODE && depth < 6 && eval - futility_margin(depth, improving) >= beta && eval < VALUE_KNOWN_WIN {
            return eval;
        }

        if !PV_NODE
            && (*ss.sub(1)).current_move != MOVE_NULL
            && (*ss.sub(1)).stat_score < 23397
            && eval >= beta
            && eval >= (*ss).static_eval
            && (*ss).static_eval >= beta - 32 * depth + 292 - (improving as i32) * 30
            && excluded_move == MOVE_NONE
            && pos.non_pawn_material_color(us) != 0
            && ((*ss).ply >= (*this_thread).nmp_min_ply || us != (*this_thread).nmp_color)
        {
            let r = (854 + 68 * depth) / 258 + ((eval - beta) / 192).min(3);
            (*ss).current_move = MOVE_NULL;
            (*ss).continuation_history = &mut (*this_thread).continuation_history[0][0][NO_PIECE][0];

            pos.do_null_move(&mut st);
            let mut null_value = -search::<false>(pos, ss.add(1), -beta, -beta + 1, depth - r, !cut_node);
            pos.undo_null_move();

            if null_value >= beta {
                if null_value >= VALUE_MATE_IN_MAX_PLY {
                    null_value = beta;
                }
                if (*this_thread).nmp_min_ply != 0 || (beta.abs() < VALUE_KNOWN_WIN && depth < 13) {
                    return null_value;
                }

                (*this_thread).nmp_min_ply = (*ss).ply + 3 * (depth - r) / 4;
                (*this_thread).nmp_color = us;
                let v = search::<false>(pos, ss, beta - 1, beta, depth - r, false);
                (*this_thread).nmp_min_ply = 0;

                if v >= beta {
                    return null_value;
                }
            }
        }

        if !PV_NODE && depth >= 5 && beta.abs() < VALUE_MATE_IN_MAX_PLY {
            let raised_beta = (beta + 189 - 45 * (improving as i32)).min(VALUE_INFINITE);
            let mut mp = MovePicker::new_probcut(pos, tt_move, raised_beta - (*ss).static_eval, &(*this_thread).capture_history);
            let mut prob_cut_count = 0;

            loop {
                let mv = mp.next_move(false);
                if mv == MOVE_NONE || prob_cut_count >= 2 + 2 * (cut_node as i32) {
                    break;
                }
                if mv != excluded_move && pos.legal(mv) {
                    prob_cut_count += 1;
                    (*ss).current_move = mv;
                    (*ss).continuation_history = &mut (*this_thread).continuation_history[in_check as usize][1]
                        [pos.moved_piece(mv)][to_sq(mv)];

                    pos.do_move(mv, &mut st);
                    let mut value = -qsearch::<false>(pos, ss.add(1), -raised_beta, -raised_beta + 1, 0);
                    if value >= raised_beta {
                        value = -search::<false>(pos, ss.add(1), -raised_beta, -raised_beta + 1, depth - 4, !cut_node);
                    }
                    pos.undo_move(mv);

                    if value >= raised_beta {
                        return value;
                    }
                }
            }
        }

        if (PV_NODE || cut_node) && depth >= 4 && tt_move == MOVE_NONE {
            depth -= 1;
        }
    }

    let cont_hist: [*const PieceToHistory; 6] = [
        (*ss.sub(1)).continuation_history,
        (*ss.sub(2)).continuation_history,
        std::ptr::null(),
        (*ss.sub(4)).continuation_history,
        std::ptr::null(),
        (*ss.sub(6)).continuation_history,
    ];

    let countermove = if is_ok_move((*ss.sub(1)).current_move) { (*this_thread).counter_moves[pos.piece_on(prev_sq)][prev_sq] } else { MOVE_NONE };
    let mut mp = MovePicker::new_main(
        pos,
        tt_move,
        depth,
        &(*this_thread).main_history,
        &(*this_thread).capture_history,
        &cont_hist,
        countermove,
        (*ss).killers,
    );

    let mut singular_lmr = false;
    let mut move_count_pruning = depth < 16 && move_count >= futility_move_count(improving, depth);
    let tt_capture = tt_move != MOVE_NONE && pos.capture_or_promotion(tt_move);

    let th_hold = ThreadHolding::new(this_thread, pos_key, (*ss).ply);

    loop {
        let mv = mp.next_move(move_count_pruning);
        if mv == MOVE_NONE {
            break;
        }
        if mv == excluded_move {
            continue;
        }

        if root_node
            && !(*this_thread).root_moves[(*this_thread).pv_idx..(*this_thread).pv_last]
                .iter()
                .any(|rm| rm.pv[0] == mv)
        {
            continue;
        }

        move_count += 1;
        (*ss).move_count = move_count;

        if root_node && this_thread == THREADS.main() && TIME.elapsed() > 3000 {
            sync_println(&format!(
                "info depth {} currmove {} currmovenumber {}",
                depth,
                uci::move_str(mv, pos.is_chess960()),
                move_count as usize + (*this_thread).pv_idx
            ));
        }

        if PV_NODE {
            (*ss.add(1)).pv = std::ptr::null_mut();
        }

        let mut extension = 0;
        let capture_or_promotion = pos.capture_or_promotion(mv);
        let moved_piece = pos.moved_piece(mv);
        let gives_check = pos.gives_check(mv);
        let mut new_depth = depth - 1;

        if !root_node && pos.non_pawn_material_color(us) != 0 && best_value > VALUE_MATED_IN_MAX_PLY {
            move_count_pruning = false;

            if !capture_or_promotion && !gives_check {
                let lmr_depth = (new_depth - reduction(improving, depth, move_count)).max(0);

                if lmr_depth < 2 + (((*ss.sub(1)).stat_score > 0 || (*ss.sub(1)).move_count == 1) as i32)
                    && is_ok_move((*ss.sub(1)).current_move)
                    && is_ok_move((*ss.sub(2)).current_move)
                    && (*cont_hist[0])[moved_piece][to_sq(mv)] < COUNTER_MOVE_PRUNE_THRESHOLD as i16
                    && (*cont_hist[1])[moved_piece][to_sq(mv)] < COUNTER_MOVE_PRUNE_THRESHOLD as i16
                {
                    continue;
                }

                if lmr_depth < 7
                    && !in_check
                    && (*ss).static_eval + 235 + 172 * lmr_depth <= alpha
                {
                    continue;
                }

                if !pos.see_ge(mv, -(32 - lmr_depth.min(18)) * lmr_depth * lmr_depth) {
                    continue;
                }
            } else if !pos.see_ge(mv, -194 * depth) {
                continue;
            }
        }

        if depth >= 6
            && mv == tt_move
            && !root_node
            && excluded_move == MOVE_NONE
            && tt_value.abs() < VALUE_KNOWN_WIN
            && (tte.bound & BOUND_LOWER) != 0
            && tte.depth >= depth - 3
            && pos.legal(mv)
        {
            let singular_beta = tt_value - 2 * depth;
            let half_depth = depth / 2;
            (*ss).excluded_move = mv;
            let value = search::<false>(pos, ss, singular_beta - 1, singular_beta, half_depth, cut_node);
            (*ss).excluded_move = MOVE_NONE;

            if value < singular_beta {
                extension = 1;
                singular_lmr = true;
            } else if singular_beta >= beta {
                return singular_beta;
            }
        } else if gives_check && (pos.is_discovery_check_on_king(us ^ 1, mv) || pos.see_ge(mv, VALUE_ZERO)) {
            extension = 1;
        } else if mv == (*ss).killers[0] && pos.advanced_pawn_push(mv) && pos.pawn_passed(us, to_sq(mv)) {
            extension = 1;
        } else if capture_or_promotion && PIECE_VALUE[EG][pos.piece_on(to_sq(mv))] > PAWN_VALUE_EG && pos.non_pawn_material() <= 2 * ROOK_VALUE_MG {
            extension = 1;
        }


        new_depth += extension;
        prefetch(TT.first_entry(pos.key_after(mv)));

        if !root_node && !pos.legal(mv) {
            move_count -= 1;
            (*ss).move_count = move_count;
            continue;
        }

        (*ss).current_move = mv;
        (*ss).continuation_history = &mut (*this_thread).continuation_history[in_check as usize]
            [capture_or_promotion as usize][moved_piece][to_sq(mv)];

        pos.do_move_check(mv, &mut st, gives_check);

        let mut value;
        let do_full_depth_search;
        let did_lmr;

        if depth >= 3
            && move_count > 1 + (root_node as i32) + ((root_node && best_value < alpha) as i32)
            && (!root_node || (*this_thread).best_move_count(mv) == 0)
            && (!capture_or_promotion
                || move_count_pruning
                || (*ss).static_eval + PIECE_VALUE[EG][pos.captured_piece()] <= alpha
                || cut_node
                || (*this_thread).tt_hit_average < 375 * TT_HIT_AVERAGE_RESOLUTION * TT_HIT_AVERAGE_WINDOW / 1024)
        {
            let mut r = reduction(improving, depth, move_count);

            if (*this_thread).tt_hit_average > 500 * TT_HIT_AVERAGE_RESOLUTION * TT_HIT_AVERAGE_WINDOW / 1024 {
                r -= 1;
            }
            if th_hold.marked() {
                r += 1;
            }
            if tt_pv {
                r -= 2;
            }
            if (*ss.sub(1)).move_count > 14 {
                r -= 1;
            }
            if singular_lmr {
                r -= 2;
            }

            if !capture_or_promotion {
                if tt_capture {
                    r += 1;
                }
                if cut_node {
                    r += 2;
                } else if type_of_move(mv) == NORMAL && !pos.see_ge(reverse_move(mv), VALUE_ZERO) {
                    r -= 2;
                }

                (*ss).stat_score = (*this_thread).main_history[us][from_to(mv)] as i32
                    + (*cont_hist[0])[moved_piece][to_sq(mv)] as i32
                    + (*cont_hist[1])[moved_piece][to_sq(mv)] as i32
                    + (*cont_hist[3])[moved_piece][to_sq(mv)] as i32
                    - 4926;

                if (*ss).stat_score < 0
                    && (*cont_hist[0])[moved_piece][to_sq(mv)] >= 0
                    && (*cont_hist[1])[moved_piece][to_sq(mv)] >= 0
                    && (*this_thread).main_history[us][from_to(mv)] >= 0
                {
                    (*ss).stat_score = 0;
                }

                if (*ss).stat_score >= -102 && (*ss.sub(1)).stat_score < -114 {
                    r -= 1;
                } else if (*ss.sub(1)).stat_score >= -116 && (*ss).stat_score < -154 {
                    r += 1;
                }

                r -= (*ss).stat_score / 16384;
            } else if depth < 8 && move_count > 2 {
                r += 1;
            }

            let d = clamp(new_depth - r, 1, new_depth);
            value = -search::<false>(pos, ss.add(1), -(alpha + 1), -alpha, d, true);
            do_full_depth_search = value > alpha && d != new_depth;
            did_lmr = true;
        } else {
            value = best_value;
            do_full_depth_search = !PV_NODE || move_count > 1;
            did_lmr = false;
        }

        if do_full_depth_search {
            value = -search::<false>(pos, ss.add(1), -(alpha + 1), -alpha, new_depth, !cut_node);
            if did_lmr && !capture_or_promotion {
                let mut bonus = if value > alpha {
                    stat_bonus(new_depth)
                } else {
                    -stat_bonus(new_depth)
                };
                if mv == (*ss).killers[0] {
                    bonus += bonus / 4;
                }
                update_continuation_histories(ss, moved_piece, to_sq(mv), bonus);
            }
        }

        if PV_NODE && (move_count == 1 || (value > alpha && (root_node || value < beta))) {
            (*ss.add(1)).pv = pv.as_mut_ptr();
            *(*ss.add(1)).pv = MOVE_NONE;
            value = -search::<true>(pos, ss.add(1), -beta, -alpha, new_depth, false);
        }

        pos.undo_move(mv);

        if THREADS.stop.load(Ordering::Relaxed) {
            return VALUE_ZERO;
        }

        if root_node {
            if let Some(rm) = (*this_thread).root_moves.iter_mut().find(|r| r.pv[0] == mv) {
                if move_count == 1 || value > alpha {
                    rm.score = value;
                    rm.sel_depth = (*this_thread).sel_depth;
                    rm.pv.truncate(1);
                    let mut m_ptr = (*ss.add(1)).pv;
                    while !m_ptr.is_null() && *m_ptr != MOVE_NONE {
                        rm.pv.push(*m_ptr);
                        m_ptr = m_ptr.add(1);
                    }
                    if move_count > 1 {
                        (*this_thread).best_move_changes.fetch_add(1, Ordering::Relaxed);
                    }
                } else {
                    rm.score = -VALUE_INFINITE;
                }
            }
        }

        if value > best_value {
            best_value = value;
            if value > alpha {
                best_move = mv;
                if PV_NODE && !root_node {
                    update_pv((*ss).pv, mv, (*ss.add(1)).pv);
                }
                if PV_NODE && value < beta {
                    alpha = value;
                } else {
                    (*ss).stat_score = 0;
                    break;
                }
            }
        }

        if mv != best_move {
            if capture_or_promotion && capture_count < 32 {
                captures_searched[capture_count] = mv;
                capture_count += 1;
            } else if !capture_or_promotion && quiet_count < 64 {
                quiets_searched[quiet_count] = mv;
                quiet_count += 1;
            }
        }
    }

    if move_count == 0 {
        best_value = if excluded_move != MOVE_NONE {
            alpha
        } else if in_check {
            mated_in((*ss).ply)
        } else {
            VALUE_DRAW
        };
    } else if best_move != MOVE_NONE {
        update_all_stats(
            pos,
            ss,
            best_move,
            best_value,
            beta,
            prev_sq,
            &quiets_searched[..quiet_count],
            &captures_searched[..capture_count],
            depth,
        );
    } else if (depth >= 3 || PV_NODE) && !prior_capture {
        update_continuation_histories(ss.sub(1), pos.piece_on(prev_sq), prev_sq, stat_bonus(depth));
    }

    if PV_NODE {
        best_value = best_value.min(max_value);
    }

    if excluded_move == MOVE_NONE {
        let bound = if best_value >= beta {
            BOUND_LOWER
        } else if PV_NODE && best_move != MOVE_NONE {
            BOUND_EXACT
        } else {
            BOUND_UPPER
        };
        ttw.write(
            pos_key,
            value_to_tt(best_value, (*ss).ply),
            tt_pv,
            bound,
            depth,
            best_move,
            (*ss).static_eval,
            TT.generation(),
        );
    }

    best_value
}

unsafe fn qsearch<const PV_NODE: bool>(
    pos: &mut Position,
    ss: *mut Stack,
    mut alpha: Value,
    beta: Value,
    depth: Depth,
) -> Value {
    let mut pv = [MOVE_NONE; MAX_PLY + 1];
    let mut st = StateInfo::default();
    let old_alpha = alpha;

    if PV_NODE {
        (*ss.add(1)).pv = pv.as_mut_ptr();
        *(*ss).pv = MOVE_NONE;
    }

    let this_thread = pos.this_thread();
    (*ss.add(1)).ply = (*ss).ply + 1;
    let mut best_move = MOVE_NONE;
    let in_check = pos.checkers() != 0;
    let mut move_count = 0;

    if pos.is_draw((*ss).ply) || (*ss).ply >= MAX_PLY as i32 {
        return if (*ss).ply >= MAX_PLY as i32 && !in_check {
            evaluate(pos)
        } else {
            VALUE_DRAW
        };
    }

    let tt_depth = if in_check {
        DEPTH_QS_CHECKS
    } else {
        DEPTH_QS_NO_CHECKS
    };

    let pos_key = pos.key();
    let (tt_hit, tte, ttw) = TT.probe(pos_key);
    let tt_value = if tt_hit {
        value_from_tt(tte.value, (*ss).ply, pos.rule50_count())
    } else {
        VALUE_NONE
    };
    let tt_move = if tt_hit { tte.mv } else { MOVE_NONE };
    let pv_hit = tt_hit && tte.is_pv;

    if !PV_NODE
        && tt_hit
        && tte.depth >= tt_depth
        && tt_value != VALUE_NONE
        && (if tt_value >= beta {
            (tte.bound & BOUND_LOWER) != 0
        } else {
            (tte.bound & BOUND_UPPER) != 0
        })
    {
        return tt_value;
    }

    let mut best_value;
    let futility_base;

    if in_check {
        (*ss).static_eval = VALUE_NONE;
        best_value = -VALUE_INFINITE;
        futility_base = -VALUE_INFINITE;
    } else {
        if tt_hit {
            best_value = tte.eval;
            if best_value == VALUE_NONE {
                best_value = evaluate(pos);
            }
            (*ss).static_eval = best_value;
            if tt_value != VALUE_NONE
                && (tte.bound & if tt_value > best_value { BOUND_LOWER } else { BOUND_UPPER }) != 0
            {
                best_value = tt_value;
            }
        } else {
            best_value = if (*ss.sub(1)).current_move != MOVE_NULL {
                evaluate(pos)
            } else {
                -(*ss.sub(1)).static_eval + 2 * evaluate::TEMPO
            };
            (*ss).static_eval = best_value;
        }

        if best_value >= beta {
            if !tt_hit {
                ttw.write(
                    pos_key,
                    value_to_tt(best_value, (*ss).ply),
                    pv_hit,
                    BOUND_LOWER,
                    DEPTH_NONE,
                    MOVE_NONE,
                    (*ss).static_eval,
                    TT.generation(),
                );
            }
            return best_value;
        }

        if PV_NODE && best_value > alpha {
            alpha = best_value;
        }
        futility_base = best_value + 154;
    }

    let cont_hist: [*const PieceToHistory; 6] = [
        (*ss.sub(1)).continuation_history,
        (*ss.sub(2)).continuation_history,
        std::ptr::null(),
        (*ss.sub(4)).continuation_history,
        std::ptr::null(),
        (*ss.sub(6)).continuation_history,
    ];

    let mut mp = MovePicker::new_qsearch(
        pos,
        tt_move,
        depth,
        &(*this_thread).main_history,
        &(*this_thread).capture_history,
        &cont_hist,
        to_sq((*ss.sub(1)).current_move),
    );

    loop {
        let mv = mp.next_move(false);
        if mv == MOVE_NONE {
            break;
        }

        let gives_check = pos.gives_check(mv);
        let capture_or_promotion = pos.capture_or_promotion(mv);
        move_count += 1;

        if !in_check && !gives_check && futility_base > -VALUE_KNOWN_WIN && !pos.advanced_pawn_push(mv) {
            let futility_value = futility_base + PIECE_VALUE[EG][pos.piece_on(to_sq(mv))];
            if futility_value <= alpha {
                best_value = best_value.max(futility_value);
                continue;
            }
            if futility_base <= alpha && !pos.see_ge(mv, VALUE_ZERO + 1) {
                best_value = best_value.max(futility_base);
                continue;
            }
        }

        let evasion_prunable = in_check
            && (depth != 0 || move_count > 2)
            && best_value > VALUE_MATED_IN_MAX_PLY
            && !pos.capture(mv);

        if (!in_check || evasion_prunable) && !pos.see_ge(mv, VALUE_ZERO) {
            continue;
        }

        prefetch(TT.first_entry(pos.key_after(mv)));

        if !pos.legal(mv) {
            move_count -= 1;
            continue;
        }

        (*ss).current_move = mv;
        (*ss).continuation_history = &mut (*this_thread).continuation_history[in_check as usize]
            [capture_or_promotion as usize][pos.moved_piece(mv)][to_sq(mv)];

        pos.do_move_check(mv, &mut st, gives_check);
        let value = -qsearch::<PV_NODE>(pos, ss.add(1), -beta, -alpha, depth - 1);
        pos.undo_move(mv);

        if value > best_value {
            best_value = value;
            if value > alpha {
                best_move = mv;
                if PV_NODE {
                    update_pv((*ss).pv, mv, (*ss.add(1)).pv);
                }
                if PV_NODE && value < beta {
                    alpha = value;
                } else {
                    break;
                }
            }
        }
    }

    if in_check && best_value == -VALUE_INFINITE {
        return mated_in((*ss).ply);
    }

    let bound = if best_value >= beta {
        BOUND_LOWER
    } else if PV_NODE && best_value > old_alpha {
        BOUND_EXACT
    } else {
        BOUND_UPPER
    };
    ttw.write(
        pos_key,
        value_to_tt(best_value, (*ss).ply),
        pv_hit,
        bound,
        tt_depth,
        best_move,
        (*ss).static_eval,
        TT.generation(),
    );

    best_value
}

#[inline]
fn value_to_tt(v: Value, ply: i32) -> Value {
    if v >= VALUE_MATE_IN_MAX_PLY {
        v + ply
    } else if v <= VALUE_MATED_IN_MAX_PLY {
        v - ply
    } else {
        v
    }
}

#[inline]
fn value_from_tt(v: Value, ply: i32, r50c: i32) -> Value {
    if v == VALUE_NONE {
        VALUE_NONE
    } else if v >= VALUE_MATE_IN_MAX_PLY {
        if VALUE_MATE - v > 99 - r50c { VALUE_MATE_IN_MAX_PLY } else { v - ply }
    } else if v <= VALUE_MATED_IN_MAX_PLY {
        if VALUE_MATE + v > 99 - r50c { VALUE_MATED_IN_MAX_PLY } else { v + ply }
    } else {
        v
    }
}

unsafe fn update_pv(mut pv: *mut Move, mv: Move, mut child_pv: *mut Move) {
    *pv = mv;
    pv = pv.add(1);
    while !child_pv.is_null() && *child_pv != MOVE_NONE {
        *pv = *child_pv;
        pv = pv.add(1);
        child_pv = child_pv.add(1);
    }
    *pv = MOVE_NONE;
}

unsafe fn update_continuation_histories(ss: *mut Stack, pc: Piece, to: Square, bonus: i32) {
    for &i in &[1usize, 2, 4, 6] {
        if is_ok_move((*ss.sub(i)).current_move) {
            stats_update(&mut (*(*ss.sub(i)).continuation_history)[pc][to], bonus, PIECE_TO_D);
        }
    }
}

unsafe fn update_quiet_stats(pos: &Position, ss: *mut Stack, mv: Move, bonus: i32) {
    if (*ss).killers[0] != mv {
        (*ss).killers[1] = (*ss).killers[0];
        (*ss).killers[0] = mv;
    }

    let us = pos.side_to_move();
    let this_thread = pos.this_thread();
    stats_update(&mut (*this_thread).main_history[us][from_to(mv)], bonus, BUTTERFLY_D);
    update_continuation_histories(ss, pos.moved_piece(mv), to_sq(mv), bonus);

    if type_of(pos.moved_piece(mv)) != PAWN {
        stats_update(&mut (*this_thread).main_history[us][from_to(reverse_move(mv))], -bonus, BUTTERFLY_D);
    }

    if is_ok_move((*ss.sub(1)).current_move) {
        let prev_sq = to_sq((*ss.sub(1)).current_move);
        (*this_thread).counter_moves[pos.piece_on(prev_sq)][prev_sq] = mv;
    }
}

unsafe fn update_all_stats(
    pos: &Position,
    ss: *mut Stack,
    best_move: Move,
    best_value: Value,
    beta: Value,
    prev_sq: Square,
    quiets_searched: &[Move],
    captures_searched: &[Move],
    depth: Depth,
) {
    let us = pos.side_to_move();
    let this_thread = pos.this_thread();
    let moved_piece = pos.moved_piece(best_move);
    let captured = type_of(pos.piece_on(to_sq(best_move)));

    let bonus1 = stat_bonus(depth + 1);
    let bonus2 = if best_value > beta + PAWN_VALUE_MG {
        bonus1
    } else {
        stat_bonus(depth)
    };

    if !pos.capture_or_promotion(best_move) {
        update_quiet_stats(pos, ss, best_move, bonus2);
        for &m in quiets_searched {
            stats_update(&mut (*this_thread).main_history[us][from_to(m)], -bonus2, BUTTERFLY_D);
            update_continuation_histories(ss, pos.moved_piece(m), to_sq(m), -bonus2);
        }
    } else {
        stats_update(&mut (*this_thread).capture_history[moved_piece][to_sq(best_move)][captured], bonus1, CAPTURE_D);
    }

    if ((*ss.sub(1)).move_count == 1 || (*ss.sub(1)).current_move == (*ss.sub(1)).killers[0])
        && pos.captured_piece() == NO_PIECE
    {
        update_continuation_histories(ss.sub(1), pos.piece_on(prev_sq), prev_sq, -bonus1);
    }

    for &m in captures_searched {
        let mp = pos.moved_piece(m);
        let cap = type_of(pos.piece_on(to_sq(m)));
        stats_update(&mut (*this_thread).capture_history[mp][to_sq(m)][cap], -bonus1, CAPTURE_D);
    }
}

fn check_time(th: &mut Thread) {
    th.calls_cnt -= 1;
    if th.calls_cnt > 0 {
        return;
    }

    unsafe {
        th.calls_cnt = if LIMITS.nodes != 0 {
            1024.min((LIMITS.nodes / 1024) as i32)
        } else {
            1024
        };

        static mut LAST_INFO_TIME: TimePoint = 0;
        let elapsed = TIME.elapsed();
        let tick = LIMITS.start_time + elapsed;
        if tick - LAST_INFO_TIME >= 1000 {
            LAST_INFO_TIME = tick;
            dbg_print();
            #[cfg(target_arch = "wasm32")]
            if th.root_depth > 0 && !th.root_moves.is_empty() && th as *mut Thread == THREADS.main() {
                sync_println(&pv_info(
                    &th.root_pos,
                    th.root_depth,
                    -VALUE_INFINITE,
                    VALUE_INFINITE,
                ));
            }
        }

        if th.ponder.load(Ordering::Relaxed) {
            return;
        }

        if (LIMITS.use_time_management() && (elapsed > TIME.maximum() - 10 || th.stop_on_ponderhit))
            || (LIMITS.movetime != 0 && elapsed >= LIMITS.movetime)
            || (LIMITS.nodes != 0 && THREADS.nodes_searched() >= LIMITS.nodes as u64)
        {
            THREADS.stop.store(true, Ordering::Relaxed);
        }
    }
}

pub fn pv_info(pos: &Position, depth: Depth, alpha: Value, beta: Value) -> String {
    unsafe {
        let mut out = String::new();
        let elapsed = TIME.elapsed() + 1;
        let th = &*pos.this_thread();
        let root_moves = &th.root_moves;
        let pv_idx = th.pv_idx;
        let multi_pv = (ucioption::get_int("MultiPV") as usize).min(root_moves.len());
        let nodes_searched = THREADS.nodes_searched();
        let tb_hits = THREADS.tb_hits();

        for i in 0..multi_pv {
            let updated = root_moves[i].score != -VALUE_INFINITE;
            if depth == 1 && !updated {
                continue;
            }
            let d = if updated { depth } else { depth - 1 };
            let v = if updated { root_moves[i].score } else { root_moves[i].previous_score };

            if !out.is_empty() {
                out.push('\n');
            }

            out.push_str(&format!(
                "info depth {} seldepth {} multipv {} score {}",
                d,
                root_moves[i].sel_depth,
                i + 1,
                uci::value(v)
            ));

            if i == pv_idx {
                if v >= beta {
                    out.push_str(" lowerbound");
                } else if v <= alpha {
                    out.push_str(" upperbound");
                }
            }

            out.push_str(&format!(
                " nodes {} nps {}",
                nodes_searched,
                nodes_searched * 1000 / elapsed as u64
            ));

            if elapsed > 1000 {
                out.push_str(&format!(" hashfull {}", TT.hashfull()));
            }

            out.push_str(&format!(" tbhits {} time {} pv", tb_hits, elapsed));

            for &m in &root_moves[i].pv {
                out.push(' ');
                out.push_str(&uci::move_str(m, pos.is_chess960()));
            }
        }
        out
    }
}
