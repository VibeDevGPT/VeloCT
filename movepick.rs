use crate::bitboard::square_bb;
use crate::movegen::*;
use crate::position::Position;
use crate::psqt::PIECE_VALUE;
use crate::types::*;

pub type ButterflyHistory = [[i16; SQUARE_NB * SQUARE_NB]; COLOR_NB];
pub type CounterMoveHistory = [[Move; SQUARE_NB]; PIECE_NB];
pub type CapturePieceToHistory = [[[i16; PIECE_TYPE_NB]; SQUARE_NB]; PIECE_NB];
pub type PieceToHistory = [[i16; SQUARE_NB]; PIECE_NB];
pub type ContinuationHistory = [[PieceToHistory; SQUARE_NB]; PIECE_NB];

pub const BUTTERFLY_D: i32 = 10692;
pub const CAPTURE_D: i32 = 10692;
pub const PIECE_TO_D: i32 = 29952;
pub const LOW_PLY_HISTORY_SIZE: usize = 5;

const QUIET_SPLIT_THRESHOLD: i32 = -14000;
const SAFE_CHECK_BONUS: i32 = 16384;

#[inline(always)]
pub fn stats_update(slot: &mut i16, delta: i32, gravity_limit: i32) {
    debug_assert!(delta.abs() <= gravity_limit);
    let current = *slot as i32;
    *slot = (current + delta - current * delta.abs() / gravity_limit) as i16;
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum Stage {
    MainHash,
    GenCaptures,
    YieldGoodCaptures,
    GenQuiets,
    YieldGoodQuiets,
    YieldBadCaptures,
    YieldBadQuiets,
    EvasionHash,
    GenEvasions,
    YieldEvasions,
    ProbCutHash,
    GenProbCut,
    YieldProbCut,
    QSearchHash,
    GenQCaptures,
    YieldQCaptures,
    Done,
}

fn partial_sort_desc(list: &mut [ExtMove], min_score: i32) {
    let mut sorted_tail = 0usize;
    for i in 1..list.len() {
        if list[i].value >= min_score {
            let item = list[i];
            sorted_tail += 1;
            list[i] = list[sorted_tail];
            let mut j = sorted_tail;
            while j > 0 && list[j - 1].value < item.value {
                list[j] = list[j - 1];
                j -= 1;
            }
            list[j] = item;
        }
    }
}

pub struct MovePicker<'a> {
    pos: *const Position,
    butterfly: Option<&'a ButterflyHistory>,
    captures: &'a CapturePieceToHistory,
    cont_hist: Option<&'a [*const PieceToHistory; 6]>,
    hash_move: Move,
    cursor: usize,
    limit: usize,
    bad_cap_end: usize,
    cap_end: usize,
    total_end: usize,
    stage: Stage,
    see_cutoff: Value,
    depth: Depth,
    prune_quiets: bool,
    buf: [ExtMove; MAX_MOVES],
}

impl<'a> MovePicker<'a> {
    #[inline(always)]
    fn board(&self) -> &Position {
        unsafe { &*self.pos }
    }

    pub fn new_main(
        pos: *const Position,
        hash_mv: Move,
        depth: Depth,
        butterfly: &'a ButterflyHistory,
        captures: &'a CapturePieceToHistory,
        cont_hist: &'a [*const PieceToHistory; 6],
        _counter: Move,
        _killers: [Move; 2],
    ) -> Self {
        debug_assert!(depth > 0);
        let board = unsafe { &*pos };
        let valid_hash = hash_mv != MOVE_NONE && board.pseudo_legal(hash_mv);
        let stage = match (board.checkers() != 0, valid_hash) {
            (true, true) => Stage::EvasionHash,
            (true, false) => Stage::GenEvasions,
            (false, true) => Stage::MainHash,
            (false, false) => Stage::GenCaptures,
        };

        Self {
            pos,
            butterfly: Some(butterfly),
            captures,
            cont_hist: Some(cont_hist),
            hash_move: if valid_hash { hash_mv } else { MOVE_NONE },
            cursor: 0,
            limit: 0,
            bad_cap_end: 0,
            cap_end: 0,
            total_end: 0,
            stage,
            see_cutoff: 0,
            depth,
            prune_quiets: false,
            buf: [ExtMove::default(); MAX_MOVES],
        }
    }

