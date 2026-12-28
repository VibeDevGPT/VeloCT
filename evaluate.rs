use crate::bitboard::*;
use crate::material;
use crate::pawns;
use crate::position::Position;
use crate::psqt::PIECE_VALUE;
use crate::types::*;

pub const TEMPO: Value = 28;

#[inline(always)]
const fn pair(mg: i32, eg: i32) -> Score {
    make_score(mg, eg)
}

const LAZY_CUT_1: Value = 3622;
const LAZY_CUT_2: Value = 1962;
const SPACE_MIN_NPM: Value = 11551;

const ATTACK_WEIGHT: [i32; PIECE_TYPE_NB] = [0, 0, 76, 46, 45, 14, 0, 0];

const CHECK_DANGER: [[i32; 2]; PIECE_TYPE_NB] = [
    [0, 0],
    [0, 0],
    [805, 1292],
    [650, 984],
    [1071, 1886],
    [730, 1128],
    [0, 0],
    [0, 0],
];

const MOBILITY_TABLE: [[Score; 32]; 4] = [
    [
        pair(-62,-79), pair(-53,-57), pair(-12,-31), pair( -3,-17), pair(  3,  7), pair( 12, 13), pair( 21, 16), pair( 28, 21), pair( 37, 26),
        0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,
    ],
    [
        pair(-47,-59), pair(-20,-25), pair( 14, -8), pair( 29, 12), pair( 39, 21), pair( 53, 40), pair( 53, 56), pair( 60, 58), pair( 62, 65), pair( 69, 72), pair( 78, 78), pair( 83, 87), pair( 91, 88), pair( 96, 98),
        0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,
    ],
    [
        pair(-60,-82), pair(-24,-15), pair(  0, 17), pair(  3, 43), pair(  4, 72), pair( 14,100), pair( 20,102), pair( 30,122), pair( 41,133), pair( 41,139), pair( 41,153), pair( 45,160), pair( 57,165), pair( 58,170), pair( 67,175),
        0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,
    ],
    [
        pair(-29,-49), pair(-16,-29), pair( -8, -8), pair( -8, 17), pair( 18, 39), pair( 25, 54), pair( 23, 59), pair( 37, 73), pair( 41, 76), pair( 54, 95), pair( 65, 95), pair( 68,101), pair( 69,124), pair( 70,128), pair( 70,132), pair( 70,133), pair( 71,136), pair( 72,140), pair( 74,147), pair( 76,149), pair( 90,153), pair(104,169), pair(105,171), pair(106,171), pair(112,178), pair(114,185), pair(114,187), pair(119,221),
        0,0,0,0,
    ],
];

const BISHOP_PAWN_PENALTY: [Score; 4] = [pair(3, 8), pair(3, 9), pair(2, 7), pair(3, 7)];
const KING_GUARD: [Score; 2] = [pair(9, 9), pair(7, 9)];
const OUTPOST_BONUS: [Score; 2] = [pair(54, 34), pair(31, 25)];
const PASSER_RANK: [Score; RANK_NB] = [
    pair(0, 0), pair(2, 38), pair(15, 36), pair(22, 50),
    pair(64, 81), pair(166, 184), pair(284, 269), pair(0, 0),
];
const ROOK_CLOSED_FILE: Score = pair(10, 5);
const ROOK_OPEN_FILE: [Score; 2] = [pair(18, 8), pair(49, 26)];

const MINOR_THREAT: [Score; PIECE_TYPE_NB] = [
    pair(0, 0), pair(6, 37), pair(64, 50), pair(82, 57),
    pair(103, 130), pair(81, 163), pair(0, 0), pair(0, 0),
];
const ROOK_THREAT: [Score; PIECE_TYPE_NB] = [
    pair(0, 0), pair(3, 44), pair(36, 71), pair(44, 59),
    pair(0, 39), pair(60, 39), pair(0, 0), pair(0, 0),
];

