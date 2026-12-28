use crate::misc::PRNG;
use crate::types::*;

pub const ALL_SQUARES: Bitboard = !0u64;
pub const DARK_SQUARES: Bitboard = 0xAA55AA55AA55AA55u64;

pub const FILE_A_BB: Bitboard = 0x0101010101010101u64;
pub const FILE_B_BB: Bitboard = FILE_A_BB << 1;
pub const FILE_C_BB: Bitboard = FILE_A_BB << 2;
pub const FILE_D_BB: Bitboard = FILE_A_BB << 3;
pub const FILE_E_BB: Bitboard = FILE_A_BB << 4;
pub const FILE_F_BB: Bitboard = FILE_A_BB << 5;
pub const FILE_G_BB: Bitboard = FILE_A_BB << 6;
pub const FILE_H_BB: Bitboard = FILE_A_BB << 7;

pub const RANK_1_BB: Bitboard = 0xFF;
pub const RANK_2_BB: Bitboard = RANK_1_BB << (8 * 1);
pub const RANK_3_BB: Bitboard = RANK_1_BB << (8 * 2);
pub const RANK_4_BB: Bitboard = RANK_1_BB << (8 * 3);
pub const RANK_5_BB: Bitboard = RANK_1_BB << (8 * 4);
pub const RANK_6_BB: Bitboard = RANK_1_BB << (8 * 5);
pub const RANK_7_BB: Bitboard = RANK_1_BB << (8 * 6);
pub const RANK_8_BB: Bitboard = RANK_1_BB << (8 * 7);

pub const QUEEN_SIDE: Bitboard = FILE_A_BB | FILE_B_BB | FILE_C_BB | FILE_D_BB;
pub const CENTER_FILES: Bitboard = FILE_C_BB | FILE_D_BB | FILE_E_BB | FILE_F_BB;
pub const KING_SIDE: Bitboard = FILE_E_BB | FILE_F_BB | FILE_G_BB | FILE_H_BB;
pub const CENTER: Bitboard = (FILE_D_BB | FILE_E_BB) & (RANK_4_BB | RANK_5_BB);

pub const KING_FLANK: [Bitboard; FILE_NB] = [
    QUEEN_SIDE ^ FILE_D_BB,
    QUEEN_SIDE,
    QUEEN_SIDE,
    CENTER_FILES,
    CENTER_FILES,
    KING_SIDE,
    KING_SIDE,
    KING_SIDE ^ FILE_E_BB,
];

pub static mut POP_CNT16: [u8; 1 << 16] = [0; 1 << 16];
pub static mut SQUARE_DISTANCE: [[u8; SQUARE_NB]; SQUARE_NB] = [[0; SQUARE_NB]; SQUARE_NB];

pub static mut SQUARE_BB: [Bitboard; SQUARE_NB] = [0; SQUARE_NB];
pub static mut LINE_BB: [[Bitboard; SQUARE_NB]; SQUARE_NB] = [[0; SQUARE_NB]; SQUARE_NB];
pub static mut PSEUDO_ATTACKS: [[Bitboard; SQUARE_NB]; PIECE_TYPE_NB] = [[0; SQUARE_NB]; PIECE_TYPE_NB];
pub static mut PAWN_ATTACKS: [[Bitboard; SQUARE_NB]; COLOR_NB] = [[0; SQUARE_NB]; COLOR_NB];

#[derive(Clone, Copy)]
pub struct Magic {
    pub mask: Bitboard,
    pub magic: Bitboard,
    pub attacks_offset: usize,
    pub shift: u32,
}

impl Magic {
    pub const fn zero() -> Self {
        Self {
            mask: 0,
            magic: 0,
            attacks_offset: 0,
            shift: 0,
        }
    }

    #[inline(always)]
    pub fn index(&self, occupied: Bitboard) -> usize {
        if IS_64BIT {
            (((occupied & self.mask).wrapping_mul(self.magic)) >> self.shift) as usize
        } else {
            let lo = (occupied as u32) & (self.mask as u32);
            let hi = ((occupied >> 32) as u32) & ((self.mask >> 32) as u32);
            ((lo.wrapping_mul(self.magic as u32) ^ hi.wrapping_mul((self.magic >> 32) as u32)) >> self.shift) as usize
        }
    }
}

