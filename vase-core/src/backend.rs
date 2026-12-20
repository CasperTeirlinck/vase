use std::collections::HashSet;

use crate::chrome::Position;
use crate::geometry::Rect;
use crate::tree::WindowId;

pub trait Backend {
    /// Every display, ordered left-to-right then top-to-bottom.
    fn displays(&self) -> Vec<Display>;

    /// Windows on the current workspace, frontmost first.
    fn list_windows(&mut self) -> Vec<WindowInfo>;

    /// Windows across every workspace.
    fn all_windows(&mut self) -> Vec<WindowInfo>;

    /// Move+resize a window to `frame`.
    fn set_frame(&mut self, window: WindowId, frame: Rect);

    /// Give `window` keyboard focus, wherever it is.
    fn focus(&mut self, window: WindowId);

    /// Raise `window` above others without giving it keyboard focus.
    fn raise(&mut self, window: WindowId);

    /// Forget a window that no longer exists, dropping any handle held for it.
    fn forget(&mut self, window: WindowId);

    /// The window's live title.
    fn title(&mut self, window: WindowId) -> Option<String>;

    /// Whether this is a real top-level window rather than a transient popup.
    fn tileable(&mut self, info: &WindowInfo) -> Option<bool>;

    /// Whether the window is minimized.
    fn minimized(&mut self, window: WindowId) -> Option<bool>;

    /// Like `minimized`, for a window not yet tracked.
    fn minimized_info(&mut self, info: &WindowInfo) -> Option<bool>;

    /// Whether an off-screen window was closed by its app but kept alive, rather than sitting on another Space or in
    /// a hidden app.
    fn ordered_out(&mut self, _window: WindowId) -> bool {
        false
    }

    fn set_minimized(&mut self, window: WindowId, minimized: bool);

    /// Whether the window owns the whole display.
    fn fullscreen(&mut self, info: &WindowInfo) -> Option<bool>;

    /// Ask the window to close itself.
    fn close(&mut self, window: WindowId);

    /// Names of apps launchable from the pane picker.
    fn launchable_apps(&self) -> Vec<String>;

    /// Spawn a new instance of `app`.
    fn launch(&self, app: &str);

    /// Move the mouse cursor to a point in global display coordinates.
    fn warp_cursor(&self, x: f64, y: f64);

    /// Display names of apps currently showing a notification badge.
    fn badged_apps(&self) -> HashSet<String> {
        HashSet::new()
    }

    /// Display names of the apps the OS reports as running, window or not: what a Dock or a taskbar
    /// draws. Empty where the platform keeps no such list.
    fn running_apps(&self) -> Vec<String> {
        Vec::new()
    }

    /// Bring an already-running `app` forward, letting it open a window if it has none, the way
    /// clicking its Dock or taskbar icon does.
    fn activate(&self, app: &str) {
        self.launch(app);
    }

    /// Which edge the tab bar takes when the config names none.
    fn default_bar_position(&self) -> Position {
        Position::Bottom
    }
}

/// A snapshot of one native window.
#[derive(Debug, Clone, PartialEq)]
pub struct WindowInfo {
    pub id: WindowId,
    pub pid: i32,
    pub app: String,
    pub title: String,
    pub frame: Rect,
    /// Compositing layer: 0 is the normal application layer.
    /// Overlays, tool windows, and shell surfaces report nonzero.
    pub layer: i64,
}

/// One monitor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Display {
    /// Stable id, so tabs re-match the same physical monitor across a hotplug or reorder.
    pub id: u32,
    /// Full bounds in global top-left coordinates.
    pub bounds: Rect,
    /// Usable area: `bounds` less the OS's own furniture (menu bar and Dock, or the taskbar).
    pub work_area: Rect,
}

/// Whether a window should be tiled.
pub fn manageable(w: &WindowInfo) -> bool {
    w.layer == 0 && w.frame.w >= 40.0 && w.frame.h >= 40.0
}

/// Whether to adopt a manageable window, given the backend's `tileable` answer for it.
pub fn adoptable(w: &WindowInfo, tileable: Option<bool>) -> bool {
    // An untitled window is usually a helper, so it needs the backend to confirm a standard window. A titled one
    // passes when the backend can't tell.
    tileable.unwrap_or(!w.title.is_empty())
}