const FREE_OUTPOST: Score = pair(0, 10);
const BISHOP_KING_RING: Score = pair(24, 0);
const BISHOP_XRAY: Score = pair(4, 5);
const FLANK_PRESSURE: Score = pair(8, 0);
const HANGING_PIECE: Score = pair(72, 40);
const KNIGHT_QUEEN_FORK: Score = pair(16, 11);
const LONG_DIAG_BISHOP: Score = pair(45, 0);
const MINOR_SHIELDED: Score = pair(18, 3);
const PASSER_EDGE: Score = pair(13, 8);
const EMPTY_FLANK: Score = pair(19, 97);
const OUTPOST_REACHABLE: Score = pair(33, 19);
const RESTRICTED_SQ: Score = pair(6, 7);
const ROOK_KING_RING: Score = pair(16, 0);
const SLIDER_QUEEN_ATK: Score = pair(62, 21);
const KING_THREAT: Score = pair(24, 87);
const PAWN_PUSH_THREAT: Score = pair(48, 39);
const SAFE_PAWN_THREAT: Score = pair(167, 99);
const TRAPPED_ROOK_PEN: Score = pair(55, 13);
const QUEEN_ONLY_DEF: Score = pair(14, 0);
const PINNED_QUEEN_PEN: Score = pair(57, 19);

struct EvalContext<'a> {
    board: &'a Position,
    mat: *mut material::Entry,
    pawns: *mut pawns::Entry,
    mob_mask: [Bitboard; COLOR_NB],
    mob_score: [Score; COLOR_NB],
    attacks: [[Bitboard; PIECE_TYPE_NB]; COLOR_NB],
    double_attacks: [Bitboard; COLOR_NB],
    king_zone: [Bitboard; COLOR_NB],
    attacker_cnt: [i32; COLOR_NB],
    attacker_wt: [i32; COLOR_NB],
    ring_hits: [i32; COLOR_NB],
}

impl<'a> EvalContext<'a> {
    #[inline(always)]
    fn new(board: &'a Position, mat: *mut material::Entry, pawns: *mut pawns::Entry) -> Self {
        Self {
            board,
            mat,
            pawns,
            mob_mask: [0; COLOR_NB],
            mob_score: [0; COLOR_NB],
            attacks: [[0; PIECE_TYPE_NB]; COLOR_NB],
            double_attacks: [0; COLOR_NB],
            king_zone: [0; COLOR_NB],
            attacker_cnt: [0; COLOR_NB],
            attacker_wt: [0; COLOR_NB],
            ring_hits: [0; COLOR_NB],
        }
    }

    fn init_side<const US: Color>(&mut self) {
        let opp = US ^ 1;
        let down = if US == WHITE { SOUTH } else { NORTH };
        let home_ranks = if US == WHITE { RANK_2_BB | RANK_3_BB } else { RANK_7_BB | RANK_6_BB };

        let ksq = self.board.king_square(US);
        let dbl_pawn = pawn_double_attacks_bb_c(US, self.board.pieces_cp(US, PAWN));
        let blocked_or_low = self.board.pieces_cp(US, PAWN) & (shift_bb(down, self.board.pieces()) | home_ranks);

        let pe = unsafe { &*self.pawns };
        self.mob_mask[US] = !(blocked_or_low
            | self.board.pieces_cp(US, KING)
            | self.board.pieces_cp(US, QUEEN)
            | self.board.blockers_for_king(US)
            | pe.pawn_attacks(opp));

        self.attacks[US][KING] = attacks_bb_king(ksq);
        self.attacks[US][PAWN] = pe.pawn_attacks(US);
        self.attacks[US][ALL_PIECES] = self.attacks[US][KING] | self.attacks[US][PAWN];
        self.double_attacks[US] = dbl_pawn | (self.attacks[US][KING] & self.attacks[US][PAWN]);

        let center_sq = make_square(file_of(ksq).clamp(FILE_B, FILE_G), rank_of(ksq).clamp(RANK_2, RANK_7));
        self.king_zone[US] = attacks_bb_king(center_sq) | square_bb(center_sq);
        self.attacker_cnt[opp] = popcount(self.king_zone[US] & pe.pawn_attacks(opp));
        self.ring_hits[opp] = 0;
        self.attacker_wt[opp] = 0;
        self.king_zone[US] &= !dbl_pawn;
    }

