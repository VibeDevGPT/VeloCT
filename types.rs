pub const IS_64BIT: bool = std::mem::size_of::<usize>() == 8;
pub const HAS_POPCNT: bool = true;
pub const HAS_PEXT: bool = false;

pub type Key = u64;
pub type Bitboard = u64;

pub const MAX_MOVES: usize = 256;
pub const MAX_PLY: usize = 246;

pub type Move = i32;
pub const MOVE_NONE: Move = 0;
pub const MOVE_NULL: Move = 65;

pub type MoveType = i32;
pub const NORMAL: MoveType = 0;
pub const PROMOTION: MoveType = 1 << 14;
pub const ENPASSANT: MoveType = 2 << 14;
pub const CASTLING: MoveType = 3 << 14;

pub type Color = usize;
pub const WHITE: Color = 0;
pub const BLACK: Color = 1;
pub const COLOR_NB: usize = 2;

pub type CastlingRights = usize;
pub const NO_CASTLING: CastlingRights = 0;
pub const WHITE_OO: CastlingRights = 1;
pub const WHITE_OOO: CastlingRights = WHITE_OO << 1;
pub const BLACK_OO: CastlingRights = WHITE_OO << 2;
pub const BLACK_OOO: CastlingRights = WHITE_OO << 3;
pub const KING_SIDE_CASTLING: CastlingRights = WHITE_OO | BLACK_OO;
pub const QUEEN_SIDE_CASTLING: CastlingRights = WHITE_OOO | BLACK_OOO;
pub const WHITE_CASTLING: CastlingRights = WHITE_OO | WHITE_OOO;
pub const BLACK_CASTLING: CastlingRights = BLACK_OO | BLACK_OOO;
pub const ANY_CASTLING: CastlingRights = WHITE_CASTLING | BLACK_CASTLING;
pub const CASTLING_RIGHT_NB: usize = 16;

pub type Phase = usize;
pub const PHASE_ENDGAME: Phase = 0;
pub const PHASE_MIDGAME: Phase = 128;
pub const MG: usize = 0;
pub const EG: usize = 1;
pub const PHASE_NB: usize = 2;

pub type ScaleFactor = i32;
pub const SCALE_FACTOR_DRAW: ScaleFactor = 0;
pub const SCALE_FACTOR_NORMAL: ScaleFactor = 64;
pub const SCALE_FACTOR_MAX: ScaleFactor = 128;
pub const SCALE_FACTOR_NONE: ScaleFactor = 255;

pub type Bound = u8;
pub const BOUND_NONE: Bound = 0;
pub const BOUND_UPPER: Bound = 1;
pub const BOUND_LOWER: Bound = 2;
pub const BOUND_EXACT: Bound = BOUND_UPPER | BOUND_LOWER;

pub type Value = i32;
pub const VALUE_ZERO: Value = 0;
pub const VALUE_DRAW: Value = 0;
pub const VALUE_KNOWN_WIN: Value = 10000;
pub const VALUE_MATE: Value = 32000;
pub const VALUE_INFINITE: Value = 32001;
pub const VALUE_NONE: Value = 32002;
pub const VALUE_MATE_IN_MAX_PLY: Value = VALUE_MATE - 2 * MAX_PLY as Value;
pub const VALUE_MATED_IN_MAX_PLY: Value = -VALUE_MATE + 2 * MAX_PLY as Value;

pub const PAWN_VALUE_MG: Value = 128;
pub const PAWN_VALUE_EG: Value = 213;
pub const KNIGHT_VALUE_MG: Value = 781;
pub const KNIGHT_VALUE_EG: Value = 854;
pub const BISHOP_VALUE_MG: Value = 825;
pub const BISHOP_VALUE_EG: Value = 915;
pub const ROOK_VALUE_MG: Value = 1276;
pub const ROOK_VALUE_EG: Value = 1380;
pub const QUEEN_VALUE_MG: Value = 2538;
pub const QUEEN_VALUE_EG: Value = 2682;

pub const MIDGAME_LIMIT: Value = 15258;
pub const ENDGAME_LIMIT: Value = 3915;

