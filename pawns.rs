use crate::bitboard::*;
use crate::position::Position;
use crate::types::*;

pub const PAWNS_TABLE_SIZE: usize = 131072;

#[inline(always)]
const fn pair(mg: i32, eg: i32) -> Score {
    make_score(mg, eg)
}

const PENALTY_BACKWARD: Score = pair(6, 19);
const PENALTY_DOUBLED: Score = pair(11, 51);
const PENALTY_DOUBLED_EARLY: Score = pair(17, 7);
const PENALTY_ISOLATED: Score = pair(1, 20);
const PENALTY_WEAK_LEVER: Score = pair(2, 57);
const PENALTY_WEAK_UNOPPOSED: Score = pair(15, 18);

const BLOCKED_BONUS: [Score; 2] = [pair(-19, -8), pair(-7, 3)];

const STORM_BLOCKED: [Score; RANK_NB] = [
    pair(0, 0), pair(0, 0), pair(64, 75), pair(-3, 14),
    pair(-12, 19), pair(-7, 4), pair(-10, 5), pair(0, 0),
];

const CONNECTED_RANK: [i32; RANK_NB] = [0, 3, 7, 7, 15, 54, 86, 0];

const SHELTER_TABLE: [[Value; RANK_NB]; FILE_NB / 2] = [
    [ -2, 85,  95,  53,  39,  23,   25, 0],
    [-55, 64,  32, -55, -30, -11,  -61, 0],
    [-11, 75,  19,  -6,  26,   9,  -47, 0],
    [-41, -11, -27, -58, -42, -66, -163, 0],
];

const STORM_OPEN: [[Value; RANK_NB]; FILE_NB / 2] = [
    [ 94, -280, -170, 90, 59,  47,  53, 0],
    [ 43,  -17,  128, 39, 26, -17,  15, 0],
    [ -9,   62,  170, 34, -5, -20, -11, 0],
    [-27,  -19,  106, 10,  2, -13, -24, 0],
];

const KING_FILE_PENALTY: [[Score; 2]; 2] = [
    [pair(-18, 11), pair(-6, -3)],
    [pair(0, 0), pair(5, -4)],
];

#[derive(Copy, Clone)]
pub struct Entry {
    key: Key,
    scores: [Score; COLOR_NB],
    passed: [Bitboard; COLOR_NB],
    attacks: [Bitboard; COLOR_NB],
    attack_span: [Bitboard; COLOR_NB],
    cached_king: [Square; COLOR_NB],
    cached_safety: [Score; COLOR_NB],
    cached_castle: [i32; COLOR_NB],
    blocked_pawns: i32,
}

impl Default for Entry {
    fn default() -> Self {
        Self {
            key: 0,
            scores: [0; COLOR_NB],
            passed: [0; COLOR_NB],
            attacks: [0; COLOR_NB],
            attack_span: [0; COLOR_NB],
            cached_king: [SQ_NONE; COLOR_NB],
            cached_safety: [0; COLOR_NB],
            cached_castle: [0; COLOR_NB],
            blocked_pawns: 0,
        }
    }
}

impl Entry {
    #[inline(always)]
    pub fn pawn_score(&self, c: Color) -> Score { self.scores[c] }
    #[inline(always)]
    pub fn pawn_attacks(&self, c: Color) -> Bitboard { self.attacks[c] }
    #[inline(always)]
    pub fn passed_pawns(&self, c: Color) -> Bitboard { self.passed[c] }
    #[inline(always)]
    pub fn pawn_attacks_span(&self, c: Color) -> Bitboard { self.attack_span[c] }
    #[inline(always)]
    pub fn passed_count(&self) -> i32 { popcount(self.passed[WHITE] | self.passed[BLACK]) }
    #[inline(always)]
    pub fn blocked_count(&self) -> i32 { self.blocked_pawns }

    #[inline(always)]
    pub fn king_safety<const US: Color>(&mut self, pos: &Position) -> Score {
        let ksq = pos.king_square(US);
        let cr = pos.castling_rights(US);
        if self.cached_king[US] != ksq || self.cached_castle[US] != cr {
            self.cached_safety[US] = self.compute_king_safety::<US>(pos);
        }
        self.cached_safety[US]
    }