    fn eval_piece_type<const US: Color, const PT: PieceType>(&mut self) -> Score {
        let opp = US ^ 1;
        let down = if US == WHITE { SOUTH } else { NORTH };
        let outpost_band = if US == WHITE {
            RANK_4_BB | RANK_5_BB | RANK_6_BB
        } else {
            RANK_5_BB | RANK_4_BB | RANK_3_BB
        };

        let mut bb = self.board.pieces_cp(US, PT);
        let mut total: Score = 0;
        self.attacks[US][PT] = 0;
        let pe = unsafe { &*self.pawns };

        while bb != 0 {
            let sq = pop_lsb(&mut bb);
            let mut atk = match PT {
                BISHOP => attacks_bb_bishop(sq, self.board.pieces() ^ self.board.pieces_pt(QUEEN)),
                ROOK => attacks_bb_rook(
                    sq,
                    self.board.pieces() ^ self.board.pieces_pt(QUEEN) ^ self.board.pieces_cp(US, ROOK),
                ),
                KNIGHT => attacks_bb_knight(sq),
                QUEEN => attacks_bb_queen(sq, self.board.pieces()),
                _ => 0,
            };

            if (self.board.blockers_for_king(US) & square_bb(sq)) != 0 {
                atk &= line_bb(self.board.king_square(US), sq);
            }

            self.double_attacks[US] |= self.attacks[US][ALL_PIECES] & atk;
            self.attacks[US][PT] |= atk;
            self.attacks[US][ALL_PIECES] |= atk;

            if (atk & self.king_zone[opp]) != 0 {
                self.attacker_cnt[US] += 1;
                self.attacker_wt[US] += ATTACK_WEIGHT[PT];
                self.ring_hits[US] += popcount(atk & self.attacks[opp][KING]);
            } else if PT == ROOK && (file_bb_s(sq) & self.king_zone[opp]) != 0 {
                total = total.wrapping_add(ROOK_KING_RING);
            } else if PT == BISHOP
                && (attacks_bb_bishop(sq, self.board.pieces_pt(PAWN)) & self.king_zone[opp]) != 0
            {
                total = total.wrapping_add(BISHOP_KING_RING);
            }

            let mob = popcount(atk & self.mob_mask[US]) as usize;
            self.mob_score[US] = self.mob_score[US].wrapping_add(MOBILITY_TABLE[PT - 2][mob]);

            if PT == BISHOP || PT == KNIGHT {
                let outposts = outpost_band
                    & (self.attacks[US][PAWN] | shift_bb(down, self.board.pieces_pt(PAWN)))
                    & !pe.pawn_attacks_span(opp);
                let enemy_pieces = self.board.pieces_c(opp) & !self.board.pieces_pt(PAWN);
                let sq_mask = square_bb(sq);

                if PT == KNIGHT
                    && (outposts & sq_mask & !CENTER_FILES) != 0
                    && (atk & enemy_pieces) == 0
                    && !more_than_one(enemy_pieces & if (sq_mask & QUEEN_SIDE) != 0 { QUEEN_SIDE } else { KING_SIDE })
                {
                    let flank = if (sq_mask & QUEEN_SIDE) != 0 { QUEEN_SIDE } else { KING_SIDE };
                    total = total.wrapping_add(FREE_OUTPOST.wrapping_mul(popcount(self.board.pieces_pt(PAWN) & flank)));
                } else if (outposts & sq_mask) != 0 {
                    total = total.wrapping_add(OUTPOST_BONUS[(PT == BISHOP) as usize]);
                } else if PT == KNIGHT && (outposts & atk & !self.board.pieces_c(US)) != 0 {
                    total = total.wrapping_add(OUTPOST_REACHABLE);
                }

                if (shift_bb(down, self.board.pieces_pt(PAWN)) & sq_mask) != 0 {
                    total = total.wrapping_add(MINOR_SHIELDED);
                }

                total = total.wrapping_sub(
                    KING_GUARD[(PT == BISHOP) as usize].wrapping_mul(distance_sq(self.board.king_square(US), sq)),
                );

                if PT == BISHOP {
                    let blocked = self.board.pieces_cp(US, PAWN) & shift_bb(down, self.board.pieces());
                    let factor = ((self.attacks[US][PAWN] & sq_mask) == 0) as i32
                        + popcount(blocked & CENTER_FILES);
                    total = total.wrapping_sub(
                        BISHOP_PAWN_PENALTY[edge_distance(file_of(sq))]
                            .wrapping_mul(self.board.pawns_on_same_color_squares(US, sq) * factor),
                    );
                    total = total.wrapping_sub(
                        BISHOP_XRAY.wrapping_mul(popcount(attacks_bb_bishop(sq, 0) & self.board.pieces_cp(opp, PAWN))),
                    );
                    if more_than_one(attacks_bb_bishop(sq, self.board.pieces_pt(PAWN)) & CENTER) {
                        total = total.wrapping_add(LONG_DIAG_BISHOP);
                    }
                }
            }

            if PT == ROOK {
                if self.board.is_on_semiopen_file(US, sq) {
                    total = total.wrapping_add(ROOK_OPEN_FILE[self.board.is_on_semiopen_file(opp, sq) as usize]);
                } else {
                    if (self.board.pieces_cp(US, PAWN) & shift_bb(down, self.board.pieces()) & file_bb_s(sq)) != 0 {
                        total = total.wrapping_sub(ROOK_CLOSED_FILE);
                    }
                    if mob <= 3 {
                        let kf = file_of(self.board.king_square(US));
                        if (kf < FILE_E) == (file_of(sq) < kf) {
                            total = total.wrapping_sub(
                                TRAPPED_ROOK_PEN.wrapping_mul(1 + (self.board.castling_rights(US) == 0) as i32),
                            );
                        }
                    }
                }
            }

            if PT == QUEEN {
                let mut pinners = 0;
                if self.board.slider_blockers(
                    self.board.pieces_cp(opp, ROOK) | self.board.pieces_cp(opp, BISHOP),
                    sq,
                    &mut pinners,
                ) != 0
                {
                    total = total.wrapping_sub(PINNED_QUEEN_PEN);
                }
            }
        }
        total
    }

