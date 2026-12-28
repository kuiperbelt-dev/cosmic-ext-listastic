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
