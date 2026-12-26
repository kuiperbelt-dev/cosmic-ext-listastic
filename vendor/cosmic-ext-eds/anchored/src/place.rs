//! Where a card goes next to the thing it describes: never on top of it, never outside the window.

/// A rectangle in window coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn overlaps(&self, o: &Rect) -> bool {
        self.x < o.right() && o.x < self.right() && self.y < o.bottom() && o.y < self.bottom()
    }
}

/// Where the card went, and how tall it may be there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub x: f32,
    pub y: f32,
    /// The card's height: its own, or less when no side had room for all of it.
    pub height: f32,
}

/// Places a card of `size` (width, height) beside `anchor` inside a window of `window`, keeping
/// `margin` from the window's edges and `gap` from the anchor. The order of preference is below,
/// above, right, left. When no side has room for the whole card, the taller of below and above is
/// used and the card shrinks to fit (it scrolls).
pub fn card(
    anchor: Rect,
    size: (f32, f32),
    window: (f32, f32),
    margin: f32,
    gap: f32,
) -> Placement {
    let (w, h) = (size.0.min(window.0 - 2.0 * margin), size.1);
    let max_x = (window.0 - margin - w).max(margin);
    let across = |x: f32| x.clamp(margin, max_x);
    // Aligned with the anchor's left edge, as menus are.
    let x_vertical = across(anchor.x);
    let below_room = window.1 - margin - (anchor.bottom() + gap);
    let above_room = anchor.y - gap - margin;
    if h <= below_room {
        return Placement {
            x: x_vertical,
            y: anchor.bottom() + gap,
            height: h,
        };
    }
    if h <= above_room {
        return Placement {
            x: x_vertical,
            y: anchor.y - gap - h,
            height: h,
        };
    }
    let room_h = window.1 - 2.0 * margin;
    let side_h = h.min(room_h);
    let side_y = anchor
        .y
        .clamp(margin, (window.1 - margin - side_h).max(margin));
    let right_x = anchor.right() + gap;
    if right_x + w <= window.0 - margin {
        return Placement {
            x: right_x,
            y: side_y,
            height: side_h,
        };
    }
    let left_x = anchor.x - gap - w;
    if left_x >= margin {
        return Placement {
            x: left_x,
            y: side_y,
            height: side_h,
        };
    }
    if below_room >= above_room {
        Placement {
            x: x_vertical,
            y: anchor.bottom() + gap,
            height: below_room.max(0.0).min(h),
        }
    } else {
        let height = above_room.max(0.0).min(h);
        Placement {
            x: x_vertical,
            y: anchor.y - gap - height,
            height,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIN: (f32, f32) = (1000.0, 700.0);
    const CARD: (f32, f32) = (360.0, 300.0);

    fn place(a: Rect) -> Placement {
        card(a, CARD, WIN, 8.0, 4.0)
    }

    fn rect(p: &Placement) -> Rect {
        Rect::new(p.x, p.y, CARD.0, p.height)
    }

    #[test]
    fn below_the_anchor_when_there_is_room() {
        let a = Rect::new(200.0, 100.0, 120.0, 40.0);
        let p = place(a);
        assert_eq!((p.x, p.y, p.height), (200.0, 144.0, 300.0));
    }

    #[test]
    fn above_the_anchor_near_the_bottom_edge() {
        let a = Rect::new(200.0, 600.0, 120.0, 40.0);
        let p = place(a);
        assert_eq!((p.x, p.y, p.height), (200.0, 296.0, 300.0));
        assert!(!rect(&p).overlaps(&a));
    }

    #[test]
    fn x_is_pulled_inside_the_window() {
        let a = Rect::new(900.0, 100.0, 90.0, 40.0);
        let p = place(a);
        assert_eq!(p.x, 1000.0 - 8.0 - 360.0);
        let p = place(Rect::new(-20.0, 100.0, 90.0, 40.0));
        assert_eq!(p.x, 8.0);
    }

    #[test]
    fn beside_a_tall_anchor_that_fills_the_column() {
        // Neither above nor below has 300 pixels; the right side is free.
        let a = Rect::new(100.0, 40.0, 200.0, 620.0);
        let p = place(a);
        assert_eq!(p.x, 304.0);
        assert!(!rect(&p).overlaps(&a));
        assert!(p.y >= 8.0 && p.y + p.height <= 700.0 - 8.0);
    }

    #[test]
    fn left_when_the_right_is_taken_by_the_window_edge() {
        let a = Rect::new(600.0, 40.0, 380.0, 620.0);
        let p = place(a);
        assert_eq!(p.x, 600.0 - 4.0 - 360.0);
        assert!(!rect(&p).overlaps(&a));
    }

    #[test]
    fn a_card_shrinks_when_nothing_has_room_for_all_of_it() {
        // The anchor spans the whole window width and nearly its height.
        let a = Rect::new(0.0, 100.0, 1000.0, 500.0);
        let p = place(a);
        assert_eq!(p.height, 700.0 - 8.0 - 604.0);
        assert!(!rect(&p).overlaps(&a));
        assert!(p.y + p.height <= 692.0);
    }

    #[test]
    fn the_card_never_leaves_the_window_for_any_anchor() {
        for ax in [0.0, 150.0, 500.0, 880.0] {
            for ay in [0.0, 100.0, 330.0, 600.0, 690.0] {
                for (aw, ah) in [(20.0, 20.0), (120.0, 40.0), (300.0, 400.0)] {
                    let p = place(Rect::new(ax, ay, aw, ah));
                    assert!(p.x >= 8.0 && p.x + CARD.0 <= WIN.0 - 8.0, "{ax} {ay}");
                    assert!(
                        p.y >= 8.0 - 0.01 && p.y + p.height <= WIN.1 - 8.0 + 0.01,
                        "{ax} {ay} {p:?}"
                    );
                }
            }
        }
    }
}