    fn eval_king<const US: Color>(&self) -> Score {
        let opp = US ^ 1;
        let home_camp = if US == WHITE {
            !0u64 ^ RANK_6_BB ^ RANK_7_BB ^ RANK_8_BB
        } else {
            !0u64 ^ RANK_1_BB ^ RANK_2_BB ^ RANK_3_BB
        };
        let ksq = self.board.king_square(US);
        let mut score = unsafe { (*self.pawns).king_safety::<US>(self.board) };

        let weak = self.attacks[opp][ALL_PIECES]
            & !self.double_attacks[US]
            & (!self.attacks[US][ALL_PIECES] | self.attacks[US][KING] | self.attacks[US][QUEEN]);

        let safe = !self.board.pieces_c(opp)
            & (!self.attacks[US][ALL_PIECES] | (weak & self.double_attacks[opp]));

        let occ_no_q = self.board.pieces() ^ self.board.pieces_cp(US, QUEEN);
        let rook_rays = attacks_bb_rook(ksq, occ_no_q);
        let bish_rays = attacks_bb_bishop(ksq, occ_no_q);

        let mut unsafe_chk = 0u64;
        let mut danger = 0i32;

        let r_chk = rook_rays & self.attacks[opp][ROOK] & safe;
        if r_chk != 0 {
            danger += CHECK_DANGER[ROOK][more_than_one(r_chk) as usize];
        } else {
            unsafe_chk |= rook_rays & self.attacks[opp][ROOK];
        }

        let q_chk = (rook_rays | bish_rays)
            & self.attacks[opp][QUEEN]
            & safe
            & !(self.attacks[US][QUEEN] | r_chk);
        if q_chk != 0 {
            danger += CHECK_DANGER[QUEEN][more_than_one(q_chk) as usize];
        }

        let b_chk = bish_rays & self.attacks[opp][BISHOP] & safe & !q_chk;
        if b_chk != 0 {
            danger += CHECK_DANGER[BISHOP][more_than_one(b_chk) as usize];
        } else {
            unsafe_chk |= bish_rays & self.attacks[opp][BISHOP];
        }

        let n_chk = attacks_bb_knight(ksq) & self.attacks[opp][KNIGHT];
        if (n_chk & safe) != 0 {
            danger += CHECK_DANGER[KNIGHT][more_than_one(n_chk & safe) as usize];
        } else {
            unsafe_chk |= n_chk;
        }

        let flank_mask = KING_FLANK[file_of(ksq)] & home_camp;
        let f_atk = self.attacks[opp][ALL_PIECES] & flank_mask;
        let f_atk2 = f_atk & self.double_attacks[opp];
        let f_def = self.attacks[US][ALL_PIECES] & flank_mask;

        let flank_attack = popcount(f_atk) + popcount(f_atk2);
        let flank_defense = popcount(f_def);

        danger += self.attacker_cnt[opp] * self.attacker_wt[opp]
            + 183 * popcount(self.king_zone[US] & weak)
            + 148 * popcount(unsafe_chk)
            + 98 * popcount(self.board.blockers_for_king(US))
            + 69 * self.ring_hits[opp]
            + 3 * flank_attack * flank_attack / 8
            + mg_value(self.mob_score[opp].wrapping_sub(self.mob_score[US]))
            - 873 * (self.board.piece_count(opp, QUEEN) == 0) as i32
            - 100 * ((self.attacks[US][KNIGHT] & self.attacks[US][KING]) != 0) as i32
            - 6 * mg_value(score) / 8
            - 4 * flank_defense
            + 37;

        if danger > 100 {
            score = score.wrapping_sub(pair(danger * danger / 4096, danger / 16));
        }

        if (self.board.pieces_pt(PAWN) & KING_FLANK[file_of(ksq)]) == 0 {
            score = score.wrapping_sub(EMPTY_FLANK);
        }

        score.wrapping_sub(FLANK_PRESSURE.wrapping_mul(flank_attack))
    }

