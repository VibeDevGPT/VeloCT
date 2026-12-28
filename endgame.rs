use std::collections::HashMap;
use std::sync::OnceLock;

use crate::bitbase;
use crate::bitboard::*;
use crate::movegen::MoveList;
use crate::position::{Position, StateInfo};
use crate::types::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EndgameCode {
    KNNK,
    KNNKP,
    KXK,
    KBNK,
    KPK,
    KRKP,
    KRKB,
    KRKN,
    KQKP,
    KQKR,
    KBPsK,
    KQKRPs,
    KRPKR,
    KRPKB,
    KRPPKRP,
    KPsK,
    KBPKB,
    KBPPKB,
    KBPKN,
    KNPK,
    KNPKB,
    KPKP,
}

const PUSH_TO_EDGES: [i32; SQUARE_NB] = [
    100, 90, 80, 70, 70, 80, 90, 100,
     90, 70, 60, 50, 50, 60, 70,  90,
     80, 60, 40, 30, 30, 40, 60,  80,
     70, 50, 30, 20, 20, 30, 50,  70,
     70, 50, 30, 20, 20, 30, 50,  70,
     80, 60, 40, 30, 30, 40, 60,  80,
     90, 70, 60, 50, 50, 60, 70,  90,
    100, 90, 80, 70, 70, 80, 90, 100,
];

const PUSH_TO_CORNERS: [i32; SQUARE_NB] = [
    6400, 6080, 5760, 5440, 5120, 4800, 4480, 4160,
    6080, 5760, 5440, 5120, 4800, 4480, 4160, 4480,
    5760, 5440, 4960, 4480, 4480, 4000, 4480, 4800,
    5440, 5120, 4480, 3840, 3520, 4480, 4800, 5120,
    5120, 4800, 4480, 3520, 3840, 4480, 5120, 5440,
    4800, 4480, 4000, 4480, 4480, 4960, 5440, 5760,
    4480, 4160, 4480, 4800, 5120, 5440, 5760, 6080,
    4160, 4480, 4800, 5120, 5440, 5760, 6080, 6400,
];

const PUSH_CLOSE: [i32; 8] = [0, 0, 100, 80, 60, 40, 20, 10];
const PUSH_AWAY: [i32; 8] = [0, 5, 20, 40, 60, 80, 90, 100];
const KRPPKRP_SCALE_FACTORS: [i32; RANK_NB] = [0, 9, 10, 14, 21, 44, 0, 0];

#[derive(Clone, Copy)]
pub struct EndgameValue {
    pub code: EndgameCode,
    pub strong_side: Color,
    pub weak_side: Color,
}

#[derive(Clone, Copy)]
pub struct EndgameScale {
    pub code: EndgameCode,
    pub strong_side: Color,
    pub weak_side: Color,
}

impl EndgameValue {
    pub const fn new(code: EndgameCode, c: Color) -> Self {
        Self {
            code,
            strong_side: c,
            weak_side: c ^ 1,
        }
    }

    pub fn eval(&self, pos: &Position) -> Value {
        match self.code {
            EndgameCode::KXK => eval_kxk(self.strong_side, self.weak_side, pos),
            EndgameCode::KBNK => eval_kbnk(self.strong_side, self.weak_side, pos),
            EndgameCode::KPK => eval_kpk(self.strong_side, self.weak_side, pos),
            EndgameCode::KRKP => eval_krkp(self.strong_side, self.weak_side, pos),
            EndgameCode::KRKB => eval_krkb(self.strong_side, self.weak_side, pos),
            EndgameCode::KRKN => eval_krkn(self.strong_side, self.weak_side, pos),
            EndgameCode::KQKP => eval_kqkp(self.strong_side, self.weak_side, pos),
            EndgameCode::KQKR => eval_kqkr(self.strong_side, self.weak_side, pos),
            EndgameCode::KNNKP => eval_knnkp(self.strong_side, self.weak_side, pos),
            EndgameCode::KNNK => VALUE_DRAW,
            _ => unreachable!(),
        }
    }
}

impl EndgameScale {
    pub const fn new(code: EndgameCode, c: Color) -> Self {
        Self {
            code,
            strong_side: c,
            weak_side: c ^ 1,
        }
    }

