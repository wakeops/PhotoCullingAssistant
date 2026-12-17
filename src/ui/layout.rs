//! Grid geometry: how many columns fit, where each tile goes, and which tiles are on screen.

use std::ops::Range;

use eframe::egui::{Pos2, Rect, Vec2, pos2, vec2};

#[derive(Clone, Copy, Debug)]
pub struct Grid {
    /// Top-left of the first cell.
    pub origin: Pos2,
    pub cols: usize,
    pub cell: Vec2,
    pub gap: f32,
}

impl Grid {
    /// Fits as many columns as possible into `width`, centering the grid.
    pub fn fit(left_top: Pos2, width: f32, cell: Vec2, gap: f32, margin: f32) -> Self {
        let usable = (width - 2.0 * margin).max(cell.x);
        let cols = (((usable + gap) / (cell.x + gap)).floor() as usize).max(1);
        let grid_w = cols as f32 * cell.x + (cols - 1) as f32 * gap;
        let left = left_top.x + ((width - grid_w) / 2.0).max(0.0);
        Self {
            origin: pos2(left, left_top.y + margin),
            cols,
            cell,
            gap,
        }
    }

    pub fn row_height(&self) -> f32 {
        self.cell.y + self.gap
    }

    pub fn rows(&self, count: usize) -> usize {
        count.div_ceil(self.cols)
    }

    /// Height from the grid's origin to the bottom of the last row.
    pub fn height(&self, count: usize) -> f32 {
        let rows = self.rows(count);
        if rows == 0 {
            0.0
        } else {
            rows as f32 * self.row_height() - self.gap
        }
    }

    pub fn cell_rect(&self, index: usize) -> Rect {
        let (row, col) = (index / self.cols, index % self.cols);
        let min = self.origin
            + vec2(
                col as f32 * (self.cell.x + self.gap),
                row as f32 * self.row_height(),
            );
        Rect::from_min_size(min, self.cell)
    }

    /// Indices of the tiles in rows that intersect the vertical span `[top, bottom]`.
    pub fn visible(&self, count: usize, top: f32, bottom: f32) -> Range<usize> {
        let rh = self.row_height();
        let first_row = (((top - self.origin.y) / rh).floor().max(0.0)) as usize;
        let last_row = (((bottom - self.origin.y) / rh).ceil().max(0.0)) as usize;
        let start = (first_row * self.cols).min(count);
        let end = ((last_row + 1) * self.cols).min(count);
        start..end.max(start)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid() -> Grid {
        Grid {
            origin: pos2(10.0, 10.0),
            cols: 4,
            cell: vec2(100.0, 50.0),
            gap: 10.0,
        }
    }

    #[test]
    fn fit_counts_columns_and_centers() {
        let g = Grid::fit(pos2(0.0, 0.0), 450.0, vec2(100.0, 50.0), 10.0, 5.0);
        assert_eq!(g.cols, 4);
        assert_eq!(g.origin.x, (450.0 - 430.0) / 2.0);
        let narrow = Grid::fit(pos2(0.0, 0.0), 50.0, vec2(100.0, 50.0), 10.0, 5.0);
        assert_eq!(narrow.cols, 1);
    }

    #[test]
    fn cells_and_visibility() {
        let g = grid();
        assert_eq!(g.cell_rect(5).min, pos2(120.0, 70.0));
        assert_eq!(g.rows(9), 3);
        assert_eq!(g.height(9), 3.0 * 60.0 - 10.0);
        assert_eq!(g.visible(9, 0.0, 30.0), 0..8);
        assert_eq!(g.visible(9, 75.0, 76.0), 4..9);
        assert_eq!(g.visible(0, 0.0, 100.0), 0..0);
    }
}