pub static mut ROOK_MAGICS: [Magic; SQUARE_NB] = [Magic::zero(); SQUARE_NB];
pub static mut BISHOP_MAGICS: [Magic; SQUARE_NB] = [Magic::zero(); SQUARE_NB];

static mut ROOK_TABLE: [Bitboard; 0x19000] = [0; 0x19000];
static mut BISHOP_TABLE: [Bitboard; 0x1480] = [0; 0x1480];

#[inline(always)]
pub fn square_bb(s: Square) -> Bitboard {
    debug_assert!(s <= SQ_H8);
    unsafe { *SQUARE_BB.get_unchecked(s) }
}

#[inline(always)]
pub const fn more_than_one(b: Bitboard) -> bool {
    (b & b.wrapping_sub(1)) != 0
}

#[inline(always)]
pub fn opposite_colors(s1: Square, s2: Square) -> bool {
    ((DARK_SQUARES & square_bb(s1)) != 0) != ((DARK_SQUARES & square_bb(s2)) != 0)
}

#[inline(always)]
pub const fn rank_bb_rank(r: Rank) -> Bitboard {
    RANK_1_BB << (8 * r)
}

#[inline(always)]
pub const fn rank_bb(s: Square) -> Bitboard {
    rank_bb_rank(rank_of(s))
}

#[inline(always)]
pub const fn file_bb_file(f: File) -> Bitboard {
    FILE_A_BB << f
}

#[inline(always)]
pub const fn file_bb(s: Square) -> Bitboard {
    file_bb_file(file_of(s))
}

#[inline(always)]
pub const fn shift(d: Direction, b: Bitboard) -> Bitboard {
    match d {
        NORTH => b << 8,
        SOUTH => b >> 8,
        NORTH_NORTH => b << 16,
        SOUTH_SOUTH => b >> 16,
        EAST => (b & !FILE_H_BB) << 1,
        WEST => (b & !FILE_A_BB) >> 1,
        NORTH_EAST => (b & !FILE_H_BB) << 9,
        NORTH_WEST => (b & !FILE_A_BB) << 7,
        SOUTH_EAST => (b & !FILE_H_BB) >> 7,
        SOUTH_WEST => (b & !FILE_A_BB) >> 9,
        _ => 0,
    }
}

#[inline(always)]
pub const fn pawn_attacks_bb(c: Color, b: Bitboard) -> Bitboard {
    if c == WHITE {
        shift(NORTH_WEST, b) | shift(NORTH_EAST, b)
    } else {
        shift(SOUTH_WEST, b) | shift(SOUTH_EAST, b)
    }
}

#[inline(always)]
pub const fn pawn_double_attacks_bb(c: Color, b: Bitboard) -> Bitboard {
    if c == WHITE {
        shift(NORTH_WEST, b) & shift(NORTH_EAST, b)
    } else {
        shift(SOUTH_WEST, b) & shift(SOUTH_EAST, b)
    }
}

#[inline(always)]
pub const fn adjacent_files_bb(s: Square) -> Bitboard {
    shift(EAST, file_bb(s)) | shift(WEST, file_bb(s))
}

#[inline(always)]
pub fn between_bb(s1: Square, s2: Square) -> Bitboard {
    let shift1 = s1 + if s1 < s2 { 1 } else { 0 };
    let shift2 = s2 + if !(s1 < s2) { 1 } else { 0 };
    let b1 = if shift1 >= 64 { 0 } else { ALL_SQUARES << shift1 };
    let b2 = if shift2 >= 64 { 0 } else { ALL_SQUARES << shift2 };
    unsafe { *LINE_BB.get_unchecked(s1).get_unchecked(s2) & (b1 ^ b2) }
}

#[inline(always)]
pub const fn forward_ranks_bb(c: Color, s: Square) -> Bitboard {
    if c == WHITE {
        !RANK_1_BB << (8 * (rank_of(s) - RANK_1))
    } else {
        !RANK_8_BB >> (8 * (RANK_8 - rank_of(s)))
    }
}