    fn eval_threats<const US: Color>(&self) -> Score {
        let opp = US ^ 1;
        let up = if US == WHITE { NORTH } else { SOUTH };
        let rank3 = if US == WHITE { RANK_3_BB } else { RANK_6_BB };

        let opp_non_pawns = self.board.pieces_c(opp) & !self.board.pieces_pt(PAWN);
        let strongly_def = self.attacks[opp][PAWN] | (self.double_attacks[opp] & !self.double_attacks[US]);
        let defended = opp_non_pawns & strongly_def;
        let weak = self.board.pieces_c(opp) & !strongly_def & self.attacks[US][ALL_PIECES];
        let mut score: Score = 0;

        if (defended | weak) != 0 {
            let mut b = (defended | weak) & (self.attacks[US][KNIGHT] | self.attacks[US][BISHOP]);
            while b != 0 {
                score = score.wrapping_add(MINOR_THREAT[type_of(self.board.piece_on(pop_lsb(&mut b)))]);
            }

            let mut b = weak & self.attacks[US][ROOK];
            while b != 0 {
                score = score.wrapping_add(ROOK_THREAT[type_of(self.board.piece_on(pop_lsb(&mut b)))]);
            }

            if (weak & self.attacks[US][KING]) != 0 {
                score = score.wrapping_add(KING_THREAT);
            }

            let hanging = !self.attacks[opp][ALL_PIECES] | (opp_non_pawns & self.double_attacks[US]);
            score = score.wrapping_add(HANGING_PIECE.wrapping_mul(popcount(weak & hanging)));
            score = score.wrapping_add(QUEEN_ONLY_DEF.wrapping_mul(popcount(weak & self.attacks[opp][QUEEN])));
        }

        let restricted = self.attacks[opp][ALL_PIECES] & !strongly_def & self.attacks[US][ALL_PIECES];
        score = score.wrapping_add(RESTRICTED_SQ.wrapping_mul(popcount(restricted)));

        let safe = !self.attacks[opp][ALL_PIECES] | self.attacks[US][ALL_PIECES];
        let pawn_threats = pawn_attacks_bb_c(US, self.board.pieces_cp(US, PAWN) & safe) & opp_non_pawns;
        score = score.wrapping_add(SAFE_PAWN_THREAT.wrapping_mul(popcount(pawn_threats)));

        let mut pushes = shift_bb(up, self.board.pieces_cp(US, PAWN)) & !self.board.pieces();
        pushes |= shift_bb(up, pushes & rank3) & !self.board.pieces();
        pushes &= !self.attacks[opp][PAWN] & safe;
        score = score.wrapping_add(
            PAWN_PUSH_THREAT.wrapping_mul(popcount(pawn_attacks_bb_c(US, pushes) & opp_non_pawns)),
        );

        if self.board.piece_count(opp, QUEEN) == 1 {
            let single_q = (self.board.piece_count(WHITE, QUEEN) + self.board.piece_count(BLACK, QUEEN) == 1) as i32;
            let qsq = lsb(self.board.pieces_cp(opp, QUEEN));
            let safe_sq = self.mob_mask[US] & !self.board.pieces_cp(US, PAWN) & !strongly_def;

            let n_forks = self.attacks[US][KNIGHT] & attacks_bb_knight(qsq);
            score = score.wrapping_add(KNIGHT_QUEEN_FORK.wrapping_mul(popcount(n_forks & safe_sq) * (1 + single_q)));

            let s_atks = (self.attacks[US][BISHOP] & attacks_bb_bishop(qsq, self.board.pieces()))
                | (self.attacks[US][ROOK] & attacks_bb_rook(qsq, self.board.pieces()));
            score = score.wrapping_add(
                SLIDER_QUEEN_ATK.wrapping_mul(popcount(s_atks & safe_sq & self.double_attacks[US]) * (1 + single_q)),
            );
        }

        score
    }

