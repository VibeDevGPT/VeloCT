use crate::bitboard::*;
use crate::position::Position;
use crate::types::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum GenType {
    Captures,
    Quiets,
    QuietChecks,
    Evasions,
    NonEvasions,
    Legal,
}

#[derive(Clone, Copy, Default)]
pub struct ExtMove {
    pub mv: Move,
    pub value: i32,
}

pub struct MoveList {
    moves: [ExtMove; MAX_MOVES],
    len: usize,
}

impl MoveList {
    pub fn new(gen_type: GenType, pos: &Position) -> Self {
        let mut moves = [ExtMove::default(); MAX_MOVES];
        let len = match gen_type {
            GenType::Captures => generate_captures(pos, &mut moves, 0),
            GenType::Quiets => generate_quiets(pos, &mut moves, 0),
            GenType::QuietChecks => generate_quiet_checks(pos, &mut moves, 0),
            GenType::Evasions => generate_evasions(pos, &mut moves, 0),
            GenType::NonEvasions => generate_non_evasions(pos, &mut moves, 0),
            GenType::Legal => generate_legal(pos, &mut moves, 0),
        };
        Self { moves, len }
    }

    pub fn legal(pos: &Position) -> Self {
        Self::new(GenType::Legal, pos)
    }

    pub fn as_slice(&self) -> &[ExtMove] {
        &self.moves[..self.len]
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn contains(&self, mv: Move) -> bool {
        self.moves[..self.len].iter().any(|m| m.mv == mv)
    }
}

fn make_promotions(
    gen_type: GenType,
    d: Direction,
    moves: &mut [ExtMove],
    mut idx: usize,
    to: Square,
    ksq: Square,
) -> usize {
    let from = (to as i32 - d) as Square;

    if gen_type == GenType::Captures || gen_type == GenType::Evasions || gen_type == GenType::NonEvasions {
        moves[idx].mv = make_promotion(from, to, QUEEN);
        idx += 1;
    }

    if gen_type == GenType::Quiets || gen_type == GenType::Evasions || gen_type == GenType::NonEvasions {
        moves[idx].mv = make_promotion(from, to, ROOK);
        idx += 1;
        moves[idx].mv = make_promotion(from, to, BISHOP);
        idx += 1;
        moves[idx].mv = make_promotion(from, to, KNIGHT);
        idx += 1;
    }

    if gen_type == GenType::QuietChecks && unsafe { (PSEUDO_ATTACKS[KNIGHT][to] & square_bb(ksq)) != 0 } {
        moves[idx].mv = make_promotion(from, to, KNIGHT);
        idx += 1;
    }

    idx
}

fn generate_pawn_moves<const US: Color>(
    gen_type: GenType,
    pos: &Position,
    moves: &mut [ExtMove],
    mut idx: usize,
    target: Bitboard,
) -> usize {
    let them = US ^ 1;
    let trank7_bb = if US == WHITE { RANK_7_BB } else { RANK_2_BB };
    let trank3_bb = if US == WHITE { RANK_3_BB } else { RANK_6_BB };
    let up = pawn_push(US);
    let up_right = if US == WHITE { NORTH_EAST } else { SOUTH_WEST };
    let up_left = if US == WHITE { NORTH_WEST } else { SOUTH_EAST };

    let ksq = pos.square(them, KING);
    let mut empty_squares: Bitboard = 0;

    let pawns_on_7 = pos.pieces_cp(US, PAWN) & trank7_bb;
    let pawns_not_on_7 = pos.pieces_cp(US, PAWN) & !trank7_bb;

    let enemies = match gen_type {
        GenType::Evasions => pos.pieces_c(them) & target,
        GenType::Captures => target,
        _ => pos.pieces_c(them),
    };

    if gen_type != GenType::Captures {
        empty_squares = if gen_type == GenType::Quiets || gen_type == GenType::QuietChecks {
            target
        } else {
            !pos.pieces()
        };

        let mut b1 = shift(up, pawns_not_on_7) & empty_squares;
        let mut b2 = shift(up, b1 & trank3_bb) & empty_squares;

        if gen_type == GenType::Evasions {
            b1 &= target;
            b2 &= target;
        }

        if gen_type == GenType::QuietChecks {
            b1 &= pos.attacks_from_pawn(ksq, them);
            b2 &= pos.attacks_from_pawn(ksq, them);

            let dc_candidate_quiets = pos.blockers_for_king(them) & pawns_not_on_7;
            if dc_candidate_quiets != 0 {
                let dc1 = shift(up, dc_candidate_quiets) & empty_squares & !file_bb(ksq);
                let dc2 = shift(up, dc1 & trank3_bb) & empty_squares;
                b1 |= dc1;
                b2 |= dc2;
            }
        }

        while b1 != 0 {
            let to = pop_lsb(&mut b1);
            moves[idx].mv = make_move((to as i32 - up) as Square, to);
            idx += 1;
        }

        while b2 != 0 {
            let to = pop_lsb(&mut b2);
            moves[idx].mv = make_move((to as i32 - up - up) as Square, to);
            idx += 1;
        }
    }

    if pawns_on_7 != 0 {
        if gen_type == GenType::Captures {
            empty_squares = !pos.pieces();
        }
        if gen_type == GenType::Evasions {
            empty_squares &= target;
        }

        let mut b1 = shift(up_right, pawns_on_7) & enemies;
        let mut b2 = shift(up_left, pawns_on_7) & enemies;
        let mut b3 = shift(up, pawns_on_7) & empty_squares;

        while b1 != 0 {
            let to = pop_lsb(&mut b1);
            idx = make_promotions(gen_type, up_right, moves, idx, to, ksq);
        }
        while b2 != 0 {
            let to = pop_lsb(&mut b2);
            idx = make_promotions(gen_type, up_left, moves, idx, to, ksq);
        }
        while b3 != 0 {
            let to = pop_lsb(&mut b3);
            idx = make_promotions(gen_type, up, moves, idx, to, ksq);
        }
    }

    if gen_type == GenType::Captures || gen_type == GenType::Evasions || gen_type == GenType::NonEvasions {
        let mut b1 = shift(up_right, pawns_not_on_7) & enemies;
        let mut b2 = shift(up_left, pawns_not_on_7) & enemies;

        while b1 != 0 {
            let to = pop_lsb(&mut b1);
            moves[idx].mv = make_move((to as i32 - up_right) as Square, to);
            idx += 1;
        }

        while b2 != 0 {
            let to = pop_lsb(&mut b2);
            moves[idx].mv = make_move((to as i32 - up_left) as Square, to);
            idx += 1;
        }

        if pos.ep_square() != SQ_NONE {
            debug_assert!(rank_of(pos.ep_square()) == relative_rank(US, RANK_6));

            if gen_type == GenType::Evasions && (target & square_bb((pos.ep_square() as i32 - up) as Square)) == 0 {
                return idx;
            }

            b1 = pawns_not_on_7 & pos.attacks_from_pawn(pos.ep_square(), them);
            debug_assert!(b1 != 0);

            while b1 != 0 {
                moves[idx].mv = make_enpassant(pop_lsb(&mut b1), pos.ep_square());
                idx += 1;
            }
        }
    }

    idx
}

fn generate_moves<const PT: PieceType, const CHECKS: bool>(
    pos: &Position,
    moves: &mut [ExtMove],
    mut idx: usize,
    us: Color,
    target: Bitboard,
) -> usize {
    let pl = pos.squares(us, PT);
    for &from in pl {
        if from == SQ_NONE {
            break;
        }

        if CHECKS {
            if (PT == BISHOP || PT == ROOK || PT == QUEEN)
                && unsafe { (PSEUDO_ATTACKS[PT][from] & target & pos.check_squares(PT)) == 0 }
            {
                continue;
            }

            if (pos.blockers_for_king(us ^ 1) & square_bb(from)) != 0 {
                continue;
            }
        }

        let mut b = pos.attacks_from(PT, from) & target;

        if CHECKS {
            b &= pos.check_squares(PT);
        }

        while b != 0 {
            moves[idx].mv = make_move(from, pop_lsb(&mut b));
            idx += 1;
        }
    }

    idx
}

fn generate_all<const US: Color>(
    gen_type: GenType,
    pos: &Position,
    moves: &mut [ExtMove],
    mut idx: usize,
    target: Bitboard,
) -> usize {
    let oo = castling_rights_color_side(US, KING_SIDE_CASTLING);
    let ooo = castling_rights_color_side(US, QUEEN_SIDE_CASTLING);

    idx = generate_pawn_moves::<US>(gen_type, pos, moves, idx, target);
    if gen_type == GenType::QuietChecks {
        idx = generate_moves::<KNIGHT, true>(pos, moves, idx, US, target);
        idx = generate_moves::<BISHOP, true>(pos, moves, idx, US, target);
        idx = generate_moves::<ROOK, true>(pos, moves, idx, US, target);
        idx = generate_moves::<QUEEN, true>(pos, moves, idx, US, target);
    } else {
        idx = generate_moves::<KNIGHT, false>(pos, moves, idx, US, target);
        idx = generate_moves::<BISHOP, false>(pos, moves, idx, US, target);
        idx = generate_moves::<ROOK, false>(pos, moves, idx, US, target);
        idx = generate_moves::<QUEEN, false>(pos, moves, idx, US, target);
    }

    if gen_type != GenType::QuietChecks && gen_type != GenType::Evasions {
        let ksq = pos.square(US, KING);
        let mut b = pos.attacks_from_king(ksq) & target;
        while b != 0 {
            moves[idx].mv = make_move(ksq, pop_lsb(&mut b));
            idx += 1;
        }

        if gen_type != GenType::Captures && pos.can_castle(oo | ooo) {
            if !pos.castling_impeded(oo) && pos.can_castle(oo) {
                moves[idx].mv = make_castling(ksq, pos.castling_rook_square(oo));
                idx += 1;
            }
            if !pos.castling_impeded(ooo) && pos.can_castle(ooo) {
                moves[idx].mv = make_castling(ksq, pos.castling_rook_square(ooo));
                idx += 1;
            }
        }
    }

    idx
}

pub fn generate_captures(pos: &Position, moves: &mut [ExtMove], idx: usize) -> usize {
    debug_assert!(pos.checkers() == 0);
    let us = pos.side_to_move();
    let target = pos.pieces_c(us ^ 1);
    if us == WHITE {
        generate_all::<WHITE>(GenType::Captures, pos, moves, idx, target)
    } else {
        generate_all::<BLACK>(GenType::Captures, pos, moves, idx, target)
    }
}

pub fn generate_quiets(pos: &Position, moves: &mut [ExtMove], idx: usize) -> usize {
    debug_assert!(pos.checkers() == 0);
    let us = pos.side_to_move();
    let target = !pos.pieces();
    if us == WHITE {
        generate_all::<WHITE>(GenType::Quiets, pos, moves, idx, target)
    } else {
        generate_all::<BLACK>(GenType::Quiets, pos, moves, idx, target)
    }
}

pub fn generate_non_evasions(pos: &Position, moves: &mut [ExtMove], idx: usize) -> usize {
    debug_assert!(pos.checkers() == 0);
    let us = pos.side_to_move();
    let target = !pos.pieces_c(us);
    if us == WHITE {
        generate_all::<WHITE>(GenType::NonEvasions, pos, moves, idx, target)
    } else {
        generate_all::<BLACK>(GenType::NonEvasions, pos, moves, idx, target)
    }
}

pub fn generate_quiet_checks(pos: &Position, moves: &mut [ExtMove], mut idx: usize) -> usize {
    debug_assert!(pos.checkers() == 0);
    let us = pos.side_to_move();
    let mut dc = pos.blockers_for_king(us ^ 1) & pos.pieces_c(us);

    while dc != 0 {
        let from = pop_lsb(&mut dc);
        let pt = type_of(pos.piece_on(from));
        if pt == PAWN {
            continue;
        }

        let mut b = pos.attacks_from(pt, from) & !pos.pieces();
        if pt == KING {
            b &= unsafe { !PSEUDO_ATTACKS[QUEEN][pos.square(us ^ 1, KING)] };
        }

        while b != 0 {
            moves[idx].mv = make_move(from, pop_lsb(&mut b));
            idx += 1;
        }
    }

    if us == WHITE {
        generate_all::<WHITE>(GenType::QuietChecks, pos, moves, idx, !pos.pieces())
    } else {
        generate_all::<BLACK>(GenType::QuietChecks, pos, moves, idx, !pos.pieces())
    }
}

pub fn generate_evasions(pos: &Position, moves: &mut [ExtMove], mut idx: usize) -> usize {
    debug_assert!(pos.checkers() != 0);
    let us = pos.side_to_move();
    let ksq = pos.square(us, KING);
    let mut slider_attacks: Bitboard = 0;
    let mut sliders = pos.checkers() & !pos.pieces_pp(KNIGHT, PAWN);

    while sliders != 0 {
        let checksq = pop_lsb(&mut sliders);
        slider_attacks |= unsafe { LINE_BB[checksq][ksq] } ^ square_bb(checksq);
    }

    let mut b = pos.attacks_from_king(ksq) & !pos.pieces_c(us) & !slider_attacks;
    while b != 0 {
        moves[idx].mv = make_move(ksq, pop_lsb(&mut b));
        idx += 1;
    }

    if more_than_one(pos.checkers()) {
        return idx;
    }

    let checksq = lsb(pos.checkers());
    let target = between_bb(checksq, ksq) | square_bb(checksq);

    if us == WHITE {
        generate_all::<WHITE>(GenType::Evasions, pos, moves, idx, target)
    } else {
        generate_all::<BLACK>(GenType::Evasions, pos, moves, idx, target)
    }
}

pub fn generate_legal(pos: &Position, moves: &mut [ExtMove], start: usize) -> usize {
    let us = pos.side_to_move();
    let pinned = pos.blockers_for_king(us) & pos.pieces_c(us);
    let ksq = pos.square(us, KING);
    let mut cur = start;

    let mut end = if pos.checkers() != 0 {
        generate_evasions(pos, moves, start)
    } else {
        generate_non_evasions(pos, moves, start)
    };

    while cur != end {
        let mv = moves[cur].mv;
        if (pinned != 0 || from_sq(mv) == ksq || type_of_move(mv) == ENPASSANT) && !pos.legal(mv) {
            end -= 1;
            moves[cur].mv = moves[end].mv;
        } else {
            cur += 1;
        }
    }

    end
}
