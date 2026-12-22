//! Rectangle snapping and monitor movement.

use crate::geometry::{
    center, inset, merge, outer_like, scale_to, to_bottom, to_left, to_right, to_top, Rect,
};
use anyhow::{Context, Result};
use window_core::{target, UndoEntry, WinId, WindowHistory, WindowOps};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RectangleAction {
    MoveToLeft,
    MoveToRight,
    MoveToTop,
    MoveToBottom,
    MoveToTopLeft,
    MoveToTopRight,
    MoveToBottomLeft,
    MoveToBottomRight,
    MoveToCenter,
    NextDisplay,
    PrevDisplay,
    SwapWindows,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Group {
    Edge,
    Corner,
}

#[derive(Default)]
pub struct Rectangle {
    last_cycle: Option<(WinId, Group, usize)>,
    edge_turns: [u32; 4],
    corner_turns: [u32; 4],
    gap: i32,
    monitor_override: Option<usize>,
}

impl Rectangle {
    /// Apply one deterministic preset without touching interactive cycle state
    /// or the user's undo history.
    pub fn place<P: WindowOps>(p: &P, gap: i32, id: WinId, action: RectangleAction) -> Result<()> {
        Self::place_on_monitor(p, gap, id, action, None)
    }

    pub fn place_on_monitor<P: WindowOps>(
        p: &P,
        gap: i32,
        id: WinId,
        action: RectangleAction,
        monitor: Option<usize>,
    ) -> Result<()> {
        anyhow::ensure!(
            action != RectangleAction::SwapWindows,
            "swapWindows is not a placement preset"
        );
        struct NoHistory;
        impl WindowHistory for NoHistory {
            fn record(&mut self, _entry: UndoEntry) {}
        }

        let mut placement = Self::default();
        placement.set_gap(gap);
        placement.monitor_override = monitor;
        placement.apply(p, &mut NoHistory, action, Some(id))
    }

    pub fn set_gap(&mut self, gap: i32) {
        self.gap = gap.max(0);
    }

    pub fn gap(&self) -> i32 {
        self.gap
    }

    pub fn reset_cycle(&mut self) {
        self.last_cycle = None;
    }

    pub fn apply<P: WindowOps>(
        &mut self,
        p: &P,
        history: &mut dyn WindowHistory,
        action: RectangleAction,
        forced: Option<WinId>,
    ) -> Result<()> {
        match action {
            RectangleAction::MoveToLeft => self.cycle(p, history, Group::Edge, 0, forced),
            RectangleAction::MoveToRight => self.cycle(p, history, Group::Edge, 1, forced),
            RectangleAction::MoveToTop => self.cycle(p, history, Group::Edge, 2, forced),
            RectangleAction::MoveToBottom => self.cycle(p, history, Group::Edge, 3, forced),
            RectangleAction::MoveToTopLeft => self.cycle(p, history, Group::Corner, 0, forced),
            RectangleAction::MoveToTopRight => self.cycle(p, history, Group::Corner, 1, forced),
            RectangleAction::MoveToBottomLeft => self.cycle(p, history, Group::Corner, 2, forced),
            RectangleAction::MoveToBottomRight => self.cycle(p, history, Group::Corner, 3, forced),
            RectangleAction::MoveToCenter => {
                let t = target(p, forced)?;
                self.resize(p, history, t, center, 0)?;
                Ok(())
            }
            RectangleAction::NextDisplay => {
                let t = target(p, forced)?;
                self.resize(p, history, t, center, 1)?;
                Ok(())
            }
            RectangleAction::PrevDisplay => {
                let t = target(p, forced)?;
                self.resize(p, history, t, center, -1)?;
                Ok(())
            }
            RectangleAction::SwapWindows => self.swap(p),
        }
    }

    fn eligible<P: WindowOps>(p: &P, id: WinId) -> bool {
        p.is_zonable(id) && !p.is_maximized(id)
    }

    fn swap<P: WindowOps>(&mut self, p: &P) -> Result<()> {
        let (a, b) = p
            .recent_active()
            .context("swap requires two recently focused windows")?;
        self.last_cycle = None;
        self.commit_swap(p, a, b)
    }

    fn commit_swap<P: WindowOps>(&self, p: &P, a: WinId, b: WinId) -> Result<()> {
        anyhow::ensure!(
            Self::eligible(p, a) && Self::eligible(p, b),
            "swap cancelled: both windows must be visible, normal and zonable"
        );
        let a_rect = p.window_rect(a).context("cannot query first window rect")?;
        let b_rect = p
            .window_rect(b)
            .context("cannot query second window rect")?;
        let a_frame = p.visible_frame(a).unwrap_or(a_rect);
        let b_frame = p.visible_frame(b).unwrap_or(b_rect);
        let a_new = outer_like(b_frame, a_rect, a_frame);
        let b_new = outer_like(a_frame, b_rect, b_frame);

        if a_new != a_rect {
            p.move_window(a, a_new)?;
        }
        if b_new != b_rect {
            p.move_window(b, b_new)?;
        }
        Ok(())
    }

    /// Half -> two thirds -> one third cycle, RectangleWin semantics.
    fn cycle<P: WindowOps>(
        &mut self,
        p: &P,
        history: &mut dyn WindowHistory,
        group: Group,
        i: usize,
        forced: Option<WinId>,
    ) -> Result<()> {
        let hwnd = target(p, forced)?;
        if self.last_cycle != Some((hwnd, group, i)) {
            self.edge_turns = [0; 4];
            self.corner_turns = [0; 4];
        }
        let turns = match group {
            Group::Edge => &mut self.edge_turns,
            Group::Corner => &mut self.corner_turns,
        };
        let (mul, div) = [(1, 2), (2, 3), (1, 3)][(turns[i] % 3) as usize];
        turns[i] += 1;
        for (j, t) in turns.iter_mut().enumerate() {
            if j != i {
                *t = 0;
            }
        }
        let f: Box<dyn Fn(Rect) -> Rect> = match (group, i) {
            (Group::Edge, 0) => Box::new(move |w| to_left(w, mul, div)),
            (Group::Edge, 1) => Box::new(move |w| to_right(w, mul, div)),
            (Group::Edge, 2) => Box::new(move |w| to_top(w, mul, div)),
            (Group::Edge, 3) => Box::new(move |w| to_bottom(w, mul, div)),
            (Group::Corner, 0) => Box::new(move |w| merge(to_left(w, mul, div), to_top(w, 1, 2))),
            (Group::Corner, 1) => Box::new(move |w| merge(to_right(w, mul, div), to_top(w, 1, 2))),
            (Group::Corner, 2) => {
                Box::new(move |w| merge(to_left(w, mul, div), to_bottom(w, 1, 2)))
            }
            (Group::Corner, 3) => {
                Box::new(move |w| merge(to_right(w, mul, div), to_bottom(w, 1, 2)))
            }
            _ => unreachable!(),
        };
        self.resize(p, history, hwnd, |work, _| f(work), 0)?;
        self.last_cycle = Some((hwnd, group, i));
        Ok(())
    }

    /// Work-area snap with invisible-border compensation and monitor scaling.
    fn resize<P: WindowOps>(
        &mut self,
        p: &P,
        history: &mut dyn WindowHistory,
        hwnd: WinId,
        f: impl Fn(Rect, Rect) -> Rect,
        monitor_diff: i32,
    ) -> Result<Rect> {
        let rect = p.window_rect(hwnd).context("cannot query window rect")?;
        let mons = p.monitors();
        anyhow::ensure!(!mons.is_empty(), "no monitors");
        let window_monitor = p.monitor_index(hwnd);
        let cur = self.monitor_override.unwrap_or(window_monitor);
        let idx = if monitor_diff != 0 {
            (cur as i32 + monitor_diff).rem_euclid(mons.len() as i32) as usize
        } else {
            cur
        };
        let work = inset(mons[idx].work, self.gap);
        let frame = p.visible_frame(hwnd).unwrap_or(rect);
        let l_extra = frame.l - rect.l;
        let r_extra = rect.r - frame.r;
        let t_extra = frame.t - rect.t;
        let b_extra = rect.b - frame.b;
        let frame = if monitor_diff != 0 || self.monitor_override.is_some() {
            scale_to(frame, inset(mons[window_monitor].work, self.gap), work)
        } else {
            frame
        };
        let mut new_pos = f(work, frame);
        new_pos.l -= l_extra;
        new_pos.t -= t_extra;
        new_pos.r += r_extra;
        new_pos.b += b_extra;
        self.last_cycle = None;
        if new_pos == rect {
            return Ok(new_pos);
        }
        p.move_window(hwnd, new_pos)?;
        history.record(window_core::UndoEntry {
            id: hwnd,
            prev: Some(rect),
            minimized: false,
        });
        Ok(new_pos)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeMap;
    use window_core::{Monitor, WindowQuery};

    #[derive(Clone, Copy)]
    struct TestWindow {
        outer: Rect,
        visible: Rect,
        zonable: bool,
        maximized: bool,
    }

    struct Mock {
        foreground: Cell<WinId>,
        recent: Cell<Option<(WinId, WinId)>>,
        windows: RefCell<BTreeMap<WinId, TestWindow>>,
    }

    impl Mock {
        fn new(windows: [(WinId, TestWindow); 2]) -> Self {
            Self {
                foreground: Cell::new(windows[0].0),
                recent: Cell::new(None),
                windows: RefCell::new(windows.into_iter().collect()),
            }
        }

        fn outer(&self, id: WinId) -> Rect {
            self.windows.borrow()[&id].outer
        }
    }

    impl WindowQuery for Mock {
        fn foreground(&self) -> Option<WinId> {
            Some(self.foreground.get())
        }

        fn recent_active(&self) -> Option<(WinId, WinId)> {
            self.recent.get()
        }

        fn is_zonable(&self, id: WinId) -> bool {
            self.windows.borrow().get(&id).is_some_and(|w| w.zonable)
        }
    }

    impl WindowOps for Mock {
        fn monitors(&self) -> Vec<Monitor> {
            vec![
                Monitor {
                    work: Rect {
                        l: -2000,
                        t: -1000,
                        r: 4000,
                        b: 3000,
                    },
                },
                Monitor {
                    work: Rect {
                        l: 4000,
                        t: 0,
                        r: 6000,
                        b: 2000,
                    },
                },
            ]
        }
        fn monitor_index(&self, _id: WinId) -> usize {
            0
        }
        fn window_rect(&self, id: WinId) -> Option<Rect> {
            self.windows.borrow().get(&id).map(|w| w.outer)
        }
        fn visible_frame(&self, id: WinId) -> Option<Rect> {
            self.windows.borrow().get(&id).map(|w| w.visible)
        }
        fn move_window(&self, id: WinId, r: Rect) -> Result<()> {
            let mut windows = self.windows.borrow_mut();
            let w = windows.get_mut(&id).context("window is gone")?;
            let insets = (
                w.visible.l - w.outer.l,
                w.visible.t - w.outer.t,
                w.visible.r - w.outer.r,
                w.visible.b - w.outer.b,
            );
            w.visible = Rect {
                l: r.l + insets.0,
                t: r.t + insets.1,
                r: r.r + insets.2,
                b: r.b + insets.3,
            };
            w.outer = r;
            Ok(())
        }
        fn is_maximized(&self, id: WinId) -> bool {
            self.windows.borrow().get(&id).is_some_and(|w| w.maximized)
        }
        fn set_maximized(&self, _id: WinId, _on: bool) -> Result<()> {
            Ok(())
        }
        fn is_always_on_top(&self, _id: WinId) -> bool {
            false
        }
        fn set_always_on_top(&self, _id: WinId, _on: bool) -> Result<()> {
            Ok(())
        }
        fn is_always_on_bottom(&self, _id: WinId) -> bool {
            false
        }
        fn set_always_on_bottom(&self, _id: WinId, _on: bool) -> Result<()> {
            Ok(())
        }
        fn minimize(&self, _id: WinId) -> Result<()> {
            Ok(())
        }
        fn restore(&self, _id: WinId) -> Result<()> {
            Ok(())
        }
        fn unpin_all(&self) -> Result<()> {
            Ok(())
        }
        fn pick_sizer(&self, _presets: &[window_core::SizeSpec]) -> window_core::SizerPick {
            window_core::SizerPick::Unsupported
        }
    }

    #[derive(Default)]
    struct TestHistory(Vec<Vec<UndoEntry>>);

    impl WindowHistory for TestHistory {
        fn record(&mut self, entry: UndoEntry) {
            self.0.push(vec![entry]);
        }
    }

    fn window(outer: Rect, visible: Rect) -> TestWindow {
        TestWindow {
            outer,
            visible,
            zonable: true,
            maximized: false,
        }
    }

    #[test]
    fn swap_uses_recent_windows_and_repeats_back_without_undo() {
        let a_outer = Rect {
            l: 0,
            t: 0,
            r: 410,
            b: 310,
        };
        let a_visible = Rect {
            l: 10,
            t: 10,
            r: 400,
            b: 300,
        };
        let b_outer = Rect {
            l: 1000,
            t: 500,
            r: 1200,
            b: 650,
        };
        let b_visible = Rect {
            l: 1005,
            t: 505,
            r: 1195,
            b: 645,
        };
        let p = Mock::new([
            (1, window(a_outer, a_visible)),
            (2, window(b_outer, b_visible)),
        ]);
        let mut rectangle = Rectangle::default();
        let mut history = TestHistory::default();
        p.recent.set(Some((1, 2)));

        rectangle
            .apply(&p, &mut history, RectangleAction::SwapWindows, None)
            .unwrap();

        assert_eq!(
            p.outer(1),
            Rect {
                l: 995,
                t: 495,
                r: 1205,
                b: 655
            }
        );
        assert_eq!(p.windows.borrow()[&1].visible, b_visible);
        assert_eq!(
            p.outer(2),
            Rect {
                l: 5,
                t: 5,
                r: 405,
                b: 305
            }
        );
        assert_eq!(p.windows.borrow()[&2].visible, a_visible);
        assert!(history.0.is_empty());

        rectangle
            .apply(&p, &mut history, RectangleAction::SwapWindows, None)
            .unwrap();
        assert_eq!(p.outer(1), a_outer);
        assert_eq!(p.outer(2), b_outer);
        assert_eq!(p.windows.borrow()[&1].visible, a_visible);
        assert_eq!(p.windows.borrow()[&2].visible, b_visible);
        assert!(history.0.is_empty());
    }

    #[test]
    fn swap_requires_two_recent_windows() {
        let r = Rect {
            l: 0,
            t: 0,
            r: 400,
            b: 300,
        };
        let other = Rect {
            l: 500,
            t: 100,
            r: 900,
            b: 400,
        };
        let p = Mock::new([(1, window(r, r)), (2, window(other, other))]);
        let mut rectangle = Rectangle::default();
        let mut history = TestHistory::default();
        assert!(rectangle
            .apply(&p, &mut history, RectangleAction::SwapWindows, None)
            .is_err());
        assert_eq!(p.outer(1), r);
        assert!(history.0.is_empty());
    }

    #[test]
    fn invalid_recent_window_fails_before_any_move() {
        let r = Rect {
            l: 0,
            t: 0,
            r: 400,
            b: 300,
        };
        let other = Rect {
            l: 500,
            t: 100,
            r: 900,
            b: 400,
        };
        let mut maximized = window(other, other);
        maximized.maximized = true;
        let p = Mock::new([(1, window(r, r)), (2, maximized)]);
        let mut rectangle = Rectangle::default();
        let mut history = TestHistory::default();
        p.recent.set(Some((1, 2)));
        assert!(rectangle
            .apply(&p, &mut history, RectangleAction::SwapWindows, None)
            .is_err());
        assert_eq!(p.outer(1), r);
        assert_eq!(p.outer(2), other);
        assert!(history.0.is_empty());
    }

    #[test]
    fn automatic_placement_is_deterministic_and_separate_from_cycles() {
        let original = Rect {
            l: 100,
            t: 100,
            r: 900,
            b: 700,
        };
        let p = Mock::new([
            (1, window(original, original)),
            (2, window(original, original)),
        ]);
        Rectangle::place(&p, 0, 1, RectangleAction::MoveToLeft).unwrap();
        let placed = p.outer(1);
        Rectangle::place(&p, 0, 1, RectangleAction::MoveToLeft).unwrap();
        assert_eq!(p.outer(1), placed);

        let mut interactive = Rectangle::default();
        let mut history = TestHistory::default();
        interactive
            .apply(&p, &mut history, RectangleAction::MoveToLeft, Some(2))
            .unwrap();
        assert_eq!(p.outer(2), placed);
        assert_eq!(history.0.len(), 1);
    }

    #[test]
    fn automatic_placement_uses_the_requested_monitor() {
        let original = Rect {
            l: 100,
            t: 100,
            r: 900,
            b: 700,
        };
        let p = Mock::new([
            (1, window(original, original)),
            (2, window(original, original)),
        ]);
        Rectangle::place_on_monitor(&p, 0, 1, RectangleAction::MoveToLeft, Some(1)).unwrap();
        assert_eq!(
            p.outer(1),
            Rect {
                l: 4000,
                t: 0,
                r: 5000,
                b: 2000,
            }
        );
    }
}