    pub fn scale(&self, pos: &Position) -> ScaleFactor {
        match self.code {
            EndgameCode::KBPsK => scale_kbps_k(self.strong_side, self.weak_side, pos),
            EndgameCode::KQKRPs => scale_kqkrps(self.strong_side, self.weak_side, pos),
            EndgameCode::KRPKR => scale_krpkr(self.strong_side, self.weak_side, pos),
            EndgameCode::KRPKB => scale_krpkb(self.strong_side, self.weak_side, pos),
            EndgameCode::KRPPKRP => scale_krppkrp(self.strong_side, self.weak_side, pos),
            EndgameCode::KPsK => scale_kpsk(self.strong_side, self.weak_side, pos),
            EndgameCode::KBPKB => scale_kbpkb(self.strong_side, self.weak_side, pos),
            EndgameCode::KBPPKB => scale_kbppkb(self.strong_side, self.weak_side, pos),
            EndgameCode::KBPKN => scale_kbpkn(self.strong_side, self.weak_side, pos),
            EndgameCode::KNPK => scale_knpk(self.strong_side, self.weak_side, pos),
            EndgameCode::KNPKB => scale_knpkb(self.strong_side, self.weak_side, pos),
            EndgameCode::KPKP => scale_kpkp(self.strong_side, self.weak_side, pos),
            _ => unreachable!(),
        }
    }
}

struct EndgameMaps {
    values: HashMap<Key, EndgameValue>,
    scales: HashMap<Key, EndgameScale>,
}

static MAPS: OnceLock<EndgameMaps> = OnceLock::new();

fn add_value(map: &mut HashMap<Key, EndgameValue>, code: EndgameCode, name: &str) {
    let mut st = StateInfo::default();
    let mut pos = Position::default();
    pos.set_code(name, WHITE, &mut st);
    map.insert(pos.material_key(), EndgameValue::new(code, WHITE));
    pos.set_code(name, BLACK, &mut st);
    map.insert(pos.material_key(), EndgameValue::new(code, BLACK));
}

fn add_scale(map: &mut HashMap<Key, EndgameScale>, code: EndgameCode, name: &str) {
    let mut st = StateInfo::default();
    let mut pos = Position::default();
    pos.set_code(name, WHITE, &mut st);
    map.insert(pos.material_key(), EndgameScale::new(code, WHITE));
    pos.set_code(name, BLACK, &mut st);
    map.insert(pos.material_key(), EndgameScale::new(code, BLACK));
}

pub fn init() {
    MAPS.get_or_init(|| {
        let mut values = HashMap::new();
        let mut scales = HashMap::new();

        add_value(&mut values, EndgameCode::KPK, "KPK");
        add_value(&mut values, EndgameCode::KNNK, "KNNK");
        add_value(&mut values, EndgameCode::KBNK, "KBNK");
        add_value(&mut values, EndgameCode::KRKP, "KRKP");
        add_value(&mut values, EndgameCode::KRKB, "KRKB");
        add_value(&mut values, EndgameCode::KRKN, "KRKN");
        add_value(&mut values, EndgameCode::KQKP, "KQKP");
        add_value(&mut values, EndgameCode::KQKR, "KQKR");
        add_value(&mut values, EndgameCode::KNNKP, "KNNKP");

        add_scale(&mut scales, EndgameCode::KNPK, "KNPK");
        add_scale(&mut scales, EndgameCode::KNPKB, "KNPKB");
        add_scale(&mut scales, EndgameCode::KRPKR, "KRPKR");
        add_scale(&mut scales, EndgameCode::KRPKB, "KRPKB");
        add_scale(&mut scales, EndgameCode::KBPKB, "KBPKB");
        add_scale(&mut scales, EndgameCode::KBPKN, "KBPKN");
        add_scale(&mut scales, EndgameCode::KBPPKB, "KBPPKB");
        add_scale(&mut scales, EndgameCode::KRPPKRP, "KRPPKRP");

        EndgameMaps { values, scales }
    });
}

pub fn probe_value(key: Key) -> Option<EndgameValue> {
    MAPS.get().and_then(|m| m.values.get(&key).copied())
}

pub fn probe_scale(key: Key) -> Option<EndgameScale> {
    MAPS.get().and_then(|m| m.scales.get(&key).copied())
}

fn normalize(pos: &Position, strong_side: Color, mut sq: Square) -> Square {
    debug_assert!(pos.count_pt(strong_side, PAWN) == 1);
    if file_of(pos.square(strong_side, PAWN)) >= FILE_E {
        sq ^= 7;
    }
    if strong_side == WHITE { sq } else { sq ^ 56 }
}