#[inline(always)]
pub const fn forward_file_bb(c: Color, s: Square) -> Bitboard {
    forward_ranks_bb(c, s) & file_bb(s)
}

#[inline(always)]
pub const fn pawn_attack_span(c: Color, s: Square) -> Bitboard {
    forward_ranks_bb(c, s) & adjacent_files_bb(s)
}

#[inline(always)]
pub const fn passed_pawn_span(c: Color, s: Square) -> Bitboard {
    forward_ranks_bb(c, s) & (adjacent_files_bb(s) | file_bb(s))
}

#[inline(always)]
pub fn aligned(s1: Square, s2: Square, s3: Square) -> bool {
    unsafe { (*LINE_BB.get_unchecked(s1).get_unchecked(s2) & square_bb(s3)) != 0 }
}

#[inline(always)]
pub fn distance_file(x: Square, y: Square) -> i32 {
    (file_of(x) as i32 - file_of(y) as i32).abs()
}

#[inline(always)]
pub fn distance_rank(x: Square, y: Square) -> i32 {
    (rank_of(x) as i32 - rank_of(y) as i32).abs()
}

#[inline(always)]
pub fn distance(x: Square, y: Square) -> i32 {
    unsafe { *SQUARE_DISTANCE.get_unchecked(x).get_unchecked(y) as i32 }
}

#[inline(always)]
pub fn clamp<T: Ord>(v: T, lo: T, hi: T) -> T {
    if v < lo {
        lo
    } else if v > hi {
        hi
    } else {
        v
    }
}

#[inline(always)]
pub fn attacks_bb_rook(s: Square, occupied: Bitboard) -> Bitboard {
    unsafe {
        let m = ROOK_MAGICS.get_unchecked(s);
        *ROOK_TABLE.get_unchecked(m.attacks_offset + m.index(occupied))
    }
}

#[inline(always)]
pub fn attacks_bb_bishop(s: Square, occupied: Bitboard) -> Bitboard {
    unsafe {
        let m = BISHOP_MAGICS.get_unchecked(s);
        *BISHOP_TABLE.get_unchecked(m.attacks_offset + m.index(occupied))
    }
}

#[inline(always)]
pub fn attacks_bb(pt: PieceType, s: Square, occupied: Bitboard) -> Bitboard {
    debug_assert!(pt != PAWN);
    match pt {
        BISHOP => attacks_bb_bishop(s, occupied),
        ROOK => attacks_bb_rook(s, occupied),
        QUEEN => attacks_bb_bishop(s, occupied) | attacks_bb_rook(s, occupied),
        _ => unsafe { PSEUDO_ATTACKS[pt][s] },
    }
}

#[inline(always)]
pub fn popcount(b: Bitboard) -> i32 {
    b.count_ones() as i32
}

#[inline(always)]
pub fn lsb(b: Bitboard) -> Square {
    debug_assert!(b != 0);
    b.trailing_zeros() as Square
}

#[inline(always)]
pub fn msb(b: Bitboard) -> Square {
    debug_assert!(b != 0);
    (63 ^ b.leading_zeros()) as Square
}

#[inline(always)]
pub fn pop_lsb(b: &mut Bitboard) -> Square {
    let s = lsb(*b);
    *b &= *b - 1;
    s
}

#[inline(always)]
pub fn frontmost_sq(c: Color, b: Bitboard) -> Square {
    if c == WHITE {
        msb(b)
    } else {
        lsb(b)
    }
}

pub fn pretty(b: Bitboard) -> String {
    let mut s = String::from("+---+---+---+---+---+---+---+---+\n");
    for r in (RANK_1..=RANK_8).rev() {
        for f in FILE_A..=FILE_H {
            if (b & square_bb(make_square(f, r))) != 0 {
                s.push_str("| X ");
            } else {
                s.push_str("|   ");
            }
        }
        s.push_str("|\n+---+---+---+---+---+---+---+---+\n");
    }
    s
}

