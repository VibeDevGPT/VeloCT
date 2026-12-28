use std::collections::VecDeque;
use std::fmt;
use std::sync::atomic::Ordering;

use crate::bitboard::*;
use crate::material;
use crate::misc::{prefetch, PRNG};
use crate::movegen::MoveList;
use crate::pawns;
use crate::psqt::{PIECE_VALUE, PSQ};
use crate::thread::Thread;
use crate::tt::TT;
use crate::types::*;
use crate::uci;

pub const PIECE_TO_CHAR: &[u8] = b" PNBRQK  pnbrqk";

const PIECES: [Piece; 12] = [
    W_PAWN, W_KNIGHT, W_BISHOP, W_ROOK, W_QUEEN, W_KING,
    B_PAWN, B_KNIGHT, B_BISHOP, B_ROOK, B_QUEEN, B_KING,
];

pub mod zobrist {
    use super::*;
    pub static mut PSQ: [[Key; SQUARE_NB]; PIECE_NB] = [[0; SQUARE_NB]; PIECE_NB];
    pub static mut ENPASSANT: [Key; FILE_NB] = [0; FILE_NB];
    pub static mut CASTLING: [Key; CASTLING_RIGHT_NB] = [0; CASTLING_RIGHT_NB];
    pub static mut SIDE: Key = 0;
    pub static mut NO_PAWNS: Key = 0;
}

#[inline(always)]
fn h1(h: Key) -> usize {
    (h & 0x1fff) as usize
}

#[inline(always)]
fn h2(h: Key) -> usize {
    ((h >> 16) & 0x1fff) as usize
}

static mut CUCKOO: [Key; 8192] = [0; 8192];
static mut CUCKOO_MOVE: [Move; 8192] = [MOVE_NONE; 8192];

#[derive(Clone, Copy)]
pub struct StateInfo {
    pub pawn_key: Key,
    pub material_key: Key,
    pub non_pawn_material: [Value; COLOR_NB],
    pub castling_rights: i32,
    pub rule50: i32,
    pub plies_from_null: i32,
    pub ep_square: Square,

    pub key: Key,
    pub checkers_bb: Bitboard,
    pub captured_piece: Piece,
    pub previous: *mut StateInfo,
    pub blockers_for_king: [Bitboard; COLOR_NB],
    pub pinners: [Bitboard; COLOR_NB],
    pub check_squares: [Bitboard; PIECE_TYPE_NB],
    pub repetition: i32,
}

impl Default for StateInfo {
    fn default() -> Self {
        Self {
            pawn_key: 0,
            material_key: 0,
            non_pawn_material: [0; COLOR_NB],
            castling_rights: 0,
            rule50: 0,
            plies_from_null: 0,
            ep_square: SQ_NONE,
            key: 0,
            checkers_bb: 0,
            captured_piece: NO_PIECE,
            previous: std::ptr::null_mut(),
            blockers_for_king: [0; COLOR_NB],
            pinners: [0; COLOR_NB],
            check_squares: [0; PIECE_TYPE_NB],
            repetition: 0,
        }
    }
}

pub type StateList = VecDeque<Box<StateInfo>>;

pub struct Position {
    board: [Piece; SQUARE_NB],
    by_type_bb: [Bitboard; PIECE_TYPE_NB],
    by_color_bb: [Bitboard; COLOR_NB],
    piece_count: [i32; PIECE_NB],
    piece_list: [[Square; 16]; PIECE_NB],
    index: [i32; SQUARE_NB],
    castling_rights_mask: [i32; SQUARE_NB],
    castling_rook_square: [Square; CASTLING_RIGHT_NB],
    castling_path: [Bitboard; CASTLING_RIGHT_NB],
    game_ply: i32,
    side_to_move: Color,
    psq: Score,
    this_thread: *mut Thread,
    st: *mut StateInfo,
    chess960: bool,
}

impl Default for Position {
    fn default() -> Self {
        Self {
            board: [NO_PIECE; SQUARE_NB],
            by_type_bb: [0; PIECE_TYPE_NB],
            by_color_bb: [0; COLOR_NB],
            piece_count: [0; PIECE_NB],
            piece_list: [[SQ_NONE; 16]; PIECE_NB],
            index: [0; SQUARE_NB],
            castling_rights_mask: [0; SQUARE_NB],
            castling_rook_square: [SQ_NONE; CASTLING_RIGHT_NB],
            castling_path: [0; CASTLING_RIGHT_NB],
            game_ply: 0,
            side_to_move: WHITE,
            psq: SCORE_ZERO,
            this_thread: std::ptr::null_mut(),
            st: std::ptr::null_mut(),
            chess960: false,
        }
    }
}

unsafe impl Send for Position {}
unsafe impl Sync for Position {}

pub fn init() {
    let mut rng = PRNG::new(1070372);
    unsafe {
        for &pc in &PIECES {
            for s in SQ_A1..=SQ_H8 {
                zobrist::PSQ[pc][s] = rng.rand64();
            }
        }
        for f in FILE_A..=FILE_H {
            zobrist::ENPASSANT[f] = rng.rand64();
        }
        for cr in NO_CASTLING..=ANY_CASTLING {
            zobrist::CASTLING[cr] = 0;
            let mut b = cr as Bitboard;
            while b != 0 {
                let k = zobrist::CASTLING[1usize << pop_lsb(&mut b)];
                zobrist::CASTLING[cr] ^= if k != 0 { k } else { rng.rand64() };
            }
        }
        zobrist::SIDE = rng.rand64();
        zobrist::NO_PAWNS = rng.rand64();

        CUCKOO = [0; 8192];
        CUCKOO_MOVE = [MOVE_NONE; 8192];
        let mut count = 0;
        for &pc in &PIECES {
            for s1 in SQ_A1..=SQ_H8 {
                for s2 in (s1 + 1)..=SQ_H8 {
                    if (PSEUDO_ATTACKS[type_of(pc)][s1] & square_bb(s2)) != 0 {
                        let mut mv = make_move(s1, s2);
                        let mut key = zobrist::PSQ[pc][s1] ^ zobrist::PSQ[pc][s2] ^ zobrist::SIDE;
                        let mut i = h1(key);
                        loop {
                            std::mem::swap(&mut CUCKOO[i], &mut key);
                            std::mem::swap(&mut CUCKOO_MOVE[i], &mut mv);
                            if mv == MOVE_NONE {
                                break;
                            }
                            i = if i == h1(key) { h2(key) } else { h1(key) };
                        }
                        count += 1;
                    }
                }
            }
        }
        debug_assert!(count == 3668);
    }
}