pub type PieceType = usize;
pub const NO_PIECE_TYPE: PieceType = 0;
pub const PAWN: PieceType = 1;
pub const KNIGHT: PieceType = 2;
pub const BISHOP: PieceType = 3;
pub const ROOK: PieceType = 4;
pub const QUEEN: PieceType = 5;
pub const KING: PieceType = 6;
pub const ALL_PIECES: PieceType = 0;
pub const PIECE_TYPE_NB: usize = 8;

pub type Piece = usize;
pub const NO_PIECE: Piece = 0;
pub const W_PAWN: Piece = 1;
pub const W_KNIGHT: Piece = 2;
pub const W_BISHOP: Piece = 3;
pub const W_ROOK: Piece = 4;
pub const W_QUEEN: Piece = 5;
pub const W_KING: Piece = 6;
pub const B_PAWN: Piece = 9;
pub const B_KNIGHT: Piece = 10;
pub const B_BISHOP: Piece = 11;
pub const B_ROOK: Piece = 12;
pub const B_QUEEN: Piece = 13;
pub const B_KING: Piece = 14;
pub const PIECE_NB: usize = 16;

pub type Depth = i32;
pub const DEPTH_QS_CHECKS: Depth = 0;
pub const DEPTH_QS_NO_CHECKS: Depth = -1;
pub const DEPTH_QS_RECAPTURES: Depth = -5;
pub const DEPTH_NONE: Depth = -6;
pub const DEPTH_OFFSET: Depth = DEPTH_NONE;

pub type Square = usize;
pub const SQ_A1: Square = 0;
pub const SQ_B1: Square = 1;
pub const SQ_C1: Square = 2;
pub const SQ_D1: Square = 3;
pub const SQ_E1: Square = 4;
pub const SQ_F1: Square = 5;
pub const SQ_G1: Square = 6;
pub const SQ_H1: Square = 7;
pub const SQ_H5: Square = 39;
pub const SQ_A7: Square = 48;
pub const SQ_G7: Square = 54;
pub const SQ_H7: Square = 55;
pub const SQ_A8: Square = 56;
pub const SQ_H8: Square = 63;
pub const SQ_NONE: Square = 64;
pub const SQUARE_NB: usize = 64;

pub type Direction = i32;
pub const NORTH: Direction = 8;
pub const EAST: Direction = 1;
pub const SOUTH: Direction = -NORTH;
pub const WEST: Direction = -EAST;
pub const NORTH_NORTH: Direction = NORTH + NORTH;
pub const SOUTH_SOUTH: Direction = SOUTH + SOUTH;
pub const NORTH_EAST: Direction = NORTH + EAST;
pub const SOUTH_EAST: Direction = SOUTH + EAST;
pub const SOUTH_WEST: Direction = SOUTH + WEST;
pub const NORTH_WEST: Direction = NORTH + WEST;

pub type File = usize;
pub const FILE_A: File = 0;
pub const FILE_B: File = 1;
pub const FILE_C: File = 2;
pub const FILE_D: File = 3;
pub const FILE_E: File = 4;
pub const FILE_F: File = 5;
pub const FILE_G: File = 6;
pub const FILE_H: File = 7;
pub const FILE_NB: usize = 8;

pub type Rank = usize;
pub const RANK_1: Rank = 0;
pub const RANK_2: Rank = 1;
pub const RANK_3: Rank = 2;
pub const RANK_4: Rank = 3;
pub const RANK_5: Rank = 4;
pub const RANK_6: Rank = 5;
pub const RANK_7: Rank = 6;
pub const RANK_8: Rank = 7;
pub const RANK_NB: usize = 8;

pub type Score = i32;
pub const SCORE_ZERO: Score = 0;

#[inline(always)]
pub const fn make_score(mg: i32, eg: i32) -> Score {
    ((eg as u32) << 16).wrapping_add(mg as u32) as Score
}

#[inline(always)]
pub const fn eg_value(s: Score) -> Value {
    (((s.wrapping_add(0x8000) as u32) >> 16) as i16) as Value
}