    fn shelter_score<const US: Color>(&self, pos: &Position, ksq: Square) -> Score {
        let opp = US ^ 1;
        let zone = pos.pieces_pt(PAWN) & !forward_ranks_bb(opp, ksq);
        let friendly = zone & pos.pieces_c(US) & !self.attacks[opp];
        let hostile = zone & pos.pieces_c(opp);

        let mut total = pair(5, 5);
        let mid_file = file_of(ksq).clamp(FILE_B, FILE_G);

        for f in (mid_file - 1)..=(mid_file + 1) {
            let f_mask = file_bb_f(f);
            let our_rank = match friendly & f_mask {
                0 => 0,
                bb => relative_rank_sq(US, frontmost_sq(opp, bb)),
            };
            let opp_rank = match hostile & f_mask {
                0 => 0,
                bb => relative_rank_sq(US, frontmost_sq(opp, bb)),
            };

            let edge = edge_distance(f);
            total = total.wrapping_add(pair(SHELTER_TABLE[edge][our_rank], 0));

            if our_rank != 0 && our_rank == opp_rank - 1 {
                total = total.wrapping_sub(STORM_BLOCKED[opp_rank]);
            } else {
                total = total.wrapping_sub(pair(STORM_OPEN[edge][opp_rank], 0));
            }
        }

        let us_open = pos.is_on_semiopen_file(US, ksq) as usize;
        let opp_open = pos.is_on_semiopen_file(opp, ksq) as usize;
        total.wrapping_sub(KING_FILE_PENALTY[us_open][opp_open])
    }

    fn compute_king_safety<const US: Color>(&mut self, pos: &Position) -> Score {
        let ksq = pos.king_square(US);
        self.cached_king[US] = ksq;
        self.cached_castle[US] = pos.castling_rights(US);

        let mut best = self.shelter_score::<US>(pos, ksq);
        let (oo, ooo) = if US == WHITE {
            (WHITE_OO, WHITE_OOO)
        } else {
            (BLACK_OO, BLACK_OOO)
        };

        if pos.can_castle(oo) {
            let cand = self.shelter_score::<US>(pos, relative_square(US, SQ_G1));
            if mg_value(cand) > mg_value(best) {
                best = cand;
            }
        }
        if pos.can_castle(ooo) {
            let cand = self.shelter_score::<US>(pos, relative_square(US, SQ_C1));
            if mg_value(cand) > mg_value(best) {
                best = cand;
            }
        }

        let mut pawns = pos.pieces_cp(US, PAWN);
        let mut nearest = 6i32;
        if (pawns & attacks_bb_king(ksq)) != 0 {
            nearest = 1;
        } else {
            while pawns != 0 {
                nearest = nearest.min(distance_sq(ksq, pop_lsb(&mut pawns)));
            }
        }

        best.wrapping_sub(pair(0, 16 * nearest))
    }