fn eval_kxk(strong_side: Color, weak_side: Color, pos: &Position) -> Value {
    debug_assert!(pos.checkers() == 0);

    if pos.side_to_move() == weak_side && MoveList::legal(pos).len() == 0 {
        return VALUE_DRAW;
    }

    let winner_ksq = pos.square(strong_side, KING);
    let loser_ksq = pos.square(weak_side, KING);

    let mut result = pos.non_pawn_material_color(strong_side)
        + pos.count_pt(strong_side, PAWN) * PAWN_VALUE_EG
        + PUSH_TO_EDGES[loser_ksq]
        + PUSH_CLOSE[distance(winner_ksq, loser_ksq) as usize];

    if pos.count_pt(strong_side, QUEEN) != 0
        || pos.count_pt(strong_side, ROOK) != 0
        || (pos.count_pt(strong_side, BISHOP) != 0 && pos.count_pt(strong_side, KNIGHT) != 0)
        || ((pos.pieces_cp(strong_side, BISHOP) & !DARK_SQUARES) != 0
            && (pos.pieces_cp(strong_side, BISHOP) & DARK_SQUARES) != 0)
    {
        result = (result + VALUE_KNOWN_WIN).min(VALUE_MATE_IN_MAX_PLY - 1);
    }

    if strong_side == pos.side_to_move() { result } else { -result }
}

fn eval_kbnk(strong_side: Color, weak_side: Color, pos: &Position) -> Value {
    let winner_ksq = pos.square(strong_side, KING);
    let loser_ksq = pos.square(weak_side, KING);
    let bishop_sq = pos.square(strong_side, BISHOP);

    let corner_sq = if opposite_colors(bishop_sq, SQ_A1) {
        loser_ksq ^ 56
    } else {
        loser_ksq
    };

    let result = VALUE_KNOWN_WIN
        + PUSH_CLOSE[distance(winner_ksq, loser_ksq) as usize]
        + PUSH_TO_CORNERS[corner_sq];

    debug_assert!(result.abs() < VALUE_MATE_IN_MAX_PLY);
    if strong_side == pos.side_to_move() { result } else { -result }
}

fn eval_kpk(strong_side: Color, weak_side: Color, pos: &Position) -> Value {
    let wksq = normalize(pos, strong_side, pos.square(strong_side, KING));
    let bksq = normalize(pos, strong_side, pos.square(weak_side, KING));
    let psq = normalize(pos, strong_side, pos.square(strong_side, PAWN));

    let us = if strong_side == pos.side_to_move() { WHITE } else { BLACK };

    if !bitbase::probe(wksq, psq, bksq, us) {
        return VALUE_DRAW;
    }

    let result = VALUE_KNOWN_WIN + PAWN_VALUE_EG + rank_of(psq) as Value;
    if strong_side == pos.side_to_move() { result } else { -result }
}

fn eval_krkp(strong_side: Color, weak_side: Color, pos: &Position) -> Value {
    let wksq = relative_square(strong_side, pos.square(strong_side, KING));
    let bksq = relative_square(strong_side, pos.square(weak_side, KING));
    let rsq = relative_square(strong_side, pos.square(strong_side, ROOK));
    let psq = relative_square(strong_side, pos.square(weak_side, PAWN));

    let queening_sq = make_square(file_of(psq), RANK_1);
    let result: Value;

    if (forward_file_bb(WHITE, wksq) & square_bb(psq)) != 0 {
        result = ROOK_VALUE_EG - distance(wksq, psq);
    } else if distance(bksq, psq) >= 3 + if pos.side_to_move() == weak_side { 1 } else { 0 }
        && distance(bksq, rsq) >= 3
    {
        result = ROOK_VALUE_EG - distance(wksq, psq);
    } else if rank_of(bksq) <= RANK_3
        && distance(bksq, psq) == 1
        && rank_of(wksq) >= RANK_4
        && distance(wksq, psq) > 2 + if pos.side_to_move() == strong_side { 1 } else { 0 }
    {
        result = 80 - 8 * distance(wksq, psq);
    } else {
        let psq_south = (psq as i32 + SOUTH) as Square;
        result = 200
            - 8 * (distance(wksq, psq_south)
                - distance(bksq, psq_south)
                - distance(psq, queening_sq));
    }

    if strong_side == pos.side_to_move() { result } else { -result }
}