    pub fn new_qsearch(
        pos: *const Position,
        hash_mv: Move,
        depth: Depth,
        butterfly: &'a ButterflyHistory,
        captures: &'a CapturePieceToHistory,
        cont_hist: &'a [*const PieceToHistory; 6],
        _recapture_sq: Square,
    ) -> Self {
        debug_assert!(depth <= 0);
        let board = unsafe { &*pos };
        let in_check = board.checkers() != 0;
        let valid_hash = hash_mv != MOVE_NONE
            && board.pseudo_legal(hash_mv)
            && (in_check || board.capture(hash_mv));
        let stage = match (in_check, valid_hash) {
            (true, true) => Stage::EvasionHash,
            (true, false) => Stage::GenEvasions,
            (false, true) => Stage::QSearchHash,
            (false, false) => Stage::GenQCaptures,
        };

        Self {
            pos,
            butterfly: Some(butterfly),
            captures,
            cont_hist: Some(cont_hist),
            hash_move: if valid_hash { hash_mv } else { MOVE_NONE },
            cursor: 0,
            limit: 0,
            bad_cap_end: 0,
            cap_end: 0,
            total_end: 0,
            stage,
            see_cutoff: 0,
            depth,
            prune_quiets: false,
            buf: [ExtMove::default(); MAX_MOVES],
        }
    }

    pub fn new_probcut(
        pos: *const Position,
        hash_mv: Move,
        see_cutoff: Value,
        captures: &'a CapturePieceToHistory,
    ) -> Self {
        let board = unsafe { &*pos };
        debug_assert!(board.checkers() == 0);
        let valid_hash = hash_mv != MOVE_NONE && board.capture(hash_mv) && board.pseudo_legal(hash_mv);

        Self {
            pos,
            butterfly: None,
            captures,
            cont_hist: None,
            hash_move: if valid_hash { hash_mv } else { MOVE_NONE },
            cursor: 0,
            limit: 0,
            bad_cap_end: 0,
            cap_end: 0,
            total_end: 0,
            stage: if valid_hash { Stage::ProbCutHash } else { Stage::GenProbCut },
            see_cutoff,
            depth: 0,
            prune_quiets: false,
            buf: [ExtMove::default(); MAX_MOVES],
        }
    }

    #[inline(always)]
    pub fn skip_quiet_moves(&mut self) {
        self.prune_quiets = true;
    }

    fn score_captures(&mut self) {
        let board = unsafe { &*self.pos };
        for item in &mut self.buf[self.cursor..self.limit] {
            let to = to_sq(item.mv);
            let piece = board.moved_piece(item.mv);
            let victim = board.piece_on(to);
            item.value = self.captures[piece][to][type_of(victim)] as i32
                + 7 * PIECE_VALUE[MG][victim];
        }
    }

    fn score_quiets(&mut self) {
        let board = unsafe { &*self.pos };
        let side = board.side_to_move();
        let bf = self.butterfly.unwrap();
        let ch = self.cont_hist.unwrap();

        for item in &mut self.buf[self.cursor..self.limit] {
            let mv = item.mv;
            let to = to_sq(mv);
            let piece = board.moved_piece(mv);

            let mut hist = 2 * bf[side][from_to(mv)] as i32;
            for &idx in &[0usize, 1, 2, 3, 5] {
                if !ch[idx].is_null() {
                    hist += unsafe { (*ch[idx])[piece][to] as i32 };
                }
            }

            if (board.check_squares(type_of(piece)) & square_bb(to)) != 0
                && board.see_ge(mv, -75)
            {
                hist += SAFE_CHECK_BONUS;
            }
            item.value = hist;
        }
    }

    fn score_evasions(&mut self) {
        let board = unsafe { &*self.pos };
        let side = board.side_to_move();
        let bf = self.butterfly.unwrap();
        let ch = self.cont_hist.unwrap();

        for item in &mut self.buf[self.cursor..self.limit] {
            let mv = item.mv;
            let to = to_sq(mv);
            if board.capture(mv) {
                item.value = PIECE_VALUE[MG][board.piece_on(to)] + (1 << 28);
            } else {
                let piece = board.moved_piece(mv);
                let cont = if !ch[0].is_null() {
                    unsafe { (*ch[0])[piece][to] as i32 }
                } else {
                    0
                };
                item.value = bf[side][from_to(mv)] as i32 + cont;
            }
        }
    }

