//! Plain rectangle math, kept free of Win32 types so it can be unit tested anywhere.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn width(&self) -> i32 {
        self.right - self.left
    }

    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }

    /// Convert a rect in screen coordinates into coordinates relative to a parent
    /// window whose top-left corner sits at `origin` (also in screen coordinates).
    ///
    /// The desktop `WorkerW` window spans the whole virtual screen, whose origin can be
    /// negative when a monitor sits left of / above the primary one.
    pub fn relative_to(&self, origin: (i32, i32)) -> Rect {
        Rect {
            left: self.left - origin.0,
            top: self.top - origin.1,
            right: self.right - origin.0,
            bottom: self.bottom - origin.1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primary_only() {
        let m = Rect { left: 0, top: 0, right: 1920, bottom: 1080 };
        assert_eq!(m.relative_to((0, 0)), m);
        assert_eq!((m.width(), m.height()), (1920, 1080));
    }

    #[test]
    fn secondary_monitor_left_of_primary() {
        // Virtual screen starts at x = -1280 because a 1280x1024 screen is left of primary.
        let origin = (-1280, 0);
        let left = Rect { left: -1280, top: 0, right: 0, bottom: 1024 };
        let primary = Rect { left: 0, top: 0, right: 1920, bottom: 1080 };
        assert_eq!(left.relative_to(origin), Rect { left: 0, top: 0, right: 1280, bottom: 1024 });
        assert_eq!(primary.relative_to(origin), Rect { left: 1280, top: 0, right: 3200, bottom: 1080 });
    }
}