impl Position {
    pub fn set(&mut self, fen_str: &str, is_chess960: bool, si: *mut StateInfo, th: *mut Thread) -> &mut Self {
        *self = Position::default();
        unsafe {
            *si = StateInfo::default();
        }
        self.st = si;

        let mut parts = fen_str.split_whitespace();
        let placement = parts.next().unwrap_or("");
        let mut sq = SQ_A8 as i32;
        for ch in placement.bytes() {
            if ch.is_ascii_digit() {
                sq += ((ch - b'0') as i32) * EAST;
            } else if ch == b'/' {
                sq += 2 * SOUTH;
            } else if let Some(idx) = PIECE_TO_CHAR.iter().position(|&b| b == ch) {
                self.put_piece(idx, sq as Square);
                sq += 1;
            }
        }

        let active = parts.next().unwrap_or("w");
        self.side_to_move = if active == "w" { WHITE } else { BLACK };

        let castling = parts.next().unwrap_or("-");
        for ch in castling.bytes() {
            if ch == b'-' {
                break;
            }
            let c = if ch.is_ascii_lowercase() { BLACK } else { WHITE };
            let rook = make_piece(c, ROOK);
            let upper = ch.to_ascii_uppercase();
            let rsq = if upper == b'K' {
                let mut s = relative_square(c, SQ_H1);
                while self.piece_on(s) != rook {
                    s -= 1;
                }
                s
            } else if upper == b'Q' {
                let mut s = relative_square(c, SQ_A1);
                while self.piece_on(s) != rook {
                    s += 1;
                }
                s
            } else if (b'A'..=b'H').contains(&upper) {
                make_square((upper - b'A') as File, relative_rank(c, RANK_1))
            } else {
                continue;
            };
            self.set_castling_right(c, rsq);
        }

        let ep = parts.next().unwrap_or("-");
        let ep_bytes = ep.as_bytes();
        unsafe {
            if ep_bytes.len() >= 2
                && (b'a'..=b'h').contains(&ep_bytes[0])
                && (ep_bytes[1] == b'3' || ep_bytes[1] == b'6')
            {
                (*self.st).ep_square = make_square((ep_bytes[0] - b'a') as File, (ep_bytes[1] - b'1') as Rank);
                let ep_sq = (*self.st).ep_square;
                if (self.attackers_to(ep_sq) & self.pieces_cp(self.side_to_move, PAWN)) == 0
                    || (self.pieces_cp(self.side_to_move ^ 1, PAWN)
                        & square_bb((ep_sq as i32 + pawn_push(self.side_to_move ^ 1)) as Square))
                        == 0
                {
                    (*self.st).ep_square = SQ_NONE;
                }
            } else {
                (*self.st).ep_square = SQ_NONE;
            }

            (*self.st).rule50 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
            let fullmove: i32 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(1);
            self.game_ply = (2 * (fullmove - 1)).max(0) + if self.side_to_move == BLACK { 1 } else { 0 };
        }

        self.chess960 = is_chess960;
        self.this_thread = th;
        self.set_state(si);
        self
    }

    pub fn set_code(&mut self, code: &str, c: Color, si: *mut StateInfo) -> &mut Self {
        let k2 = code[1..].find('K').unwrap() + 1;
        let mut sides = [code[k2..].to_string(), code[..k2].to_string()];
        sides[c] = sides[c].to_lowercase();
        let fen_str = format!(
            "8/{}{}/8/8/8/8/{}{}/8 w - - 0 10",
            sides[0],
            8 - sides[0].len(),
            sides[1],
            8 - sides[1].len()
        );
        self.set(&fen_str, false, si, std::ptr::null_mut())
    }

    pub fn fen(&self) -> String {
        let mut ss = String::new();
        for r in (RANK_1..=RANK_8).rev() {
            let mut f = FILE_A;
            while f <= FILE_H {
                let mut empty_cnt = 0;
                while f <= FILE_H && self.empty(make_square(f, r)) {
                    empty_cnt += 1;
                    f += 1;
                }
                if empty_cnt != 0 {
                    ss.push((b'0' + empty_cnt as u8) as char);
                }
                if f <= FILE_H {
                    ss.push(PIECE_TO_CHAR[self.piece_on(make_square(f, r))] as char);
                    f += 1;
                }
            }
            if r > RANK_1 {
                ss.push('/');
            }
        }

        ss.push_str(if self.side_to_move == WHITE { " w " } else { " b " });

        if self.can_castle(WHITE_OO) {
            ss.push(if self.chess960 {
                (b'A' + file_of(self.castling_rook_square(WHITE_OO)) as u8) as char
            } else {
                'K'
            });
        }
        if self.can_castle(WHITE_OOO) {
            ss.push(if self.chess960 {
                (b'A' + file_of(self.castling_rook_square(WHITE_OOO)) as u8) as char
            } else {
                'Q'
            });
        }
        if self.can_castle(BLACK_OO) {
            ss.push(if self.chess960 {
                (b'a' + file_of(self.castling_rook_square(BLACK_OO)) as u8) as char
            } else {
                'k'
            });
        }
        if self.can_castle(BLACK_OOO) {
            ss.push(if self.chess960 {
                (b'a' + file_of(self.castling_rook_square(BLACK_OOO)) as u8) as char
            } else {
                'q'
            });
        }
        if !self.can_castle(ANY_CASTLING) {
            ss.push('-');
        }

        if self.ep_square() == SQ_NONE {
            ss.push_str(" - ");
        } else {
            ss.push(' ');
            ss.push_str(&uci::square(self.ep_square()));
            ss.push(' ');
        }

        let r50 = self.rule50_count();
        let fullmove = 1 + (self.game_ply - if self.side_to_move == BLACK { 1 } else { 0 }) / 2;
        ss.push_str(&format!("{} {}", r50, fullmove));
        ss
    }