    fn eval_passers<const US: Color>(&self) -> Score {
        let opp = US ^ 1;
        let up = if US == WHITE { NORTH } else { SOUTH };
        let down = -up;

        let mut passers = unsafe { (*self.pawns).passed_pawns(US) };
        let blocked = passers & shift_bb(down, self.board.pieces_cp(opp, PAWN));
        if blocked != 0 {
            let helpers = shift_bb(up, self.board.pieces_cp(US, PAWN))
                & !self.board.pieces_c(opp)
                & (!self.double_attacks[opp] | self.attacks[US][ALL_PIECES]);
            passers &= !blocked | shift_bb(WEST, helpers) | shift_bb(EAST, helpers);
        }

        let mut score: Score = 0;
        while passers != 0 {
            let sq = pop_lsb(&mut passers);
            let r = relative_rank_sq(US, sq);
            let mut bonus = PASSER_RANK[r];

            if r > RANK_3 {
                let w = 5 * r as i32 - 13;
                let stop_sq = (sq as i32 + up) as Square;
                let dist_opp = distance_sq(self.board.king_square(opp), stop_sq).min(5);
                let dist_us = distance_sq(self.board.king_square(US), stop_sq).min(5);
                bonus = bonus.wrapping_add(pair(0, (dist_opp * 19 / 4 - dist_us * 2) * w));

                if r != RANK_7 {
                    let dist_next = distance_sq(self.board.king_square(US), (stop_sq as i32 + up) as Square).min(5);
                    bonus = bonus.wrapping_sub(pair(0, dist_next * w));
                }

                if self.board.empty(stop_sq) {
                    let path = forward_file_bb(US, sq);
                    let mut danger_sq = passed_pawn_span(US, sq);
                    let rear_majors = forward_file_bb(opp, sq)
                        & (self.board.pieces_pt(ROOK) | self.board.pieces_pt(QUEEN));
                    if (self.board.pieces_c(opp) & rear_majors) == 0 {
                        danger_sq &= self.attacks[opp][ALL_PIECES] | self.board.pieces_c(opp);
                    }
                    let mut k = if danger_sq == 0 {
                        36
                    } else if (danger_sq & !self.attacks[US][PAWN]) == 0 {
                        30
                    } else if (danger_sq & path) == 0 {
                        17
                    } else if (danger_sq & square_bb(stop_sq)) == 0 {
                        7
                    } else {
                        0
                    };
                    if (self.board.pieces_c(US) & rear_majors) != 0
                        || (self.attacks[US][ALL_PIECES] & square_bb(stop_sq)) != 0
                    {
                        k += 5;
                    }
                    bonus = bonus.wrapping_add(pair(k * w, k * w));
                }
            }

            score = score.wrapping_add(bonus.wrapping_sub(PASSER_EDGE.wrapping_mul(edge_distance(file_of(sq)) as i32)));
        }

        score
    }

