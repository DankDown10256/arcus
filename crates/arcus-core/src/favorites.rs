/// Arc's favorite tile height, and the narrowest a tile gets.
pub const TILE_HEIGHT: i32 = 47;
pub const GAP: i32 = 8;
const MOST_PER_ROW: i32 = 4;

/// The columns of a grid `width` wide: as many (up to four) as keep a tile at least as wide as it is tall,
/// then the fewest that need no more rows. One favorite fills the row, five go 3 + 2.
pub fn columns(count: usize, width: i32) -> usize {
    let widest = (1..=MOST_PER_ROW).rev().find(|n| (width - (n - 1) * GAP) / n >= TILE_HEIGHT).unwrap_or(1) as usize;
    if count == 0 {
        return widest;
    }
    count.div_ceil(count.div_ceil(widest))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arc_grid() {
        assert_eq!([1, 2, 3, 4, 5, 9].map(|count| columns(count, 244)), [1, 2, 3, 4, 3, 3]);
        assert_eq!(columns(4, 200), 2);
        assert_eq!(columns(3, 40), 1);
    }
}