    fn set_castling_right(&mut self, c: Color, rfrom: Square) {
        let kfrom = self.square(c, KING);
        let cr = castling_rights_color_side(
            c,
            if kfrom < rfrom { KING_SIDE_CASTLING } else { QUEEN_SIDE_CASTLING },
        );

        unsafe {
            (*self.st).castling_rights |= cr as i32;
        }
        self.castling_rights_mask[kfrom] |= cr as i32;
        self.castling_rights_mask[rfrom] |= cr as i32;
        self.castling_rook_square[cr] = rfrom;

        let kto = relative_square(c, if (cr & KING_SIDE_CASTLING) != 0 { SQ_G1 } else { SQ_C1 });
        let rto = relative_square(c, if (cr & KING_SIDE_CASTLING) != 0 { SQ_F1 } else { SQ_D1 });

        self.castling_path[cr] = (between_bb(rfrom, rto) | between_bb(kfrom, kto) | square_bb(rto) | square_bb(kto))
            & !(square_bb(kfrom) | square_bb(rfrom));
    }

    fn set_check_info(&self, si: *mut StateInfo) {
        unsafe {
            (*si).blockers_for_king[WHITE] =
                self.slider_blockers(self.pieces_c(BLACK), self.square(WHITE, KING), &mut (*si).pinners[BLACK]);
            (*si).blockers_for_king[BLACK] =
                self.slider_blockers(self.pieces_c(WHITE), self.square(BLACK, KING), &mut (*si).pinners[WHITE]);

            let ksq = self.square(self.side_to_move ^ 1, KING);
            (*si).check_squares[PAWN] = self.attacks_from_pawn(ksq, self.side_to_move ^ 1);
            (*si).check_squares[KNIGHT] = self.attacks_from_knight(ksq);
            (*si).check_squares[BISHOP] = self.attacks_from_bishop(ksq);
            (*si).check_squares[ROOK] = self.attacks_from_rook(ksq);
            (*si).check_squares[QUEEN] = (*si).check_squares[BISHOP] | (*si).check_squares[ROOK];
            (*si).check_squares[KING] = 0;
        }
    }

    fn set_state(&self, si: *mut StateInfo) {
        unsafe {
            (*si).key = 0;
            (*si).material_key = 0;
            (*si).pawn_key = zobrist::NO_PAWNS;
            (*si).non_pawn_material = [VALUE_ZERO; COLOR_NB];
            (*si).checkers_bb = self.attackers_to(self.square(self.side_to_move, KING)) & self.pieces_c(self.side_to_move ^ 1);

            self.set_check_info(si);

            let mut b = self.pieces();
            while b != 0 {
                let s = pop_lsb(&mut b);
                let pc = self.piece_on(s);
                (*si).key ^= zobrist::PSQ[pc][s];

                if type_of(pc) == PAWN {
                    (*si).pawn_key ^= zobrist::PSQ[pc][s];
                } else if type_of(pc) != KING {
                    (*si).non_pawn_material[color_of(pc)] += PIECE_VALUE[MG][pc];
                }
            }

            if (*si).ep_square != SQ_NONE {
                (*si).key ^= zobrist::ENPASSANT[file_of((*si).ep_square)];
            }
            if self.side_to_move == BLACK {
                (*si).key ^= zobrist::SIDE;
            }
            (*si).key ^= zobrist::CASTLING[(*si).castling_rights as usize];

            for &pc in &PIECES {
                for cnt in 0..self.piece_count[pc] as usize {
                    (*si).material_key ^= zobrist::PSQ[pc][cnt];
                }
            }
        }
    }

    pub fn slider_blockers(&self, sliders: Bitboard, s: Square, pinners: &mut Bitboard) -> Bitboard {
        let mut blockers: Bitboard = 0;
        *pinners = 0;

        let mut snipers = unsafe {
            ((PSEUDO_ATTACKS[ROOK][s] & self.pieces_pp(QUEEN, ROOK))
                | (PSEUDO_ATTACKS[BISHOP][s] & self.pieces_pp(QUEEN, BISHOP)))
                & sliders
        };
        let occupancy = self.pieces() ^ snipers;

        while snipers != 0 {
            let sniper_sq = pop_lsb(&mut snipers);
            let b = between_bb(s, sniper_sq) & occupancy;
            if b != 0 && !more_than_one(b) {
                blockers |= b;
                if (b & self.pieces_c(color_of(self.piece_on(s)))) != 0 {
                    *pinners |= square_bb(sniper_sq);
                }
            }
        }
        blockers
    }

    #[inline(always)]
    pub fn attackers_to(&self, s: Square) -> Bitboard {
        self.attackers_to_occ(s, self.by_type_bb[ALL_PIECES])
    }

    #[inline(always)]
    pub fn attackers_to_occ(&self, s: Square, occupied: Bitboard) -> Bitboard {
        (self.attacks_from_pawn(s, BLACK) & self.pieces_cp(WHITE, PAWN))
            | (self.attacks_from_pawn(s, WHITE) & self.pieces_cp(BLACK, PAWN))
            | (self.attacks_from_knight(s) & self.pieces_pt(KNIGHT))
            | (attacks_bb_rook(s, occupied) & self.pieces_pp(ROOK, QUEEN))
            | (attacks_bb_bishop(s, occupied) & self.pieces_pp(BISHOP, QUEEN))
            | (self.attacks_from_king(s) & self.pieces_pt(KING))
    }

    pub fn legal(&self, m: Move) -> bool {
        debug_assert!(is_ok_move(m));
        let us = self.side_to_move;
        let from = from_sq(m);
        let mut to = to_sq(m);

        if type_of_move(m) == ENPASSANT {
            let ksq = self.square(us, KING);
            let capsq = (to as i32 - pawn_push(us)) as Square;
            let occupied = (self.pieces() ^ square_bb(from) ^ square_bb(capsq)) | square_bb(to);

            return (attacks_bb_rook(ksq, occupied) & self.pieces_cpp(us ^ 1, QUEEN, ROOK)) == 0
                && (attacks_bb_bishop(ksq, occupied) & self.pieces_cpp(us ^ 1, QUEEN, BISHOP)) == 0;
        }

        if type_of_move(m) == CASTLING {
            to = relative_square(us, if to > from { SQ_G1 } else { SQ_C1 });
            let step = if to > from { WEST } else { EAST };

            let mut s = to;
            while s != from {
                if (self.attackers_to(s) & self.pieces_c(us ^ 1)) != 0 {
                    return false;
                }
                s = (s as i32 + step) as Square;
            }

            return !self.chess960
                || (attacks_bb_rook(to, self.pieces() ^ square_bb(to_sq(m))) & self.pieces_cpp(us ^ 1, ROOK, QUEEN)) == 0;
        }

        if type_of(self.piece_on(from)) == KING {
            return (self.attackers_to(to) & self.pieces_c(us ^ 1)) == 0;
        }

        (self.blockers_for_king(us) & square_bb(from)) == 0 || aligned(from, to, self.square(us, KING))
    }