fn eval_krkb(strong_side: Color, weak_side: Color, pos: &Position) -> Value {
    let result = PUSH_TO_EDGES[pos.square(weak_side, KING)];
    if strong_side == pos.side_to_move() { result } else { -result }
}

fn eval_krkn(strong_side: Color, weak_side: Color, pos: &Position) -> Value {
    let bksq = pos.square(weak_side, KING);
    let bnsq = pos.square(weak_side, KNIGHT);
    let result = PUSH_TO_EDGES[bksq] + PUSH_AWAY[distance(bksq, bnsq) as usize];
    if strong_side == pos.side_to_move() { result } else { -result }
}

fn eval_kqkp(strong_side: Color, weak_side: Color, pos: &Position) -> Value {
    let winner_ksq = pos.square(strong_side, KING);
    let loser_ksq = pos.square(weak_side, KING);
    let pawn_sq = pos.square(weak_side, PAWN);

    let mut result = PUSH_CLOSE[distance(winner_ksq, loser_ksq) as usize];

    if relative_rank_sq(weak_side, pawn_sq) != RANK_7
        || distance(loser_ksq, pawn_sq) != 1
        || ((FILE_A_BB | FILE_C_BB | FILE_F_BB | FILE_H_BB) & square_bb(pawn_sq)) == 0
    {
        result += QUEEN_VALUE_EG - PAWN_VALUE_EG;
    }

    if strong_side == pos.side_to_move() { result } else { -result }
}

fn eval_kqkr(strong_side: Color, weak_side: Color, pos: &Position) -> Value {
    let winner_ksq = pos.square(strong_side, KING);
    let loser_ksq = pos.square(weak_side, KING);

    let result = QUEEN_VALUE_EG
        - ROOK_VALUE_EG
        + PUSH_TO_EDGES[loser_ksq]
        + PUSH_CLOSE[distance(winner_ksq, loser_ksq) as usize];

    if strong_side == pos.side_to_move() { result } else { -result }
}

fn eval_knnkp(strong_side: Color, weak_side: Color, pos: &Position) -> Value {
    let result = 2 * KNIGHT_VALUE_EG - PAWN_VALUE_EG + PUSH_TO_EDGES[pos.square(weak_side, KING)];
    if strong_side == pos.side_to_move() { result } else { -result }
}

fn scale_kbps_k(strong_side: Color, weak_side: Color, pos: &Position) -> ScaleFactor {
    let pawns = pos.pieces_cp(strong_side, PAWN);
    let pawns_file = file_of(lsb(pawns));

    if (pawns_file == FILE_A || pawns_file == FILE_H) && (pawns & !file_bb_file(pawns_file)) == 0 {
        let bishop_sq = pos.square(strong_side, BISHOP);
        let queening_sq = relative_square(strong_side, make_square(pawns_file, RANK_8));
        let king_sq = pos.square(weak_side, KING);

        if opposite_colors(queening_sq, bishop_sq) && distance(queening_sq, king_sq) <= 1 {
            return SCALE_FACTOR_DRAW;
        }
    }

    if (pawns_file == FILE_B || pawns_file == FILE_G)
        && (pos.pieces_pt(PAWN) & !file_bb_file(pawns_file)) == 0
        && pos.non_pawn_material_color(weak_side) == 0
        && pos.count_pt(weak_side, PAWN) >= 1
    {
        let weak_pawn_sq = frontmost_sq(strong_side, pos.pieces_cp(weak_side, PAWN));
        let strong_king_sq = pos.square(strong_side, KING);
        let weak_king_sq = pos.square(weak_side, KING);
        let bishop_sq = pos.square(strong_side, BISHOP);

        if relative_rank_sq(strong_side, weak_pawn_sq) == RANK_7
            && (pos.pieces_cp(strong_side, PAWN)
                & square_bb((weak_pawn_sq as i32 + pawn_push(weak_side)) as Square))
                != 0
            && (opposite_colors(bishop_sq, weak_pawn_sq) || pos.count_pt(strong_side, PAWN) == 1)
        {
            let strong_king_dist = distance(weak_pawn_sq, strong_king_sq);
            let weak_king_dist = distance(weak_pawn_sq, weak_king_sq);

            if relative_rank_sq(strong_side, weak_king_sq) >= RANK_7
                && weak_king_dist <= 2
                && weak_king_dist <= strong_king_dist
            {
                return SCALE_FACTOR_DRAW;
            }
        }
    }

    SCALE_FACTOR_NONE
}