    fn eval_side<const US: Color>(&mut self, pos: &Position) -> Score {
        let opp = US ^ 1;
        let up = if US == WHITE { NORTH } else { SOUTH };
        let down = -up;

        let ours = pos.pieces_cp(US, PAWN);
        let theirs = pos.pieces_cp(opp, PAWN);
        let opp_dbl_atk = pawn_double_attacks_bb_c(opp, theirs);

        self.passed[US] = 0;
        self.cached_king[US] = SQ_NONE;
        let atk = pawn_attacks_bb_c(US, ours);
        self.attacks[US] = atk;
        self.attack_span[US] = atk;
        self.blocked_pawns += popcount(shift_bb(up, ours) & (theirs | opp_dbl_atk));

        let mut score: Score = 0;
        let mut rem = ours;

        while rem != 0 {
            let sq = pop_lsb(&mut rem);
            let r = relative_rank_sq(US, sq);
            let ahead = (sq as i32 + up) as Square;
            let behind = (sq as i32 - up) as Square;

            let opposed = theirs & forward_file_bb(US, sq);
            let blocked = theirs & square_bb(ahead);
            let stoppers = theirs & passed_pawn_span(US, sq);
            let lever = theirs & pawn_attacks_sq(US, sq);
            let lever_push = theirs & pawn_attacks_sq(US, ahead);
            let doubled = ours & square_bb(behind);
            let neighbors = ours & adjacent_files_bb(sq);
            let phalanx = neighbors & rank_bb_s(sq);
            let support = neighbors & rank_bb_s(behind);

            if doubled != 0
                && (ours & shift_bb(down, theirs | pawn_attacks_bb_c(opp, theirs))) == 0
            {
                score = score.wrapping_sub(PENALTY_DOUBLED_EARLY);
            }

            let backward = (neighbors & forward_ranks_bb(opp, ahead)) == 0
                && (lever_push | blocked) != 0;

            if !backward && blocked == 0 {
                self.attack_span[US] |= pawn_attack_span(US, sq);
            }

            let is_passed = ((stoppers ^ lever) == 0
                || ((stoppers ^ lever_push) == 0 && popcount(phalanx) >= popcount(lever_push))
                || (stoppers == blocked
                    && r >= RANK_5
                    && (shift_bb(up, support) & !(theirs | opp_dbl_atk)) != 0))
                && (forward_file_bb(US, sq) & ours) == 0;

            if is_passed {
                self.passed[US] |= square_bb(sq);
            }

            if (support | phalanx) != 0 {
                let v = CONNECTED_RANK[r] * (2 + (phalanx != 0) as i32 - (opposed != 0) as i32)
                    + 22 * popcount(support);
                score = score.wrapping_add(pair(v, v * (r as i32 - 2) / 4));
            } else if neighbors == 0 {
                if opposed != 0
                    && (ours & forward_file_bb(opp, sq)) != 0
                    && (theirs & adjacent_files_bb(sq)) == 0
                {
                    score = score.wrapping_sub(PENALTY_DOUBLED);
                } else {
                    score = score.wrapping_sub(PENALTY_ISOLATED);
                    if opposed == 0 {
                        score = score.wrapping_sub(PENALTY_WEAK_UNOPPOSED);
                    }
                }
            } else if backward {
                score = score.wrapping_sub(PENALTY_BACKWARD);
                if opposed == 0 && (!(FILE_A_BB | FILE_H_BB) & square_bb(sq)) != 0 {
                    score = score.wrapping_sub(PENALTY_WEAK_UNOPPOSED);
                }
            }

            if support == 0 {
                if doubled != 0 {
                    score = score.wrapping_sub(PENALTY_DOUBLED);
                }
                if more_than_one(lever) {
                    score = score.wrapping_sub(PENALTY_WEAK_LEVER);
                }
            }

            if blocked != 0 && r >= RANK_5 {
                score = score.wrapping_add(BLOCKED_BONUS[r - RANK_5]);
            }
        }

        score
    }
}

#[inline(always)]
pub fn probe(pos: &Position) -> *mut Entry {
    let key = pos.pawn_key();
    unsafe {
        let th = &mut *pos.this_thread();
        let slot = th.pawns_table.get_mut(key);
        if slot.key != key {
            slot.key = key;
            slot.blocked_pawns = 0;
            slot.scores[WHITE] = slot.eval_side::<WHITE>(pos);
            slot.scores[BLACK] = slot.eval_side::<BLACK>(pos);
        }
        slot
    }
}

pub struct Table {
    pub data: Box<[Entry]>,
}

impl Table {
    pub fn new() -> Self {
        Self {
            data: vec![Entry::default(); PAWNS_TABLE_SIZE].into_boxed_slice(),
        }
    }

    #[inline(always)]
    pub fn get_mut(&mut self, key: Key) -> &mut Entry {
        let mask = self.data.len() - 1;
        unsafe { self.data.get_unchecked_mut((key as usize) & mask) }
    }
}

impl std::ops::Index<usize> for Table {
    type Output = Entry;
    fn index(&self, idx: usize) -> &Entry { &self.data[idx] }
}

impl std::ops::IndexMut<usize> for Table {
    fn index_mut(&mut self, idx: usize) -> &mut Entry { &mut self.data[idx] }
}
