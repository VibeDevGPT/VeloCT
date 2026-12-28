use crate::endgame::{self, EndgameCode, EndgameScale, EndgameValue};
use crate::position::Position;
use crate::psqt::PIECE_VALUE;
use crate::types::*;

pub const MATERIAL_TABLE_SIZE: usize = 8192;

#[inline(always)]
const fn pair(mg: i32, eg: i32) -> Score {
    make_score(mg, eg)
}

const POLY_SELF: [[Score; PIECE_TYPE_NB]; 6] = [
    [pair(1419, 1455), 0, 0, 0, 0, 0, 0, 0],
    [pair( 101,   28), pair( 37,  39), 0, 0, 0, 0, 0, 0],
    [pair(  57,   64), pair(249, 187), pair(-49, -62), 0, 0, 0, 0, 0],
    [pair(   0,    0), pair(118, 137), pair( 10,  27), pair(  0,   0), 0, 0, 0, 0],
    [pair( -63,  -68), pair( -5,   3), pair(100,  81), pair(132, 118), pair(-246, -244), 0, 0, 0],
    [pair(-210, -211), pair( 37,  14), pair(147, 141), pair(161, 105), pair(-158, -174), pair(-9, -31), 0, 0],
];

const POLY_OPP: [[Score; PIECE_TYPE_NB]; 6] = [
    [0; 8],
    [pair( 33,  30), 0, 0, 0, 0, 0, 0, 0],
    [pair( 46,  18), pair(106,  84), 0, 0, 0, 0, 0, 0],
    [pair( 75,  35), pair( 59,  44), pair( 60,  15), 0, 0, 0, 0, 0],
    [pair( 26,  35), pair(  6,  22), pair( 38,  39), pair(-12,  -2), 0, 0, 0, 0],
    [pair( 97,  93), pair(100, 163), pair(-58, -91), pair(112, 192), pair(276, 225), 0, 0, 0],
];

#[derive(Copy, Clone, Default)]
pub struct Entry {
    key: Key,
    imbalance_score: Score,
    phase: i16,
    base_scale: [u8; COLOR_NB],
    pub eval_fn: Option<EndgameValue>,
    scale_fn: [Option<EndgameScale>; COLOR_NB],
}

impl Entry {
    #[inline(always)]
    pub fn imbalance(&self) -> Score {
        self.imbalance_score
    }

    #[inline(always)]
    pub fn game_phase(&self) -> i32 {
        self.phase as i32
    }

    #[inline(always)]
    pub fn scale_factor(&self, pos: &Position, side: Color) -> i32 {
        if let Some(custom) = self.scale_fn[side] {
            let sf = custom.scale(pos);
            if sf != SCALE_FACTOR_NONE {
                return sf;
            }
        }
        self.base_scale[side] as i32
    }