fn scale_kqkrps(strong_side: Color, weak_side: Color, pos: &Position) -> ScaleFactor {
    let king_sq = pos.square(weak_side, KING);
    let rsq = pos.square(weak_side, ROOK);

    if relative_rank_sq(weak_side, king_sq) <= RANK_2
        && relative_rank_sq(weak_side, pos.square(strong_side, KING)) >= RANK_4
        && relative_rank_sq(weak_side, rsq) == RANK_3
        && (pos.pieces_cp(weak_side, PAWN)
            & pos.attacks_from_king(king_sq)
            & pos.attacks_from_pawn(rsq, strong_side))
            != 0
    {
        return SCALE_FACTOR_DRAW;
    }

    SCALE_FACTOR_NONE
}

fn scale_krpkr(strong_side: Color, weak_side: Color, pos: &Position) -> ScaleFactor {
    let wksq = normalize(pos, strong_side, pos.square(strong_side, KING));
    let bksq = normalize(pos, strong_side, pos.square(weak_side, KING));
    let wrsq = normalize(pos, strong_side, pos.square(strong_side, ROOK));
    let wpsq = normalize(pos, strong_side, pos.square(strong_side, PAWN));
    let brsq = normalize(pos, strong_side, pos.square(weak_side, ROOK));

    let f = file_of(wpsq);
    let r = rank_of(wpsq);
    let queening_sq = make_square(f, RANK_8);
    let tempo = if pos.side_to_move() == strong_side { 1 } else { 0 };

    if r <= RANK_5
        && distance(bksq, queening_sq) <= 1
        && wksq <= SQ_H5
        && (rank_of(brsq) == RANK_6 || (r <= RANK_3 && rank_of(wrsq) != RANK_6))
    {
        return SCALE_FACTOR_DRAW;
    }

    if r == RANK_6
        && distance(bksq, queening_sq) <= 1
        && rank_of(wksq) as i32 + tempo <= RANK_6 as i32
        && (rank_of(brsq) == RANK_1 || (tempo == 0 && distance_file(brsq, wpsq) >= 3))
    {
        return SCALE_FACTOR_DRAW;
    }

    if r >= RANK_6
        && bksq == queening_sq
        && rank_of(brsq) == RANK_1
        && (tempo == 0 || distance(wksq, wpsq) >= 2)
    {
        return SCALE_FACTOR_DRAW;
    }

    if wpsq == SQ_A7
        && wrsq == SQ_A8
        && (bksq == SQ_H7 || bksq == SQ_G7)
        && file_of(brsq) == FILE_A
        && (rank_of(brsq) <= RANK_3 || file_of(wksq) >= FILE_D || rank_of(wksq) <= RANK_5)
    {
        return SCALE_FACTOR_DRAW;
    }

    if r <= RANK_5
        && bksq == (wpsq as i32 + NORTH) as Square
        && distance(wksq, wpsq) - tempo >= 2
        && distance(wksq, brsq) - tempo >= 2
    {
        return SCALE_FACTOR_DRAW;
    }

    if r == RANK_7
        && f != FILE_A
        && file_of(wrsq) == f
        && wrsq != queening_sq
        && (distance(wksq, queening_sq) < distance(bksq, queening_sq) - 2 + tempo)
        && (distance(wksq, queening_sq) < distance(bksq, wrsq) + tempo)
    {
        return SCALE_FACTOR_MAX - 2 * distance(wksq, queening_sq);
    }

    let wpsq_n = (wpsq as i32 + NORTH) as Square;
    if f != FILE_A
        && file_of(wrsq) == f
        && wrsq < wpsq
        && (distance(wksq, queening_sq) < distance(bksq, queening_sq) - 2 + tempo)
        && (distance(wksq, wpsq_n) < distance(bksq, wpsq_n) - 2 + tempo)
        && (distance(bksq, wrsq) + tempo >= 3
            || (distance(wksq, queening_sq) < distance(bksq, wrsq) + tempo
                && distance(wksq, wpsq_n) < distance(bksq, wrsq) + tempo))
    {
        return SCALE_FACTOR_MAX - 8 * distance(wpsq, queening_sq) - 2 * distance(wksq, queening_sq);
    }

    if r <= RANK_4 && bksq > wpsq {
        if file_of(bksq) == file_of(wpsq) {
            return 10;
        }
        if distance_file(bksq, wpsq) == 1 && distance(wksq, bksq) > 2 {
            return 24 - 2 * distance(wksq, bksq);
        }
    }

    SCALE_FACTOR_NONE
}

