//! Grid geometry: where each tile goes and the outline drawn around a burst.
//!
//! Bursts are contiguous runs of tiles in reading order, so a burst can start mid-row and wrap
//! onto following rows. Its outline is the boundary of the union of its cells, traced on the
//! lattice of gap mid-lines and then pulled inward so neighbouring bursts' borders don't touch.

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

    /// Point on the gap mid-line lattice, at the top-left of cell (`col`, `row`).
    fn lattice(&self, col: usize, row: usize) -> Pos2 {
        self.origin
            + vec2(
                col as f32 * (self.cell.x + self.gap) - self.gap / 2.0,
                row as f32 * self.row_height() - self.gap / 2.0,
            )
    }

    /// The closed outline(s) around a run of tiles, pulled `inset` inward from the gap
    /// mid-lines. A run is one polygon, or two rectangles when it wraps a row without the two
    /// parts sharing a column.
    pub fn outline(&self, run: Range<usize>, inset: f32) -> Vec<Vec<Pos2>> {
        if run.is_empty() {
            return Vec::new();
        }
        let n = self.cols;
        let (r0, c0) = (run.start / n, run.start % n);
        let last = run.end - 1;
        let (r1, c1) = (last / n, last % n);

        let rect = |ca: usize, cb: usize, ra: usize, rb: usize| {
            vec![(ca, ra), (cb, ra), (cb, rb), (ca, rb)]
        };
        let loops: Vec<Vec<(usize, usize)>> = if r0 == r1 {
            vec![rect(c0, c1 + 1, r0, r0 + 1)]
        } else if r1 == r0 + 1 && c1 < c0 {
            vec![rect(c0, n, r0, r0 + 1), rect(0, c1 + 1, r1, r1 + 1)]
        } else {
            vec![vec![
                (c0, r0),
                (n, r0),
                (n, r1),
                (c1 + 1, r1),
                (c1 + 1, r1 + 1),
                (0, r1 + 1),
                (0, r0 + 1),
                (c0, r0 + 1),
            ]]
        };
        loops
            .into_iter()
            .map(|pts| {
                let pts: Vec<Pos2> = simplify(pts)
                    .into_iter()
                    .map(|(c, r)| self.lattice(c, r))
                    .collect();
                offset_inward(&pts, inset)
            })
            .collect()
    }

    /// Where the burst label goes: the inside top-left corner of the run's outline.
    pub fn label_anchor(&self, run_start: usize, inset: f32) -> Pos2 {
        let (r, c) = (run_start / self.cols, run_start % self.cols);
        self.lattice(c, r) + vec2(inset, inset)
    }
}

/// Removes repeated and collinear points from a closed rectilinear loop.
fn simplify(pts: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    let mut pts = pts;
    pts.dedup();
    if pts.len() > 1 && pts.first() == pts.last() {
        pts.pop();
    }
    loop {
        let len = pts.len();
        if len < 3 {
            return pts;
        }
        let collinear = (0..len).find(|&i| {
            let a = pts[(i + len - 1) % len];
            let b = pts[i];
            let c = pts[(i + 1) % len];
            (a.0 == b.0 && b.0 == c.0) || (a.1 == b.1 && b.1 == c.1)
        });
        match collinear {
            Some(i) => {
                pts.remove(i);
            }
            None => return pts,
        }
    }
}

/// Moves each edge of a clockwise (in screen space, y down) rectilinear polygon `d` inward.
fn offset_inward(pts: &[Pos2], d: f32) -> Vec<Pos2> {
    let len = pts.len();
    (0..len)
        .map(|i| {
            let prev = pts[(i + len - 1) % len];
            let p = pts[i];
            let next = pts[(i + 1) % len];
            let d1 = (p - prev).normalized();
            let d2 = (next - p).normalized();
            let n1 = vec2(-d1.y, d1.x);
            let n2 = vec2(-d2.y, d2.x);
            p + (n1 + n2) * d
        })
        .collect()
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

    #[test]
    fn single_row_outline_is_shrunk_rect() {
        let g = grid();
        let loops = g.outline(1..3, 2.0);
        assert_eq!(loops.len(), 1);
        let p = &loops[0];
        assert_eq!(p.len(), 4);
        // Cells 1..3 span x 120..330, y 10..60; the lattice is gap/2 = 5 outside that and the
        // inset pulls it 2 back in.
        assert_eq!(p[0], pos2(117.0, 7.0));
        assert_eq!(p[1], pos2(333.0, 7.0));
        assert_eq!(p[2], pos2(333.0, 63.0));
        assert_eq!(p[3], pos2(117.0, 63.0));
        assert_eq!(g.label_anchor(1, 2.0), p[0]);
    }

    #[test]
    fn wrapping_runs() {
        let g = grid();
        // Cells 3 and 4: end of row 0 and start of row 1, no shared column -> two boxes.
        assert_eq!(g.outline(3..5, 2.0).len(), 2);
        // Cells 2..7: rows overlap in column 2 -> one 8-sided polygon.
        let l = &g.outline(2..7, 2.0)[0];
        assert_eq!(l.len(), 8);
        // The step's concave corner moves diagonally into the shape too.
        assert_eq!(l[3], g.lattice(3, 1) - vec2(2.0, 2.0));
        // Ending at the last column merges the right edge: 6 sides.
        assert_eq!(g.outline(2..8, 2.0)[0].len(), 6);
        // Full rows collapse to a rectangle.
        assert_eq!(g.outline(0..8, 2.0)[0].len(), 4);
        // Starting at column 0 and ending mid-row gives 6 sides too.
        assert_eq!(g.outline(0..6, 2.0)[0].len(), 6);
        assert!(g.outline(0..0, 2.0).is_empty());
    }
}