#[inline(always)]
pub const fn mg_value(s: Score) -> Value {
    (s as i16) as Value
}

#[inline(always)]
pub const fn score_div(s: Score, i: i32) -> Score {
    make_score(mg_value(s) / i, eg_value(s) / i)
}

#[inline(always)]
pub const fn map_to_queenside(f: File) -> File {
    let inv = FILE_H - f;
    if f < inv { f } else { inv }
}

#[inline(always)]
pub const fn castling_rights_color_side(c: Color, cr: CastlingRights) -> CastlingRights {
    (if c == WHITE { WHITE_CASTLING } else { BLACK_CASTLING }) & cr
}

#[inline(always)]
pub const fn mate_in(ply: i32) -> Value {
    VALUE_MATE - ply
}

#[inline(always)]
pub const fn mated_in(ply: i32) -> Value {
    -VALUE_MATE + ply
}

#[inline(always)]
pub const fn make_square(f: File, r: Rank) -> Square {
    (r << 3) + f
}

#[inline(always)]
pub const fn make_piece(c: Color, pt: PieceType) -> Piece {
    (c << 3) + pt
}

#[inline(always)]
pub const fn type_of(pc: Piece) -> PieceType {
    pc & 7
}

#[inline(always)]
pub const fn color_of(pc: Piece) -> Color {
    pc >> 3
}

#[inline(always)]
pub const fn file_of(s: Square) -> File {
    s & 7
}

#[inline(always)]
pub const fn rank_of(s: Square) -> Rank {
    s >> 3
}

#[inline(always)]
pub const fn relative_square(c: Color, s: Square) -> Square {
    s ^ (c * 56)
}

#[inline(always)]
pub const fn relative_rank(c: Color, r: Rank) -> Rank {
    r ^ (c * 7)
}

#[inline(always)]
pub const fn relative_rank_sq(c: Color, s: Square) -> Rank {
    relative_rank(c, rank_of(s))
}

#[inline(always)]
pub const fn pawn_push(c: Color) -> Direction {
    if c == WHITE { NORTH } else { SOUTH }
}

#[inline(always)]
pub const fn from_sq(m: Move) -> Square {
    ((m >> 6) & 0x3F) as Square
}

#[inline(always)]
pub const fn to_sq(m: Move) -> Square {
    (m & 0x3F) as Square
}

#[inline(always)]
pub const fn from_to(m: Move) -> usize {
    (m & 0xFFF) as usize
}

#[inline(always)]
pub const fn type_of_move(m: Move) -> MoveType {
    m & (3 << 14)
}

#[inline(always)]
pub const fn promotion_type(m: Move) -> PieceType {
    (((m >> 12) & 3) as PieceType) + KNIGHT
}

#[inline(always)]
pub const fn make_move(from: Square, to: Square) -> Move {
    ((from << 6) + to) as Move
}

#[inline(always)]
pub const fn reverse_move(m: Move) -> Move {
    make_move(to_sq(m), from_sq(m))
}

#[inline(always)]
pub const fn make_promotion(from: Square, to: Square, pt: PieceType) -> Move {
    PROMOTION + (((pt - KNIGHT) << 12) + (from << 6) + to) as Move
}

#[inline(always)]
pub const fn make_enpassant(from: Square, to: Square) -> Move {
    ENPASSANT + ((from << 6) + to) as Move
}

#[inline(always)]
pub const fn make_castling(from: Square, to: Square) -> Move {
    CASTLING + ((from << 6) + to) as Move
}

#[inline(always)]
pub const fn is_ok_move(m: Move) -> bool {
    from_sq(m) != to_sq(m)
}

pub const VALUE_TB_WIN_IN_MAX_PLY: Value = VALUE_MATE - 2 * MAX_PLY as Value - 1;
pub const VALUE_TB_LOSS_IN_MAX_PLY: Value = -VALUE_TB_WIN_IN_MAX_PLY;

#[inline(always)]
pub const fn edge_distance(f: File) -> usize {
    if f < 7 - f { f } else { 7 - f }
}

#[inline(always)]
pub const fn flip_rank(s: Square) -> Square {
    s ^ 56
}
