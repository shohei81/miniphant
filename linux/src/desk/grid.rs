//! Where the characters of a line stand on a grid of cells, as in a
//! terminal: a wide character takes two, a tab reaches to its next stop.

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

const TAB: u32 = 4;

/// The characters (grapheme clusters) of one line, by their column.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Cells {
    /// The byte and the cell each character starts at, and one more entry for
    /// the end of the line.
    starts: Vec<(u32, u32)>,
}

impl Cells {
    pub fn new(text: &str) -> Self {
        let mut cell = 0;
        let mut starts = Vec::with_capacity(text.len() + 1);
        for (at, character) in text.grapheme_indices(true) {
            starts.push((at as u32, cell));
            cell += match character {
                "\t" => TAB - cell % TAB,
                // A character without a width of its own still needs a place
                // for the cursor.
                _ => (character.width() as u32).clamp(1, 2),
            };
        }
        starts.push((text.len() as u32, cell));
        Self { starts }
    }

    /// How many characters the line has.
    pub fn len(&self) -> u32 {
        self.starts.len() as u32 - 1
    }

    /// How many cells the line takes.
    pub fn width(&self) -> u32 {
        self.starts[self.starts.len() - 1].1
    }

    /// The cell a character starts at; the end of the line for one beyond it.
    pub fn cell(&self, column: u32) -> u32 {
        self.starts[column.min(self.len()) as usize].1
    }

    /// The cells on each line of the screen when the text goes on below after so
    /// many: no character is cut. The last one goes on to the edge.
    pub fn parts(&self, most: u32) -> Vec<(u32, u32)> {
        let mut parts = Vec::new();
        let mut first = 0;
        while self.width() > first + most {
            // The first character that does not end within it.
            let next = self
                .starts
                .partition_point(|(_, start)| *start <= first + most);
            let end = self.starts[next - 1].1.max(first + 1);
            parts.push((first, end));
            first = end;
        }
        parts.push((first, u32::MAX));
        parts
    }

    /// The cells the cursor covers on a character: one behind the line's end.
    pub fn span(&self, column: u32) -> (u32, u32) {
        let from = self.cell(column);
        let to = if column < self.len() {
            self.cell(column + 1)
        } else {
            from + 1
        };
        (from, to)
    }

    /// The character on a cell; the last one for a cell behind it, and the
    /// first for a line without any.
    pub fn column(&self, cell: u32) -> u32 {
        let after = self.starts.partition_point(|(_, start)| *start <= cell) as u32;
        after.saturating_sub(1).min(self.len().saturating_sub(1))
    }

    /// The byte a character starts at.
    pub fn byte(&self, column: u32) -> usize {
        self.starts[column.min(self.len()) as usize].0 as usize
    }

    /// The cell of the character that starts at a byte, or that holds it.
    pub fn cell_of_byte(&self, byte: usize) -> u32 {
        let after = self
            .starts
            .partition_point(|(start, _)| *start as usize <= byte);
        self.starts[after.saturating_sub(1)].1
    }
}

/// The first cell on show so that the cells `from..to` are too, moving as
/// little as it can.
pub fn reveal(left: u32, cells: u32, (from, to): (u32, u32)) -> u32 {
    if from < left {
        from
    } else if to > left + cells {
        (to - cells).min(from)
    } else {
        left
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_characters_take_two_cells() {
        let cells = Cells::new("aあい👨‍👩‍👧b");
        assert_eq!(cells.len(), 5);
        assert_eq!(cells.width(), 8);
        assert_eq!(cells.span(1), (1, 3));
        assert_eq!(cells.span(3), (5, 7));
        assert_eq!(cells.cell(4), 7);
        // Either half of a wide character is that character.
        assert_eq!([1, 2, 3, 4].map(|cell| cells.column(cell)), [1, 1, 2, 2]);
    }

    #[test]
    fn a_long_line_goes_on_below_between_two_characters() {
        let cells = Cells::new("abcdefgh");
        assert_eq!(cells.parts(8), [(0, u32::MAX)]);
        assert_eq!(cells.parts(3), [(0, 3), (3, 6), (6, u32::MAX)]);
        // A wide one that would be cut begins the next line.
        assert_eq!(Cells::new("aあい").parts(4), [(0, 3), (3, u32::MAX)]);
        assert_eq!(Cells::new("").parts(4), [(0, u32::MAX)]);
    }

    #[test]
    fn a_combined_character_is_one_column() {
        // が as か and a combining mark.
        let cells = Cells::new("か\u{3099}x");
        assert_eq!(cells.len(), 2);
        assert_eq!(cells.span(1), (2, 3));
        assert_eq!(cells.byte(1), 6);
        assert_eq!(cells.cell_of_byte(3), 0);
    }

    #[test]
    fn tabs_reach_their_stops() {
        let cells = Cells::new("\tif\tx");
        assert_eq!(cells.span(0), (0, 4));
        assert_eq!(cells.span(3), (6, 8));
        assert_eq!(cells.span(4), (8, 9));
        assert_eq!(cells.column(7), 3);
    }

    #[test]
    fn places_beyond_the_end_are_the_last_character() {
        let cells = Cells::new("ab");
        assert_eq!(cells.column(40), 1);
        assert_eq!(cells.span(2), (2, 3));
        let empty = Cells::new("");
        assert_eq!(
            (empty.column(3), empty.span(0), empty.width()),
            (0, (0, 1), 0)
        );
    }

    #[test]
    fn the_view_moves_sideways_only_as_far_as_needed() {
        assert_eq!(reveal(0, 80, (10, 11)), 0);
        assert_eq!(reveal(0, 80, (80, 82)), 2);
        assert_eq!(reveal(40, 80, (12, 13)), 12);
        // Narrower than the character: its start.
        assert_eq!(reveal(0, 1, (5, 7)), 5);
    }
}