    pub fn pseudo_legal(&self, m: Move) -> bool {
        let us = self.side_to_move;
        let from = from_sq(m);
        let to = to_sq(m);
        let pc = self.moved_piece(m);

        if type_of_move(m) != NORMAL {
            return MoveList::legal(self).contains(m);
        }
        if promotion_type(m) - KNIGHT != NO_PIECE_TYPE {
            return false;
        }
        if pc == NO_PIECE || color_of(pc) != us {
            return false;
        }
        if (self.pieces_c(us) & square_bb(to)) != 0 {
            return false;
        }

        if type_of(pc) == PAWN {
            if ((RANK_8_BB | RANK_1_BB) & square_bb(to)) != 0 {
                return false;
            }
            if (self.attacks_from_pawn(from, us) & self.pieces_c(us ^ 1) & square_bb(to)) == 0
                && !((from as i32 + pawn_push(us) == to as i32) && self.empty(to))
                && !((from as i32 + 2 * pawn_push(us) == to as i32)
                    && rank_of(from) == relative_rank(us, RANK_2)
                    && self.empty(to)
                    && self.empty((to as i32 - pawn_push(us)) as Square))
            {
                return false;
            }
        } else if (self.attacks_from(type_of(pc), from) & square_bb(to)) == 0 {
            return false;
        }

        if self.checkers() != 0 {
            if type_of(pc) != KING {
                if more_than_one(self.checkers()) {
                    return false;
                }
                if ((between_bb(lsb(self.checkers()), self.square(us, KING)) | self.checkers()) & square_bb(to)) == 0 {
                    return false;
                }
            } else if (self.attackers_to_occ(to, self.pieces() ^ square_bb(from)) & self.pieces_c(us ^ 1)) != 0 {
                return false;
            }
        }

        true
    }

    pub fn gives_check(&self, m: Move) -> bool {
        let from = from_sq(m);
        let to = to_sq(m);
        let them = self.side_to_move ^ 1;

        unsafe {
            if ((*self.st).check_squares[type_of(self.piece_on(from))] & square_bb(to)) != 0 {
                return true;
            }
            if ((*self.st).blockers_for_king[them] & square_bb(from)) != 0
                && !aligned(from, to, self.square(them, KING))
            {
                return true;
            }
        }

        match type_of_move(m) {
            NORMAL => false,
            PROMOTION => {
                (attacks_bb(promotion_type(m), to, self.pieces() ^ square_bb(from)) & square_bb(self.square(them, KING))) != 0
            }
            ENPASSANT => {
                let capsq = make_square(file_of(to), rank_of(from));
                let b = (self.pieces() ^ square_bb(from) ^ square_bb(capsq)) | square_bb(to);
                let ksq = self.square(them, KING);
                ((attacks_bb_rook(ksq, b) & self.pieces_cpp(self.side_to_move, QUEEN, ROOK))
                    | (attacks_bb_bishop(ksq, b) & self.pieces_cpp(self.side_to_move, QUEEN, BISHOP)))
                    != 0
            }
            CASTLING => {
                let kfrom = from;
                let rfrom = to;
                let kto = relative_square(self.side_to_move, if rfrom > kfrom { SQ_G1 } else { SQ_C1 });
                let rto = relative_square(self.side_to_move, if rfrom > kfrom { SQ_F1 } else { SQ_D1 });
                let ksq = self.square(them, KING);
                unsafe {
                    (PSEUDO_ATTACKS[ROOK][rto] & square_bb(ksq)) != 0
                        && (attacks_bb_rook(
                            rto,
                            (self.pieces() ^ square_bb(kfrom) ^ square_bb(rfrom)) | square_bb(rto) | square_bb(kto),
                        ) & square_bb(ksq))
                            != 0
                }
            }
            _ => unreachable!(),
        }
    }

    #[inline(always)]
    pub fn do_move(&mut self, m: Move, new_st: *mut StateInfo) {
        let gc = self.gives_check(m);
        self.do_move_check(m, new_st, gc);
    }