    #[inline(always)]
    fn pop_matching<F>(&mut self, mut predicate: F) -> Move
    where
        F: FnMut(usize, &mut Self) -> bool,
    {
        while self.cursor < self.limit {
            let idx = self.cursor;
            let mv = self.buf[idx].mv;
            self.cursor += 1;
            if mv != self.hash_move && predicate(idx, self) {
                return mv;
            }
        }
        MOVE_NONE
    }

    pub fn next_move(&mut self, skip_quiets: bool) -> Move {
        if skip_quiets {
            self.prune_quiets = true;
        }

        loop {
            match self.stage {
                Stage::MainHash => {
                    self.stage = Stage::GenCaptures;
                    return self.hash_move;
                }
                Stage::EvasionHash => {
                    self.stage = Stage::GenEvasions;
                    return self.hash_move;
                }
                Stage::ProbCutHash => {
                    self.stage = Stage::GenProbCut;
                    return self.hash_move;
                }
                Stage::QSearchHash => {
                    self.stage = Stage::GenQCaptures;
                    return self.hash_move;
                }
                Stage::GenCaptures | Stage::GenProbCut | Stage::GenQCaptures => {
                    self.cursor = 0;
                    self.bad_cap_end = 0;
                    let board = unsafe { &*self.pos };
                    let count = generate_captures(board, &mut self.buf, 0);
                    self.limit = count;
                    self.cap_end = count;
                    self.score_captures();
                    partial_sort_desc(&mut self.buf[0..count], i32::MIN);
                    self.stage = match self.stage {
                        Stage::GenCaptures => Stage::YieldGoodCaptures,
                        Stage::GenProbCut => Stage::YieldProbCut,
                        _ => Stage::YieldQCaptures,
                    };
                }
                Stage::YieldGoodCaptures => {
                    let mv = self.pop_matching(|idx, this| {
                        let entry = this.buf[idx];
                        if this.board().see_ge(entry.mv, -entry.value / 18) {
                            true
                        } else {
                            this.buf.swap(this.bad_cap_end, idx);
                            this.bad_cap_end += 1;
                            false
                        }
                    });
                    if mv != MOVE_NONE {
                        return mv;
                    }
                    self.stage = Stage::GenQuiets;
                }
                Stage::GenQuiets => {
                    if !self.prune_quiets {
                        self.cursor = self.cap_end;
                        let board = unsafe { &*self.pos };
                        let end = generate_quiets(board, &mut self.buf, self.cursor);
                        self.limit = end;
                        self.total_end = end;
                        self.score_quiets();
                        partial_sort_desc(
                            &mut self.buf[self.cursor..self.limit],
                            -3560 * self.depth,
                        );
                    }
                    self.stage = Stage::YieldGoodQuiets;
                }
                Stage::YieldGoodQuiets => {
                    if !self.prune_quiets {
                        let mv = self.pop_matching(|idx, this| this.buf[idx].value > QUIET_SPLIT_THRESHOLD);
                        if mv != MOVE_NONE {
                            return mv;
                        }
                    }
                    self.cursor = 0;
                    self.limit = self.bad_cap_end;
                    self.stage = Stage::YieldBadCaptures;
                }
                Stage::YieldBadCaptures => {
                    let mv = self.pop_matching(|_, _| true);
                    if mv != MOVE_NONE {
                        return mv;
                    }
                    self.cursor = self.cap_end;
                    self.limit = self.total_end;
                    self.stage = Stage::YieldBadQuiets;
                }
                Stage::YieldBadQuiets => {
                    if self.prune_quiets {
                        self.stage = Stage::Done;
                        return MOVE_NONE;
                    }
                    return self.pop_matching(|idx, this| this.buf[idx].value <= QUIET_SPLIT_THRESHOLD);
                }
                Stage::GenEvasions => {
                    self.cursor = 0;
                    let board = unsafe { &*self.pos };
                    let end = generate_evasions(board, &mut self.buf, 0);
                    self.limit = end;
                    self.total_end = end;
                    self.score_evasions();
                    partial_sort_desc(&mut self.buf[0..end], i32::MIN);
                    self.stage = Stage::YieldEvasions;
                }
                Stage::YieldEvasions | Stage::YieldQCaptures => {
                    return self.pop_matching(|_, _| true);
                }
                Stage::YieldProbCut => {
                    let cutoff = self.see_cutoff;
                    return self.pop_matching(|idx, this| this.board().see_ge(this.buf[idx].mv, cutoff));
                }
                Stage::Done => return MOVE_NONE,
            }
        }
    }
}