pub fn init() {
    unsafe {
        for i in 0..(1usize << 16) {
            POP_CNT16[i] = (i as u16).count_ones() as u8;
        }

        for s in SQ_A1..=SQ_H8 {
            SQUARE_BB[s] = 1u64 << s;
        }

        for s1 in SQ_A1..=SQ_H8 {
            for s2 in SQ_A1..=SQ_H8 {
                SQUARE_DISTANCE[s1][s2] = distance_file(s1, s2).max(distance_rank(s1, s2)) as u8;
            }
        }

        for s in SQ_A1..=SQ_H8 {
            PAWN_ATTACKS[WHITE][s] = pawn_attacks_bb(WHITE, square_bb(s));
            PAWN_ATTACKS[BLACK][s] = pawn_attacks_bb(BLACK, square_bb(s));
        }

        let landing_square_bb = |s: Square, step: i32| -> Bitboard {
            let to = s as i32 + step;
            if to >= SQ_A1 as i32 && to <= SQ_H8 as i32 && distance(s, to as Square) <= 2 {
                square_bb(to as Square)
            } else {
                0
            }
        };

        for s in SQ_A1..=SQ_H8 {
            for &step in &[-9, -8, -7, -1, 1, 7, 8, 9] {
                PSEUDO_ATTACKS[KING][s] |= landing_square_bb(s, step);
            }
            for &step in &[-17, -15, -10, -6, 6, 10, 15, 17] {
                PSEUDO_ATTACKS[KNIGHT][s] |= landing_square_bb(s, step);
            }
        }

        let rook_directions = [NORTH, EAST, SOUTH, WEST];
        let bishop_directions = [NORTH_EAST, SOUTH_EAST, SOUTH_WEST, NORTH_WEST];

        init_magics(&mut ROOK_TABLE, &mut ROOK_MAGICS, &rook_directions);
        init_magics(&mut BISHOP_TABLE, &mut BISHOP_MAGICS, &bishop_directions);

        for s1 in SQ_A1..=SQ_H8 {
            PSEUDO_ATTACKS[BISHOP][s1] = attacks_bb_bishop(s1, 0);
            PSEUDO_ATTACKS[ROOK][s1] = attacks_bb_rook(s1, 0);
            PSEUDO_ATTACKS[QUEEN][s1] = PSEUDO_ATTACKS[BISHOP][s1] | PSEUDO_ATTACKS[ROOK][s1];

            for &pt in &[BISHOP, ROOK] {
                for s2 in SQ_A1..=SQ_H8 {
                    if (PSEUDO_ATTACKS[pt][s1] & square_bb(s2)) != 0 {
                        LINE_BB[s1][s2] =
                            (attacks_bb(pt, s1, 0) & attacks_bb(pt, s2, 0)) | square_bb(s1) | square_bb(s2);
                    }
                }
            }
        }
    }
}

fn sliding_attack(directions: &[Direction; 4], sq: Square, occupied: Bitboard) -> Bitboard {
    let mut attack: Bitboard = 0;

    for &d in directions {
        let mut s = sq as i32 + d;
        while s >= SQ_A1 as i32
            && s <= SQ_H8 as i32
            && distance(s as Square, (s - d) as Square) == 1
        {
            attack |= square_bb(s as Square);
            if (occupied & square_bb(s as Square)) != 0 {
                break;
            }
            s += d;
        }
    }

    attack
}