    fn eval_space<const US: Color>(&self) -> Score {
        if self.board.non_pawn_material() < SPACE_MIN_NPM {
            return 0;
        }
        let opp = US ^ 1;
        let down = if US == WHITE { SOUTH } else { NORTH };
        let zone = if US == WHITE {
            CENTER_FILES & (RANK_2_BB | RANK_3_BB | RANK_4_BB)
        } else {
            CENTER_FILES & (RANK_7_BB | RANK_6_BB | RANK_5_BB)
        };

        let safe = zone & !self.board.pieces_cp(US, PAWN) & !self.attacks[opp][PAWN];
        let mut behind = self.board.pieces_cp(US, PAWN);
        behind |= shift_bb(down, behind);
        behind |= shift_bb(down + down, behind);

        let bonus = popcount(safe) + popcount(behind & safe & !self.attacks[opp][ALL_PIECES]);
        let pe = unsafe { &*self.pawns };
        let weight = self.board.piece_count_all(US) - 3 + pe.blocked_count().min(9);
        pair(bonus * weight * weight / 16, 0)
    }

    fn blend_and_scale(&self, score: Score) -> Value {
        let pe = unsafe { &*self.pawns };
        let me = unsafe { &*self.mat };

        let wk = self.board.king_square(WHITE);
        let bk = self.board.king_square(BLACK);
        let outflanking = (file_of(wk) as i32 - file_of(bk) as i32).abs()
            - (rank_of(wk) as i32 - rank_of(bk) as i32).abs();

        let both_flanks = (self.board.pieces_pt(PAWN) & QUEEN_SIDE) != 0
            && (self.board.pieces_pt(PAWN) & KING_SIDE) != 0;
        let unwinnable = outflanking < 0 && !both_flanks;
        let infiltration = rank_of(wk) > RANK_4 || rank_of(bk) < RANK_5;

        let complexity = 9 * pe.passed_count()
            + 12 * (self.board.piece_count(WHITE, PAWN) + self.board.piece_count(BLACK, PAWN))
            + 9 * outflanking
            + 21 * both_flanks as i32
            + 24 * infiltration as i32
            + 51 * (self.board.non_pawn_material() == 0) as i32
            - 43 * unwinnable as i32
            - 110;

        let mut mg = mg_value(score);
        let mut eg = eg_value(score);

        let adj_mg = ((mg > 0) as i32 - (mg < 0) as i32) * (complexity + 50).clamp(-mg.abs(), 0);
        let adj_eg = ((eg > 0) as i32 - (eg < 0) as i32) * complexity.max(-eg.abs());
        mg += adj_mg;
        eg += adj_eg;

        let strong = if eg > 0 { WHITE } else { BLACK };
        let weak = strong ^ 1;
        let mut sf = me.scale_factor(self.board, strong);

        if sf == SCALE_FACTOR_NORMAL {
            let b_val = PIECE_VALUE[MG][BISHOP];
            let r_val = PIECE_VALUE[MG][ROOK];
            if self.board.opposite_bishops() {
                if self.board.non_pawn_material_c(WHITE) == b_val
                    && self.board.non_pawn_material_c(BLACK) == b_val
                {
                    sf = 18 + 4 * popcount(pe.passed_pawns(strong));
                } else {
                    sf = 22 + 3 * self.board.piece_count_all(strong);
                }
            } else if self.board.non_pawn_material_c(WHITE) == r_val
                && self.board.non_pawn_material_c(BLACK) == r_val
                && self.board.piece_count(strong, PAWN) - self.board.piece_count(weak, PAWN) <= 1
                && ((KING_SIDE & self.board.pieces_cp(strong, PAWN)) != 0)
                    != ((QUEEN_SIDE & self.board.pieces_cp(strong, PAWN)) != 0)
                && (attacks_bb_king(self.board.king_square(weak)) & self.board.pieces_cp(weak, PAWN)) != 0
            {
                sf = 36;
            } else if self.board.piece_count(WHITE, QUEEN) + self.board.piece_count(BLACK, QUEEN) == 1 {
                let opp_side = if self.board.piece_count(WHITE, QUEEN) == 1 { BLACK } else { WHITE };
                let minors = self.board.piece_count(opp_side, BISHOP) + self.board.piece_count(opp_side, KNIGHT);
                sf = 37 + 3 * minors;
            } else {
                sf = sf.min(36 + 7 * self.board.piece_count(strong, PAWN));
            }
            sf -= 4 * (!both_flanks) as i32;
        }

        let phase = me.game_phase();
        let blended = mg * phase + eg * (PHASE_MIDGAME as i32 - phase) * sf / SCALE_FACTOR_NORMAL;
        blended / PHASE_MIDGAME as i32
    }