    pub fn do_move_check(&mut self, m: Move, new_st: *mut StateInfo, gives_check: bool) {
        unsafe {
            if !self.this_thread.is_null() {
                (*self.this_thread).nodes.fetch_add(1, Ordering::Relaxed);
            }
            let mut k = (*self.st).key ^ zobrist::SIDE;

            (*new_st).pawn_key = (*self.st).pawn_key;
            (*new_st).material_key = (*self.st).material_key;
            (*new_st).non_pawn_material = (*self.st).non_pawn_material;
            (*new_st).castling_rights = (*self.st).castling_rights;
            (*new_st).rule50 = (*self.st).rule50;
            (*new_st).plies_from_null = (*self.st).plies_from_null;
            (*new_st).ep_square = (*self.st).ep_square;
            (*new_st).previous = self.st;
            self.st = new_st;

            self.game_ply += 1;
            (*self.st).rule50 += 1;
            (*self.st).plies_from_null += 1;

            let us = self.side_to_move;
            let them = us ^ 1;
            let from = from_sq(m);
            let mut to = to_sq(m);
            let pc = self.piece_on(from);
            let mut captured = if type_of_move(m) == ENPASSANT {
                make_piece(them, PAWN)
            } else {
                self.piece_on(to)
            };

            if type_of_move(m) == CASTLING {
                let (mut rfrom, mut rto) = (SQ_NONE, SQ_NONE);
                self.do_castling::<true>(us, from, &mut to, &mut rfrom, &mut rto);
                k ^= zobrist::PSQ[captured][rfrom] ^ zobrist::PSQ[captured][rto];
                captured = NO_PIECE;
            }

            if captured != NO_PIECE {
                let mut capsq = to;
                if type_of(captured) == PAWN {
                    if type_of_move(m) == ENPASSANT {
                        capsq = (capsq as i32 - pawn_push(us)) as Square;
                        self.board[capsq] = NO_PIECE;
                    }
                    (*self.st).pawn_key ^= zobrist::PSQ[captured][capsq];
                } else {
                    (*self.st).non_pawn_material[them] -= PIECE_VALUE[MG][captured];
                }

                self.remove_piece(captured, capsq);
                k ^= zobrist::PSQ[captured][capsq];
                (*self.st).material_key ^= zobrist::PSQ[captured][self.piece_count[captured] as usize];
                if !self.this_thread.is_null() {
                    prefetch((*self.this_thread).material_table.get_mut((*self.st).material_key));
                }
                (*self.st).rule50 = 0;
            }

            k ^= zobrist::PSQ[pc][from] ^ zobrist::PSQ[pc][to];

            if (*self.st).ep_square != SQ_NONE {
                k ^= zobrist::ENPASSANT[file_of((*self.st).ep_square)];
                (*self.st).ep_square = SQ_NONE;
            }

            if (*self.st).castling_rights != 0 && (self.castling_rights_mask[from] | self.castling_rights_mask[to]) != 0 {
                let cr = self.castling_rights_mask[from] | self.castling_rights_mask[to];
                k ^= zobrist::CASTLING[((*self.st).castling_rights & cr) as usize];
                (*self.st).castling_rights &= !cr;
            }

            if type_of_move(m) != CASTLING {
                self.move_piece(pc, from, to);
            }

            if type_of(pc) == PAWN {
                if (to ^ from) == 16
                    && (self.attacks_from_pawn((to as i32 - pawn_push(us)) as Square, us) & self.pieces_cp(them, PAWN)) != 0
                {
                    (*self.st).ep_square = (to as i32 - pawn_push(us)) as Square;
                    k ^= zobrist::ENPASSANT[file_of((*self.st).ep_square)];
                } else if type_of_move(m) == PROMOTION {
                    let promotion = make_piece(us, promotion_type(m));
                    self.remove_piece(pc, to);
                    self.put_piece(promotion, to);

                    k ^= zobrist::PSQ[pc][to] ^ zobrist::PSQ[promotion][to];
                    (*self.st).pawn_key ^= zobrist::PSQ[pc][to];
                    (*self.st).material_key ^= zobrist::PSQ[promotion][(self.piece_count[promotion] - 1) as usize]
                        ^ zobrist::PSQ[pc][self.piece_count[pc] as usize];
                    (*self.st).non_pawn_material[us] += PIECE_VALUE[MG][promotion];
                }

                (*self.st).pawn_key ^= zobrist::PSQ[pc][from] ^ zobrist::PSQ[pc][to];
                (*self.st).rule50 = 0;
            }

            (*self.st).captured_piece = captured;
            (*self.st).key = k;
            (*self.st).checkers_bb = if gives_check {
                self.attackers_to(self.square(them, KING)) & self.pieces_c(us)
            } else {
                0
            };

            self.side_to_move ^= 1;
            self.set_check_info(self.st);

            (*self.st).repetition = 0;
            let end = (*self.st).rule50.min((*self.st).plies_from_null);
            if end >= 4 {
                let mut stp = (*(*self.st).previous).previous;
                let mut i = 4;
                while i <= end {
                    stp = (*(*stp).previous).previous;
                    if (*stp).key == (*self.st).key {
                        (*self.st).repetition = if (*stp).repetition != 0 { -i } else { i };
                        break;
                    }
                    i += 2;
                }
            }
        }
    }

    pub fn undo_move(&mut self, m: Move) {
        self.side_to_move ^= 1;
        let us = self.side_to_move;
        let from = from_sq(m);
        let mut to = to_sq(m);
        let mut pc = self.piece_on(to);

        if type_of_move(m) == PROMOTION {
            self.remove_piece(pc, to);
            pc = make_piece(us, PAWN);
            self.put_piece(pc, to);
        }

        if type_of_move(m) == CASTLING {
            let (mut rfrom, mut rto) = (SQ_NONE, SQ_NONE);
            self.do_castling::<false>(us, from, &mut to, &mut rfrom, &mut rto);
        } else {
            self.move_piece(pc, to, from);
            let captured = unsafe { (*self.st).captured_piece };
            if captured != NO_PIECE {
                let mut capsq = to;
                if type_of_move(m) == ENPASSANT {
                    capsq = (capsq as i32 - pawn_push(us)) as Square;
                }
                self.put_piece(captured, capsq);
            }
        }

        unsafe {
            self.st = (*self.st).previous;
        }
        self.game_ply -= 1;
    }

    fn do_castling<const DO: bool>(
        &mut self,
        us: Color,
        from: Square,
        to: &mut Square,
        rfrom: &mut Square,
        rto: &mut Square,
    ) {
        let king_side = *to > from;
        *rfrom = *to;
        *rto = relative_square(us, if king_side { SQ_F1 } else { SQ_D1 });
        *to = relative_square(us, if king_side { SQ_G1 } else { SQ_C1 });

        self.remove_piece(make_piece(us, KING), if DO { from } else { *to });
        self.remove_piece(make_piece(us, ROOK), if DO { *rfrom } else { *rto });
        self.board[if DO { from } else { *to }] = NO_PIECE;
        self.board[if DO { *rfrom } else { *rto }] = NO_PIECE;
        self.put_piece(make_piece(us, KING), if DO { *to } else { from });
        self.put_piece(make_piece(us, ROOK), if DO { *rto } else { *rfrom });
    }

    pub fn do_null_move(&mut self, new_st: *mut StateInfo) {
        unsafe {
            *new_st = *self.st;
            (*new_st).previous = self.st;
            self.st = new_st;

            if (*self.st).ep_square != SQ_NONE {
                (*self.st).key ^= zobrist::ENPASSANT[file_of((*self.st).ep_square)];
                (*self.st).ep_square = SQ_NONE;
            }
            (*self.st).key ^= zobrist::SIDE;
            prefetch(TT.first_entry((*self.st).key));

            (*self.st).rule50 += 1;
            (*self.st).plies_from_null = 0;
            self.side_to_move ^= 1;
            self.set_check_info(self.st);
            (*self.st).repetition = 0;
        }
    }

    pub fn undo_null_move(&mut self) {
        unsafe {
            self.st = (*self.st).previous;
        }
        self.side_to_move ^= 1;
    }