fn scale_krpkb(strong_side: Color, weak_side: Color, pos: &Position) -> ScaleFactor {
    if (pos.pieces_pt(PAWN) & (FILE_A_BB | FILE_H_BB)) != 0 {
        let ksq = pos.square(weak_side, KING);
        let bsq = pos.square(weak_side, BISHOP);
        let psq = pos.square(strong_side, PAWN);
        let rk = relative_rank_sq(strong_side, psq);
        let push = pawn_push(strong_side);

        if rk == RANK_5 && !opposite_colors(bsq, psq) {
            let d = distance((psq as i32 + 3 * push) as Square, ksq);
            if d <= 2 && !(d == 0 && ksq == (pos.square(strong_side, KING) as i32 + 2 * push) as Square) {
                return 24;
            } else {
                return 48;
            }
        }

        if rk == RANK_6
            && distance((psq as i32 + 2 * push) as Square, ksq) <= 1
            && unsafe { (PSEUDO_ATTACKS[BISHOP][bsq] & square_bb((psq as i32 + push) as Square)) != 0 }
            && distance_file(bsq, psq) >= 2
        {
            return 8;
        }
    }

    SCALE_FACTOR_NONE
}

fn scale_krppkrp(strong_side: Color, weak_side: Color, pos: &Position) -> ScaleFactor {
    let wpsq1 = pos.squares(strong_side, PAWN)[0];
    let wpsq2 = pos.squares(strong_side, PAWN)[1];
    let bksq = pos.square(weak_side, KING);

    if pos.pawn_passed(strong_side, wpsq1) || pos.pawn_passed(strong_side, wpsq2) {
        return SCALE_FACTOR_NONE;
    }

    let r = relative_rank_sq(strong_side, wpsq1).max(relative_rank_sq(strong_side, wpsq2));

    if distance_file(bksq, wpsq1) <= 1
        && distance_file(bksq, wpsq2) <= 1
        && relative_rank_sq(strong_side, bksq) > r
    {
        debug_assert!(r > RANK_1 && r < RANK_7);
        return KRPPKRP_SCALE_FACTORS[r];
    }

    SCALE_FACTOR_NONE
}

fn scale_kpsk(strong_side: Color, weak_side: Color, pos: &Position) -> ScaleFactor {
    let ksq = pos.square(weak_side, KING);
    let pawns = pos.pieces_cp(strong_side, PAWN);

    if (pawns & !forward_ranks_bb(weak_side, ksq)) == 0
        && !((pawns & !FILE_A_BB) != 0 && (pawns & !FILE_H_BB) != 0)
        && distance_file(ksq, lsb(pawns)) <= 1
    {
        return SCALE_FACTOR_DRAW;
    }

    SCALE_FACTOR_NONE
}

fn scale_kbpkb(strong_side: Color, weak_side: Color, pos: &Position) -> ScaleFactor {
    let pawn_sq = pos.square(strong_side, PAWN);
    let strong_bishop_sq = pos.square(strong_side, BISHOP);
    let weak_bishop_sq = pos.square(weak_side, BISHOP);
    let weak_king_sq = pos.square(weak_side, KING);

    if file_of(weak_king_sq) == file_of(pawn_sq)
        && relative_rank_sq(strong_side, pawn_sq) < relative_rank_sq(strong_side, weak_king_sq)
        && (opposite_colors(weak_king_sq, strong_bishop_sq)
            || relative_rank_sq(strong_side, weak_king_sq) <= RANK_6)
    {
        return SCALE_FACTOR_DRAW;
    }

    if opposite_colors(strong_bishop_sq, weak_bishop_sq) {
        return SCALE_FACTOR_DRAW;
    }

    SCALE_FACTOR_NONE
}