    fn compute(&mut self) -> Value {
        let me = unsafe { &*self.mat };
        let pe = unsafe { &*self.pawns };

        let mut score = self
            .board
            .psq_score()
            .wrapping_add(me.imbalance())
            .wrapping_add(pe.pawn_score(WHITE).wrapping_sub(pe.pawn_score(BLACK)));

        let npm_margin = self.board.non_pawn_material() / 32;
        let can_skip = |sc: Score, limit: Value| (mg_value(sc) + eg_value(sc)).abs() > limit + npm_margin;

        if !can_skip(score, LAZY_CUT_1) {
            self.init_side::<WHITE>();
            self.init_side::<BLACK>();

            score = score
                .wrapping_add(self.eval_piece_type::<WHITE, KNIGHT>().wrapping_sub(self.eval_piece_type::<BLACK, KNIGHT>()))
                .wrapping_add(self.eval_piece_type::<WHITE, BISHOP>().wrapping_sub(self.eval_piece_type::<BLACK, BISHOP>()))
                .wrapping_add(self.eval_piece_type::<WHITE, ROOK>().wrapping_sub(self.eval_piece_type::<BLACK, ROOK>()))
                .wrapping_add(self.eval_piece_type::<WHITE, QUEEN>().wrapping_sub(self.eval_piece_type::<BLACK, QUEEN>()));

            score = score.wrapping_add(self.mob_score[WHITE].wrapping_sub(self.mob_score[BLACK]));
            score = score
                .wrapping_add(self.eval_king::<WHITE>().wrapping_sub(self.eval_king::<BLACK>()))
                .wrapping_add(self.eval_passers::<WHITE>().wrapping_sub(self.eval_passers::<BLACK>()));

            if !can_skip(score, LAZY_CUT_2) {
                score = score
                    .wrapping_add(self.eval_threats::<WHITE>().wrapping_sub(self.eval_threats::<BLACK>()))
                    .wrapping_add(self.eval_space::<WHITE>().wrapping_sub(self.eval_space::<BLACK>()));
            }
        }

        let v = (self.blend_and_scale(score) / 16) * 16;
        (if self.board.side_to_move() == WHITE { v } else { -v }) + TEMPO
    }
}

#[inline(always)]
pub fn evaluate(pos: &Position) -> Value {
    let mat = material::probe(pos);
    if let Some(ev_fn) = unsafe { (*mat).eval_fn } {
        return ev_fn.eval(pos);
    }
    let pawns = pawns::probe(pos);
    let mut ctx = EvalContext::new(pos, mat, pawns);
    let mut v = ctx.compute();
    v = v * (200 - pos.rule50_count()) / 214;
    v.clamp(VALUE_TB_LOSS_IN_MAX_PLY + 1, VALUE_TB_WIN_IN_MAX_PLY - 1)
}

pub fn trace(pos: &Position) -> String {
    let v = evaluate(pos);
    format!("Final evaluation: {:.2} (side to move)", v as f64 / 208.0)
}