    pub fn key_after(&self, m: Move) -> Key {
        let from = from_sq(m);
        let to = to_sq(m);
        let pc = self.piece_on(from);
        let captured = self.piece_on(to);
        unsafe {
            let mut k = (*self.st).key ^ zobrist::SIDE;
            if captured != NO_PIECE {
                k ^= zobrist::PSQ[captured][to];
            }
            k ^ zobrist::PSQ[pc][to] ^ zobrist::PSQ[pc][from]
        }
    }

    pub fn see_ge(&self, m: Move, threshold: Value) -> bool {
        if type_of_move(m) != NORMAL {
            return VALUE_ZERO >= threshold;
        }

        let from = from_sq(m);
        let to = to_sq(m);

        let mut swap = PIECE_VALUE[MG][self.piece_on(to)] - threshold;
        if swap < 0 {
            return false;
        }

        swap = PIECE_VALUE[MG][self.piece_on(from)] - swap;
        if swap <= 0 {
            return true;
        }

        let mut occupied = self.pieces() ^ square_bb(from) ^ square_bb(to);
        let mut stm = color_of(self.piece_on(from));
        let mut attackers = self.attackers_to_occ(to, occupied);
        let mut res = 1;

        loop {
            stm ^= 1;
            attackers &= occupied;

            let mut stm_attackers = attackers & self.pieces_c(stm);
            if stm_attackers == 0 {
                break;
            }

            unsafe {
                if ((*self.st).pinners[stm ^ 1] & occupied) != 0 {
                    stm_attackers &= !(*self.st).blockers_for_king[stm];
                }
            }
            if stm_attackers == 0 {
                break;
            }

            res ^= 1;

            let mut bb = stm_attackers & self.pieces_pt(PAWN);
            if bb != 0 {
                swap = PAWN_VALUE_MG - swap;
                if swap < res {
                    break;
                }
                occupied ^= square_bb(lsb(bb));
                attackers |= attacks_bb_bishop(to, occupied) & self.pieces_pp(BISHOP, QUEEN);
                continue;
            }

            bb = stm_attackers & self.pieces_pt(KNIGHT);
            if bb != 0 {
                swap = KNIGHT_VALUE_MG - swap;
                if swap < res {
                    break;
                }
                occupied ^= square_bb(lsb(bb));
                continue;
            }

            bb = stm_attackers & self.pieces_pt(BISHOP);
            if bb != 0 {
                swap = BISHOP_VALUE_MG - swap;
                if swap < res {
                    break;
                }
                occupied ^= square_bb(lsb(bb));
                attackers |= attacks_bb_bishop(to, occupied) & self.pieces_pp(BISHOP, QUEEN);
                continue;
            }

            bb = stm_attackers & self.pieces_pt(ROOK);
            if bb != 0 {
                swap = ROOK_VALUE_MG - swap;
                if swap < res {
                    break;
                }
                occupied ^= square_bb(lsb(bb));
                attackers |= attacks_bb_rook(to, occupied) & self.pieces_pp(ROOK, QUEEN);
                continue;
            }

            bb = stm_attackers & self.pieces_pt(QUEEN);
            if bb != 0 {
                swap = QUEEN_VALUE_MG - swap;
                if swap < res {
                    break;
                }
                occupied ^= square_bb(lsb(bb));
                attackers |= (attacks_bb_bishop(to, occupied) & self.pieces_pp(BISHOP, QUEEN))
                    | (attacks_bb_rook(to, occupied) & self.pieces_pp(ROOK, QUEEN));
                continue;
            }

            return if (attackers & !self.pieces_c(stm)) != 0 {
                (res ^ 1) != 0
            } else {
                res != 0
            };
        }

        res != 0
    }

    pub fn is_draw(&self, ply: i32) -> bool {
        unsafe {
            if (*self.st).rule50 > 99 && (self.checkers() == 0 || MoveList::legal(self).len() != 0) {
                return true;
            }
            if (*self.st).repetition != 0 && (*self.st).repetition < ply {
                return true;
            }
        }
        false
    }

    pub fn has_repeated(&self) -> bool {
        unsafe {
            let mut stc = self.st;
            let mut end = (*self.st).rule50.min((*self.st).plies_from_null);
            while end >= 4 {
                end -= 1;
                if (*stc).repetition != 0 {
                    return true;
                }
                stc = (*stc).previous;
            }
        }
        false
    }

    pub fn has_game_cycle(&self, ply: i32) -> bool {
        unsafe {
            let end = (*self.st).rule50.min((*self.st).plies_from_null);
            if end < 3 {
                return false;
            }

            let original_key = (*self.st).key;
            let mut stp = (*self.st).previous;
            let mut i = 3;
            while i <= end {
                stp = (*(*stp).previous).previous;
                let move_key = original_key ^ (*stp).key;
                let mut j = h1(move_key);
                let found = if CUCKOO[j] == move_key {
                    true
                } else {
                    j = h2(move_key);
                    CUCKOO[j] == move_key
                };

                if found {
                    let mv = CUCKOO_MOVE[j];
                    let s1 = from_sq(mv);
                    let s2 = to_sq(mv);
                    if (between_bb(s1, s2) & self.pieces()) == 0 {
                        if ply > i {
                            return true;
                        }
                        if color_of(self.piece_on(if self.empty(s1) { s2 } else { s1 })) != self.side_to_move {
                            i += 2;
                            continue;
                        }
                        if (*stp).repetition != 0 {
                            return true;
                        }
                    }
                }
                i += 2;
            }
        }
        false
    }

    pub fn flip(&mut self) {
        let fen = self.fen();
        let parts: Vec<&str> = fen.split_whitespace().collect();
        let ranks: Vec<&str> = parts[0].split('/').rev().collect();
        let mut f = ranks.join("/");
        f.push(' ');
        f.push_str(if parts[1] == "w" { "B " } else { "W " });
        f.push_str(parts[2]);
        f.push(' ');
        let swapped: String = f
            .chars()
            .map(|c| {
                if c.is_ascii_lowercase() {
                    c.to_ascii_uppercase()
                } else if c.is_ascii_uppercase() {
                    c.to_ascii_lowercase()
                } else {
                    c
                }
            })
            .collect();
        let ep = if parts[3] == "-" {
            "-".to_string()
        } else {
            let b = parts[3].as_bytes();
            format!("{}{}", b[0] as char, if b[1] == b'3' { '6' } else { '3' })
        };
        let full = format!("{}{} {} {}", swapped, ep, parts[4], parts[5]);
        let st = self.st;
        let th = self.this_thread;
        let c960 = self.chess960;
        self.set(&full, c960, st, th);
    }