    fn compute(&mut self, pos: &Position, key: Key) {
        self.key = key;
        self.base_scale = [SCALE_FACTOR_NORMAL as u8; COLOR_NB];
        self.eval_fn = endgame::probe_value(key);
        self.scale_fn = [None; COLOR_NB];

        let npm = [pos.non_pawn_material_c(WHITE), pos.non_pawn_material_c(BLACK)];
        let total_npm = (npm[WHITE] + npm[BLACK]).clamp(ENDGAME_LIMIT, MIDGAME_LIMIT);
        self.phase = (((total_npm - ENDGAME_LIMIT) * PHASE_MIDGAME as i32)
            / (MIDGAME_LIMIT - ENDGAME_LIMIT)) as i16;

        let pawns = [pos.piece_count(WHITE, PAWN), pos.piece_count(BLACK, PAWN)];
        let bishop_mg = PIECE_VALUE[MG][BISHOP];
        let rook_mg = PIECE_VALUE[MG][ROOK];
        let queen_mg = PIECE_VALUE[MG][QUEEN];

        if self.eval_fn.is_none() {
            for side in [WHITE, BLACK] {
                let opp = side ^ 1;
                if npm[opp] == 0 && pawns[opp] == 0 && npm[side] + pawns[side] > 0 {
                    self.eval_fn = Some(EndgameValue::new(EndgameCode::KXK, side));
                    break;
                }
            }
        }

        if let Some(sf) = endgame::probe_scale(key) {
            self.scale_fn[sf.strong_side] = Some(sf);
        } else {
            for side in [WHITE, BLACK] {
                let opp = side ^ 1;
                if npm[side] == bishop_mg && pawns[side] >= 1 && npm[opp] == 0 {
                    self.scale_fn[side] = Some(EndgameScale::new(EndgameCode::KBPsK, side));
                } else if npm[side] == queen_mg && pawns[side] == 0 && npm[opp] == rook_mg && pawns[opp] >= 1 {
                    self.scale_fn[side] = Some(EndgameScale::new(EndgameCode::KQKRPs, side));
                } else if npm[side] == 0 && npm[opp] == 0 {
                    if pawns[side] >= 2 && pawns[opp] == 0 {
                        self.scale_fn[side] = Some(EndgameScale::new(EndgameCode::KPsK, side));
                    } else if pawns[side] == 1 && pawns[opp] == 1 {
                        self.scale_fn[side] = Some(EndgameScale::new(EndgameCode::KPKP, side));
                    }
                }
            }
        }

        for side in [WHITE, BLACK] {
            let opp = side ^ 1;
            if pawns[side] == 0 && npm[side] - npm[opp] <= bishop_mg {
                self.base_scale[side] = if npm[side] < rook_mg {
                    SCALE_FACTOR_DRAW as u8
                } else if npm[opp] <= bishop_mg {
                    4
                } else {
                    14
                };
            }
        }

        let counts = [WHITE, BLACK].map(|c| {
            [
                (pos.piece_count(c, BISHOP) > 1) as i32,
                pawns[c],
                pos.piece_count(c, KNIGHT),
                pos.piece_count(c, BISHOP),
                pos.piece_count(c, ROOK),
                pos.piece_count(c, QUEEN),
                0,
                0,
            ]
        });

        self.imbalance_score =
            side_imbalance(&counts, WHITE).wrapping_sub(side_imbalance(&counts, BLACK));
    }
}

fn side_imbalance(counts: &[[i32; PIECE_TYPE_NB]; COLOR_NB], side: Color) -> Score {
    let opp = side ^ 1;
    let mut mg_sum = 0i32;
    let mut eg_sum = 0i32;

    for pt1 in 0..=QUEEN {
        let n1 = counts[side][pt1];
        if n1 == 0 {
            continue;
        }
        let mut mg = mg_value(POLY_SELF[pt1][pt1]) * n1;
        let mut eg = eg_value(POLY_SELF[pt1][pt1]) * n1;
        for pt2 in 0..pt1 {
            let ours = counts[side][pt2];
            let theirs = counts[opp][pt2];
            mg += mg_value(POLY_SELF[pt1][pt2]) * ours + mg_value(POLY_OPP[pt1][pt2]) * theirs;
            eg += eg_value(POLY_SELF[pt1][pt2]) * ours + eg_value(POLY_OPP[pt1][pt2]) * theirs;
        }
        mg_sum += mg * n1;
        eg_sum += eg * n1;
    }

    make_score(mg_sum / 16, eg_sum / 16)
}

#[inline(always)]
pub fn probe(pos: &Position) -> *mut Entry {
    let key = pos.material_key();
    unsafe {
        let th = &mut *pos.this_thread();
        let slot = th.material_table.get_mut(key);
        if slot.key != key {
            slot.compute(pos, key);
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
            data: vec![Entry::default(); MATERIAL_TABLE_SIZE].into_boxed_slice(),
        }
    }

    #[inline(always)]
    pub fn get_mut(&mut self, key: Key) -> &mut Entry {
        let mask = self.data.len() - 1;
        unsafe { self.data.get_unchecked_mut((key as usize) & mask) }
    }
}