fn init_magics(table: &mut [Bitboard], magics: &mut [Magic; SQUARE_NB], directions: &[Direction; 4]) {
    let seeds: [[u64; RANK_NB]; 2] = [
        [8977, 44560, 54343, 38998, 5731, 95205, 104912, 17020],
        [728, 10316, 55013, 32803, 12281, 15100, 16645, 255],
    ];

    let mut occupancy = [0u64; 4096];
    let mut reference = [0u64; 4096];
    let mut epoch = [0i32; 4096];
    let mut cnt = 0i32;
    let mut size = 0usize;

    for s in SQ_A1..=SQ_H8 {
        let edges = ((RANK_1_BB | RANK_8_BB) & !rank_bb(s)) | ((FILE_A_BB | FILE_H_BB) & !file_bb(s));

        let mask = sliding_attack(directions, s, 0) & !edges;
        let shift = (if IS_64BIT { 64 } else { 32 }) - popcount(mask) as u32;
        let attacks_offset = if s == SQ_A1 {
            0
        } else {
            magics[s - 1].attacks_offset + size
        };

        magics[s].mask = mask;
        magics[s].shift = shift;
        magics[s].attacks_offset = attacks_offset;

        let mut b: Bitboard = 0;
        size = 0;
        loop {
            occupancy[size] = b;
            reference[size] = sliding_attack(directions, s, b);
            size += 1;
            b = b.wrapping_sub(mask) & mask;
            if b == 0 {
                break;
            }
        }

        let mut rng = PRNG::new(seeds[if IS_64BIT { 1 } else { 0 }][rank_of(s)]);

        let mut i = 0;
        while i < size {
            magics[s].magic = 0;
            while popcount((magics[s].magic.wrapping_mul(mask)) >> 56) < 6 {
                magics[s].magic = rng.sparse_rand();
            }

            cnt += 1;
            i = 0;
            while i < size {
                let idx = magics[s].index(occupancy[i]);
                if epoch[idx] < cnt {
                    epoch[idx] = cnt;
                    table[attacks_offset + idx] = reference[i];
                } else if table[attacks_offset + idx] != reference[i] {
                    break;
                }
                i += 1;
            }
        }
    }
}

#[inline(always)]
pub const fn shift_bb(d: i32, b: Bitboard) -> Bitboard {
    if d == NORTH { b << 8 }
    else if d == SOUTH { b >> 8 }
    else if d == NORTH + NORTH { b << 16 }
    else if d == SOUTH + SOUTH { b >> 16 }
    else if d == EAST { (b & !FILE_H_BB) << 1 }
    else if d == WEST { (b & !FILE_A_BB) >> 1 }
    else if d == NORTH_EAST { (b & !FILE_H_BB) << 9 }
    else if d == NORTH_WEST { (b & !FILE_A_BB) << 7 }
    else if d == SOUTH_EAST { (b & !FILE_H_BB) >> 7 }
    else if d == SOUTH_WEST { (b & !FILE_A_BB) >> 9 }
    else { 0 }
}

#[inline(always)]
pub fn line_bb(s1: Square, s2: Square) -> Bitboard {
    unsafe { *LINE_BB.get_unchecked(s1).get_unchecked(s2) }
}

#[inline(always)]
pub fn attacks_bb_king(s: Square) -> Bitboard {
    unsafe { *PSEUDO_ATTACKS.get_unchecked(KING).get_unchecked(s) }
}

#[inline(always)]
pub fn attacks_bb_knight(s: Square) -> Bitboard {
    unsafe { *PSEUDO_ATTACKS.get_unchecked(KNIGHT).get_unchecked(s) }
}

#[inline(always)]
pub fn attacks_bb_queen(s: Square, occ: Bitboard) -> Bitboard {
    attacks_bb_rook(s, occ) | attacks_bb_bishop(s, occ)
}

#[inline(always)]
pub const fn file_bb_f(f: File) -> Bitboard {
    FILE_A_BB << f
}

#[inline(always)]
pub const fn file_bb_s(s: Square) -> Bitboard {
    file_bb(s)
}

#[inline(always)]
pub const fn rank_bb_s(s: Square) -> Bitboard {
    rank_bb(s)
}

#[inline(always)]
pub fn pawn_attacks_sq(c: Color, s: Square) -> Bitboard {
    unsafe { *PAWN_ATTACKS.get_unchecked(c).get_unchecked(s) }
}

#[inline(always)]
pub const fn pawn_attacks_bb_c(c: Color, b: Bitboard) -> Bitboard {
    pawn_attacks_bb(c, b)
}

#[inline(always)]
pub const fn pawn_double_attacks_bb_c(c: Color, b: Bitboard) -> Bitboard {
    pawn_double_attacks_bb(c, b)
}

#[inline(always)]
pub fn distance_sq(x: Square, y: Square) -> i32 {
    distance(x, y)
}
