use crate::bitboard::*;
use crate::types::*;

const MAX_INDEX: usize = 2 * 24 * 64 * 64; // 196608

static mut KPK_BITBASE: [u32; MAX_INDEX / 32] = [0; MAX_INDEX / 32];

#[inline]
fn index(us: Color, bksq: Square, wksq: Square, psq: Square) -> usize {
    (wksq as usize)
        | ((bksq as usize) << 6)
        | ((us as usize) << 12)
        | ((file_of(psq) as usize) << 13)
        | (((RANK_7 - rank_of(psq)) as usize) << 15)
}

const INVALID: u8 = 0;
const UNKNOWN: u8 = 1;
const DRAW: u8 = 2;
const WIN: u8 = 4;

#[derive(Clone, Copy)]
struct KPKPosition {
    us: Color,
    ksq: [Square; COLOR_NB],
    psq: Square,
    result: u8,
}

impl Default for KPKPosition {
    fn default() -> Self {
        Self {
            us: WHITE,
            ksq: [SQ_A1; COLOR_NB],
            psq: SQ_A1,
            result: INVALID,
        }
    }
}

impl KPKPosition {
    fn new(idx: usize) -> Self {
        let mut pos = Self::default();
        pos.ksq[WHITE] = (idx >> 0) & 0x3F;
        pos.ksq[BLACK] = (idx >> 6) & 0x3F;
        pos.us = (idx >> 12) & 0x01;
        pos.psq = make_square((idx >> 13) & 0x3, RANK_7 - ((idx >> 15) & 0x7));

        unsafe {
            if distance(pos.ksq[WHITE], pos.ksq[BLACK]) <= 1
                || pos.ksq[WHITE] == pos.psq
                || pos.ksq[BLACK] == pos.psq
                || (pos.us == WHITE && (PAWN_ATTACKS[WHITE][pos.psq] & square_bb(pos.ksq[BLACK])) != 0)
            {
                pos.result = INVALID;
            } else if pos.us == WHITE
                && rank_of(pos.psq) == RANK_7
                && pos.ksq[pos.us] != (pos.psq as i32 + NORTH) as Square
                && (distance(pos.ksq[pos.us ^ 1], (pos.psq as i32 + NORTH) as Square) > 1
                    || (PSEUDO_ATTACKS[KING][pos.ksq[pos.us]] & square_bb((pos.psq as i32 + NORTH) as Square)) != 0)
            {
                pos.result = WIN;
            } else if pos.us == BLACK
                && ((PSEUDO_ATTACKS[KING][pos.ksq[pos.us]]
                    & !(PSEUDO_ATTACKS[KING][pos.ksq[pos.us ^ 1]] | PAWN_ATTACKS[pos.us ^ 1][pos.psq]))
                    == 0
                    || (PSEUDO_ATTACKS[KING][pos.ksq[pos.us]]
                        & square_bb(pos.psq)
                        & !PSEUDO_ATTACKS[KING][pos.ksq[pos.us ^ 1]])
                        != 0)
            {
                pos.result = DRAW;
            } else {
                pos.result = UNKNOWN;
            }
        }
        pos
    }

    fn classify(&mut self, db: &[KPKPosition]) -> u8 {
        if self.us == WHITE {
            self.classify_color::<true>(db)
        } else {
            self.classify_color::<false>(db)
        }
    }

    fn classify_color<const IS_WHITE: bool>(&mut self, db: &[KPKPosition]) -> u8 {
        let us = if IS_WHITE { WHITE } else { BLACK };
        let them = if IS_WHITE { BLACK } else { WHITE };
        let good = if IS_WHITE { WIN } else { DRAW };
        let bad = if IS_WHITE { DRAW } else { WIN };

        let mut r = INVALID;
        let mut b = unsafe { PSEUDO_ATTACKS[KING][self.ksq[us]] };

        while b != 0 {
            let sq = pop_lsb(&mut b);
            r |= if IS_WHITE {
                db[index(them, self.ksq[them], sq, self.psq)].result
            } else {
                db[index(them, sq, self.ksq[them], self.psq)].result
            };
        }

        if IS_WHITE {
            if rank_of(self.psq) < RANK_7 {
                r |= db[index(them, self.ksq[them], self.ksq[us], (self.psq as i32 + NORTH) as Square)].result;
            }

            if rank_of(self.psq) == RANK_2
                && (self.psq as i32 + NORTH) as Square != self.ksq[us]
                && (self.psq as i32 + NORTH) as Square != self.ksq[them]
            {
                r |= db[index(
                    them,
                    self.ksq[them],
                    self.ksq[us],
                    (self.psq as i32 + NORTH + NORTH) as Square,
                )]
                .result;
            }
        }

        self.result = if (r & good) != 0 {
            good
        } else if (r & UNKNOWN) != 0 {
            UNKNOWN
        } else {
            bad
        };
        self.result
    }
}

pub fn probe(wksq: Square, wpsq: Square, bksq: Square, us: Color) -> bool {
    debug_assert!(file_of(wpsq) <= FILE_D);
    let idx = index(us, bksq, wksq, wpsq);
    unsafe { (KPK_BITBASE[idx / 32] & (1u32 << (idx & 0x1F))) != 0 }
}

pub fn init() {
    let mut db = vec![KPKPosition::default(); MAX_INDEX];

    for idx in 0..MAX_INDEX {
        db[idx] = KPKPosition::new(idx);
    }

    let mut repeat = true;
    while repeat {
        repeat = false;
        for idx in 0..MAX_INDEX {
            if db[idx].result == UNKNOWN {
                let mut pos = db[idx];
                if pos.classify(&db) != UNKNOWN {
                    db[idx] = pos;
                    repeat = true;
                }
            }
        }
    }

    unsafe {
        for idx in 0..MAX_INDEX {
            if db[idx].result == WIN {
                KPK_BITBASE[idx / 32] |= 1u32 << (idx & 0x1F);
            }
        }
    }
}