fn scale_kbppkb(strong_side: Color, weak_side: Color, pos: &Position) -> ScaleFactor {
    let wbsq = pos.square(strong_side, BISHOP);
    let bbsq = pos.square(weak_side, BISHOP);

    if !opposite_colors(wbsq, bbsq) {
        return SCALE_FACTOR_NONE;
    }

    let ksq = pos.square(weak_side, KING);
    let psq1 = pos.squares(strong_side, PAWN)[0];
    let psq2 = pos.squares(strong_side, PAWN)[1];

    let (block_sq1, block_sq2) = if relative_rank_sq(strong_side, psq1) > relative_rank_sq(strong_side, psq2) {
        (
            (psq1 as i32 + pawn_push(strong_side)) as Square,
            make_square(file_of(psq2), rank_of(psq1)),
        )
    } else {
        (
            (psq2 as i32 + pawn_push(strong_side)) as Square,
            make_square(file_of(psq1), rank_of(psq2)),
        )
    };

    match distance_file(psq1, psq2) {
        0 => {
            if file_of(ksq) == file_of(block_sq1)
                && relative_rank_sq(strong_side, ksq) >= relative_rank_sq(strong_side, block_sq1)
                && opposite_colors(ksq, wbsq)
            {
                SCALE_FACTOR_DRAW
            } else {
                SCALE_FACTOR_NONE
            }
        }
        1 => {
            if ksq == block_sq1
                && opposite_colors(ksq, wbsq)
                && (bbsq == block_sq2
                    || (pos.attacks_from_bishop(block_sq2) & pos.pieces_cp(weak_side, BISHOP)) != 0
                    || distance_rank(psq1, psq2) >= 2)
            {
                SCALE_FACTOR_DRAW
            } else if ksq == block_sq2
                && opposite_colors(ksq, wbsq)
                && (bbsq == block_sq1
                    || (pos.attacks_from_bishop(block_sq1) & pos.pieces_cp(weak_side, BISHOP)) != 0)
            {
                SCALE_FACTOR_DRAW
            } else {
                SCALE_FACTOR_NONE
            }
        }
        _ => SCALE_FACTOR_NONE,
    }
}

fn scale_kbpkn(strong_side: Color, weak_side: Color, pos: &Position) -> ScaleFactor {
    let pawn_sq = pos.square(strong_side, PAWN);
    let strong_bishop_sq = pos.square(strong_side, BISHOP);
    let weak_king_sq = pos.square(weak_side, KING);

    if file_of(weak_king_sq) == file_of(pawn_sq)
        && relative_rank_sq(strong_side, pawn_sq) < relative_rank_sq(strong_side, weak_king_sq)
        && (opposite_colors(weak_king_sq, strong_bishop_sq)
            || relative_rank_sq(strong_side, weak_king_sq) <= RANK_6)
    {
        return SCALE_FACTOR_DRAW;
    }

    SCALE_FACTOR_NONE
}

fn scale_knpk(strong_side: Color, weak_side: Color, pos: &Position) -> ScaleFactor {
    let pawn_sq = normalize(pos, strong_side, pos.square(strong_side, PAWN));
    let weak_king_sq = normalize(pos, strong_side, pos.square(weak_side, KING));

    if pawn_sq == SQ_A7 && distance(SQ_A8, weak_king_sq) <= 1 {
        return SCALE_FACTOR_DRAW;
    }

    SCALE_FACTOR_NONE
}

fn scale_knpkb(strong_side: Color, weak_side: Color, pos: &Position) -> ScaleFactor {
    let pawn_sq = pos.square(strong_side, PAWN);
    let bishop_sq = pos.square(weak_side, BISHOP);
    let weak_king_sq = pos.square(weak_side, KING);

    if (forward_file_bb(strong_side, pawn_sq) & pos.attacks_from_bishop(bishop_sq)) != 0 {
        return distance(weak_king_sq, pawn_sq);
    }

    SCALE_FACTOR_NONE
}

fn scale_kpkp(strong_side: Color, weak_side: Color, pos: &Position) -> ScaleFactor {
    let wksq = normalize(pos, strong_side, pos.square(strong_side, KING));
    let bksq = normalize(pos, strong_side, pos.square(weak_side, KING));
    let psq = normalize(pos, strong_side, pos.square(strong_side, PAWN));

    let us = if strong_side == pos.side_to_move() { WHITE } else { BLACK };

    if rank_of(psq) >= RANK_5 && file_of(psq) != FILE_A {
        return SCALE_FACTOR_NONE;
    }

    if bitbase::probe(wksq, psq, bksq, us) {
        SCALE_FACTOR_NONE
    } else {
        SCALE_FACTOR_DRAW
    }
}