    #[inline(always)]
    pub fn side_to_move(&self) -> Color { self.side_to_move }
    #[inline(always)]
    pub fn empty(&self, s: Square) -> bool { unsafe { *self.board.get_unchecked(s) == NO_PIECE } }
    #[inline(always)]
    pub fn piece_on(&self, s: Square) -> Piece { unsafe { *self.board.get_unchecked(s) } }
    #[inline(always)]
    pub fn moved_piece(&self, m: Move) -> Piece { unsafe { *self.board.get_unchecked(from_sq(m)) } }
    #[inline(always)]
    pub fn pieces(&self) -> Bitboard { self.by_type_bb[ALL_PIECES] }
    #[inline(always)]
    pub fn pieces_pt(&self, pt: PieceType) -> Bitboard { self.by_type_bb[pt] }
    #[inline(always)]
    pub fn pieces_pp(&self, pt1: PieceType, pt2: PieceType) -> Bitboard { self.by_type_bb[pt1] | self.by_type_bb[pt2] }
    #[inline(always)]
    pub fn pieces_c(&self, c: Color) -> Bitboard { self.by_color_bb[c] }
    #[inline(always)]
    pub fn pieces_cp(&self, c: Color, pt: PieceType) -> Bitboard { self.by_color_bb[c] & self.by_type_bb[pt] }
    #[inline(always)]
    pub fn pieces_cpp(&self, c: Color, pt1: PieceType, pt2: PieceType) -> Bitboard {
        self.by_color_bb[c] & (self.by_type_bb[pt1] | self.by_type_bb[pt2])
    }
    #[inline(always)]
    pub fn count_pt(&self, c: Color, pt: PieceType) -> i32 { self.piece_count[make_piece(c, pt)] }
    #[inline(always)]
    pub fn count_all_pt(&self, pt: PieceType) -> i32 {
        self.piece_count[make_piece(WHITE, pt)] + self.piece_count[make_piece(BLACK, pt)]
    }
    #[inline(always)]
    pub fn squares(&self, c: Color, pt: PieceType) -> &[Square; 16] { &self.piece_list[make_piece(c, pt)] }
    #[inline(always)]
    pub fn square(&self, c: Color, pt: PieceType) -> Square { self.piece_list[make_piece(c, pt)][0] }
    #[inline(always)]
    pub fn ep_square(&self) -> Square { unsafe { (*self.st).ep_square } }
    #[inline(always)]
    pub fn is_on_semiopen_file(&self, c: Color, s: Square) -> bool { (self.pieces_cp(c, PAWN) & file_bb(s)) == 0 }
    #[inline(always)]
    pub fn can_castle(&self, cr: CastlingRights) -> bool { unsafe { ((*self.st).castling_rights & cr as i32) != 0 } }
    #[inline(always)]
    pub fn castling_rights(&self, c: Color) -> i32 {
        unsafe { (*self.st).castling_rights & if c == WHITE { WHITE_CASTLING } else { BLACK_CASTLING } as i32 }
    }
    #[inline(always)]
    pub fn castling_impeded(&self, cr: CastlingRights) -> bool { (self.by_type_bb[ALL_PIECES] & self.castling_path[cr]) != 0 }
    #[inline(always)]
    pub fn castling_rook_square(&self, cr: CastlingRights) -> Square { self.castling_rook_square[cr] }
    #[inline(always)]
    pub fn attacks_from(&self, pt: PieceType, s: Square) -> Bitboard { attacks_bb(pt, s, self.by_type_bb[ALL_PIECES]) }
    #[inline(always)]
    pub fn attacks_from_king(&self, s: Square) -> Bitboard { unsafe { *PSEUDO_ATTACKS.get_unchecked(KING).get_unchecked(s) } }
    #[inline(always)]
    pub fn attacks_from_knight(&self, s: Square) -> Bitboard { unsafe { *PSEUDO_ATTACKS.get_unchecked(KNIGHT).get_unchecked(s) } }
    #[inline(always)]
    pub fn attacks_from_bishop(&self, s: Square) -> Bitboard { attacks_bb_bishop(s, self.by_type_bb[ALL_PIECES]) }
    #[inline(always)]
    pub fn attacks_from_rook(&self, s: Square) -> Bitboard { attacks_bb_rook(s, self.by_type_bb[ALL_PIECES]) }
    #[inline(always)]
    pub fn attacks_from_pawn(&self, s: Square, c: Color) -> Bitboard { unsafe { *PAWN_ATTACKS.get_unchecked(c).get_unchecked(s) } }
    #[inline(always)]
    pub fn checkers(&self) -> Bitboard { unsafe { (*self.st).checkers_bb } }
    #[inline(always)]
    pub fn blockers_for_king(&self, c: Color) -> Bitboard { unsafe { (*self.st).blockers_for_king[c] } }
    #[inline(always)]
    pub fn check_squares(&self, pt: PieceType) -> Bitboard { unsafe { (*self.st).check_squares[pt] } }
    #[inline(always)]
    pub fn is_discovery_check_on_king(&self, c: Color, m: Move) -> bool {
        unsafe { ((*self.st).blockers_for_king[c] & square_bb(from_sq(m))) != 0 }
    }
    #[inline(always)]
    pub fn pawn_passed(&self, c: Color, s: Square) -> bool { (self.pieces_cp(c ^ 1, PAWN) & passed_pawn_span(c, s)) == 0 }
    #[inline(always)]
    pub fn advanced_pawn_push(&self, m: Move) -> bool {
        type_of(self.moved_piece(m)) == PAWN && relative_rank_sq(self.side_to_move, to_sq(m)) > RANK_5
    }
    #[inline(always)]
    pub fn pawns_on_same_color_squares(&self, c: Color, s: Square) -> i32 {
        let mask = if (DARK_SQUARES & square_bb(s)) != 0 { DARK_SQUARES } else { !DARK_SQUARES };
        popcount(self.pieces_cp(c, PAWN) & mask)
    }
    #[inline(always)]
    pub fn key(&self) -> Key { unsafe { (*self.st).key } }
    #[inline(always)]
    pub fn pawn_key(&self) -> Key { unsafe { (*self.st).pawn_key } }
    #[inline(always)]
    pub fn material_key(&self) -> Key { unsafe { (*self.st).material_key } }
    #[inline(always)]
    pub fn psq_score(&self) -> Score { self.psq }
    #[inline(always)]
    pub fn non_pawn_material_color(&self, c: Color) -> Value { unsafe { (*self.st).non_pawn_material[c] } }
    #[inline(always)]
    pub fn non_pawn_material(&self) -> Value {
        unsafe { (*self.st).non_pawn_material[WHITE] + (*self.st).non_pawn_material[BLACK] }
    }
    #[inline(always)]
    pub fn game_ply(&self) -> i32 { self.game_ply }
    #[inline(always)]
    pub fn rule50_count(&self) -> i32 { unsafe { (*self.st).rule50 } }
    #[inline(always)]
    pub fn opposite_bishops(&self) -> bool {
        self.piece_count[W_BISHOP] == 1
            && self.piece_count[B_BISHOP] == 1
            && opposite_colors(self.square(WHITE, BISHOP), self.square(BLACK, BISHOP))
    }
    #[inline(always)]
    pub fn is_chess960(&self) -> bool { self.chess960 }
    #[inline(always)]
    pub fn capture_or_promotion(&self, m: Move) -> bool {
        if type_of_move(m) != NORMAL {
            type_of_move(m) != CASTLING
        } else {
            !self.empty(to_sq(m))
        }
    }
    #[inline(always)]
    pub fn capture(&self, m: Move) -> bool {
        (!self.empty(to_sq(m)) && type_of_move(m) != CASTLING) || type_of_move(m) == ENPASSANT
    }
    #[inline(always)]
    pub fn captured_piece(&self) -> Piece { unsafe { (*self.st).captured_piece } }
    #[inline(always)]
    pub fn this_thread(&self) -> *mut Thread { self.this_thread }
    #[inline(always)]
    pub fn this_thread_contempt(&self) -> Score { unsafe { (*self.this_thread).contempt } }
    #[inline(always)]
    pub fn reset_thread_contempt(&self) { unsafe { (*self.this_thread).contempt = SCORE_ZERO; } }
    #[inline(always)]
    pub fn this_thread_material_entry(&self, key: Key) -> *mut material::Entry {
        unsafe { (*self.this_thread).material_table.get_mut(key) }
    }
    #[inline(always)]
    pub fn this_thread_pawns_entry(&self, key: Key) -> *mut pawns::Entry {
        unsafe { (*self.this_thread).pawns_table.get_mut(key) }
    }

    #[inline(always)]
    fn put_piece(&mut self, pc: Piece, s: Square) {
        unsafe { *self.board.get_unchecked_mut(s) = pc; }
        self.by_type_bb[ALL_PIECES] |= square_bb(s);
        self.by_type_bb[type_of(pc)] |= square_bb(s);
        self.by_color_bb[color_of(pc)] |= square_bb(s);
        self.index[s] = self.piece_count[pc];
        self.piece_count[pc] += 1;
        self.piece_list[pc][self.index[s] as usize] = s;
        self.piece_count[make_piece(color_of(pc), ALL_PIECES)] += 1;
        self.psq = self.psq.wrapping_add(unsafe { *PSQ.get_unchecked(pc).get_unchecked(s) });
    }

    #[inline(always)]
    fn remove_piece(&mut self, pc: Piece, s: Square) {
        self.by_type_bb[ALL_PIECES] ^= square_bb(s);
        self.by_type_bb[type_of(pc)] ^= square_bb(s);
        self.by_color_bb[color_of(pc)] ^= square_bb(s);
        self.piece_count[pc] -= 1;
        let last_square = self.piece_list[pc][self.piece_count[pc] as usize];
        self.index[last_square] = self.index[s];
        self.piece_list[pc][self.index[last_square] as usize] = last_square;
        self.piece_list[pc][self.piece_count[pc] as usize] = SQ_NONE;
        self.piece_count[make_piece(color_of(pc), ALL_PIECES)] -= 1;
        self.psq = self.psq.wrapping_sub(unsafe { *PSQ.get_unchecked(pc).get_unchecked(s) });
    }

    #[inline(always)]
    fn move_piece(&mut self, pc: Piece, from: Square, to: Square) {
        let from_to = square_bb(from) | square_bb(to);
        self.by_type_bb[ALL_PIECES] ^= from_to;
        self.by_type_bb[type_of(pc)] ^= from_to;
        self.by_color_bb[color_of(pc)] ^= from_to;
        unsafe { *self.board.get_unchecked_mut(from) = NO_PIECE; }
        unsafe { *self.board.get_unchecked_mut(to) = pc; }
        self.index[to] = self.index[from];
        self.piece_list[pc][self.index[to] as usize] = to;
        self.psq = self.psq.wrapping_add(unsafe { (*PSQ.get_unchecked(pc).get_unchecked(to)).wrapping_sub(*PSQ.get_unchecked(pc).get_unchecked(from)) });
    }
}

impl fmt::Display for Position {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "\n +---+---+---+---+---+---+---+---+")?;
        for r in (RANK_1..=RANK_8).rev() {
            for fl in FILE_A..=FILE_H {
                write!(f, " | {}", PIECE_TO_CHAR[self.piece_on(make_square(fl, r))] as char)?;
            }
            writeln!(f, " |\n +---+---+---+---+---+---+---+---+")?;
        }
        write!(f, "\nFen: {}\nKey: {:016X}\nCheckers: ", self.fen(), self.key())?;
        let mut b = self.checkers();
        while b != 0 {
            write!(f, "{} ", uci::square(pop_lsb(&mut b)))?;
        }
        Ok(())
    }
}

impl Position {
    #[inline(always)]
    pub fn king_square(&self, c: Color) -> Square {
        self.square(c, KING)
    }
    #[inline(always)]
    pub fn piece_count(&self, c: Color, pt: PieceType) -> i32 {
        self.piece_count[make_piece(c, pt)]
    }
    #[inline(always)]
    pub fn piece_count_all(&self, c: Color) -> i32 {
        self.piece_count[make_piece(c, ALL_PIECES)]
    }
    #[inline(always)]
    pub fn non_pawn_material_c(&self, c: Color) -> Value {
        self.non_pawn_material_color(c)
    }
}
