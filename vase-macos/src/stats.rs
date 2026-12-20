//! A CPU history graph and a memory bar, drawn as a template image in their own menu-bar item.

use std::collections::VecDeque;
use std::ffi::{c_char, c_void};
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::{sel, AnyThread, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSBezierPath, NSColor, NSImage, NSMenu, NSMenuItem, NSStatusBar, NSStatusItem, NSVariableStatusItemLength};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

use crate::status::StatusHandler;

const SAMPLES: usize = 24;
const EVERY: Duration = Duration::from_secs(2);
const H: f64 = 16.0;
const CPU_W: f64 = SAMPLES as f64;
const GAP: f64 = 3.0;
const MEM_W: f64 = 4.0;
const PRESSURE_GAP: f64 = 1.0;
const PRESSURE_W: f64 = 2.0;
const PRESSURE_X: f64 = CPU_W + GAP + MEM_W + PRESSURE_GAP;
const CPU_RADIUS: f64 = 3.0;

// Flavors and the idle slot of the tick array, from <mach/host_info.h> and <mach/machine.h>.
// https://developer.apple.com/documentation/kernel/1502546-host_statistics
const HOST_CPU_LOAD_INFO: i32 = 3;
const HOST_VM_INFO64: i32 = 4;
const CPU_STATE_IDLE: usize = 2;

/// `vm_statistics64` from <mach/vm_statistics.h>.
#[repr(C)]
#[derive(Default)]
struct VmStatistics64 {
    free_count: u32,
    active_count: u32,
    inactive_count: u32,
    wire_count: u32,
    zero_fill_count: u64,
    reactivations: u64,
    pageins: u64,
    pageouts: u64,
    faults: u64,
    cow_faults: u64,
    lookups: u64,
    hits: u64,
    purges: u64,
    purgeable_count: u32,
    speculative_count: u32,
    decompressions: u64,
    compressions: u64,
    swapins: u64,
    swapouts: u64,
    compressor_page_count: u32,
    throttled_count: u32,
    external_page_count: u32,
    internal_page_count: u32,
    total_uncompressed_pages_in_compressor: u64,
}

extern "C" {
    fn mach_host_self() -> u32;
    fn host_statistics(host: u32, flavor: i32, info: *mut i32, count: *mut u32) -> i32;
    fn host_statistics64(host: u32, flavor: i32, info: *mut i32, count: *mut u32) -> i32;
    static vm_kernel_page_size: usize;
    fn sysctlbyname(name: *const c_char, oldp: *mut c_void, oldlenp: *mut usize, newp: *mut c_void, newlen: usize) -> i32;
}

pub struct Stats {
    item: Retained<NSStatusItem>,
    cpu_line: Retained<NSMenuItem>,
    memory_line: Retained<NSMenuItem>,
    pressure_line: Retained<NSMenuItem>,
    mtm: MainThreadMarker,
    host: u32,
    memsize: u64,
    ticks: [u32; 4],
    cpu: VecDeque<f64>,
    next: Instant,
}

impl Stats {
    /// Add the graph to the menu bar, shown or hidden by `enabled`.
    pub fn install(mtm: MainThreadMarker, enabled: bool) -> Stats {
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
        let (cpu_line, memory_line, pressure_line) = (line(mtm), line(mtm), line(mtm));
        let handler = StatusHandler::new();
        let monitor =
            unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &NSString::from_str("Open Activity Monitor"), Some(sel!(openActivityMonitor:)), &NSString::from_str("")) };
        unsafe { monitor.setTarget(Some(&*handler)) };
        // The menu item's target is a weak reference, so keep the handler alive for the program's lifetime.
        std::mem::forget(handler);
        let menu = NSMenu::new(mtm);
        // No responder chain validates these items, so keep AppKit from disabling them.
        menu.setAutoenablesItems(false);
        menu.addItem(&cpu_line);
        menu.addItem(&memory_line);
        menu.addItem(&pressure_line);
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        menu.addItem(&monitor);
        item.setMenu(Some(&menu));
        // `mach_host_self` adds a port reference on each call, so take it once.
        let host = unsafe { mach_host_self() };
        let mut stats = Stats { item, cpu_line, memory_line, pressure_line, mtm, host, memsize: memsize(), ticks: [0; 4], cpu: VecDeque::with_capacity(SAMPLES), next: Instant::now() };
        stats.ticks = stats.cpu_ticks().unwrap_or_default();
        stats.draw();
        stats.set_enabled(enabled);
        stats
    }

    pub fn set_enabled(&self, enabled: bool) {
        self.item.setVisible(enabled);
    }

    /// Take a sample and redraw, at most once per `EVERY`.
    pub fn tick(&mut self) {
        let now = Instant::now();
        if now < self.next || !self.item.isVisible() {
            return;
        }
        self.next = now + EVERY;
        let Some(ticks) = self.cpu_ticks() else { return };
        if self.cpu.len() == SAMPLES {
            self.cpu.pop_front();
        }
        self.cpu.push_back(busy(self.ticks, ticks));
        self.ticks = ticks;
        self.draw();
    }

    /// Cumulative user, system, idle and nice ticks across every core.
    fn cpu_ticks(&self) -> Option<[u32; 4]> {
        let mut ticks = [0u32; 4];
        let mut count = 4;
        (unsafe { host_statistics(self.host, HOST_CPU_LOAD_INFO, ticks.as_mut_ptr().cast(), &mut count) } == 0).then_some(ticks)
    }

    /// Bytes in use, counted as Activity Monitor counts "Memory Used": app memory, wired, and compressed.
    fn memory_used(&self) -> u64 {
        let mut vm = VmStatistics64::default();
        let mut count = (size_of::<VmStatistics64>() / size_of::<i32>()) as u32;
        if unsafe { host_statistics64(self.host, HOST_VM_INFO64, (&mut vm as *mut VmStatistics64).cast(), &mut count) } != 0 {
            return 0;
        }
        let app = vm.internal_page_count.saturating_sub(vm.purgeable_count);
        let pages = u64::from(app) + u64::from(vm.wire_count) + u64::from(vm.compressor_page_count);
        pages * unsafe { vm_kernel_page_size } as u64
    }

    // lockFocus is deprecated for resolution independence, like the vase icon in `status`; it draws sharp enough for
    // solid bars.
    #[allow(deprecated)]
    fn draw(&self) {
        let used = self.memory_used();
        let share = if self.memsize == 0 { 0.0 } else { used as f64 / self.memsize as f64 };
        let cpu = self.cpu.back().map_or("CPU –".to_string(), |busy| format!("CPU {:.0}%", busy * 100.0));
        self.cpu_line.setTitle(&NSString::from_str(&cpu));
        let memory = format!("Memory usage {:.0}%", share * 100.0);
        self.memory_line.setTitle(&NSString::from_str(&memory));
        let pressure = memory_pressure();
        self.pressure_line.setTitle(&NSString::from_str(&format!("Memory pressure {:.0}%", pressure * 100.0)));

        let image = NSImage::initWithSize(NSImage::alloc(), NSSize::new(PRESSURE_X + PRESSURE_W, H));
        image.lockFocus();
        // A template image keeps only alpha, so the faint tracks and the solid fills read as two tints of the menu bar.
        NSColor::colorWithWhite_alpha(0.0, 0.25).set();
        let cpu_track = rounded(rect(0.0, CPU_W, 1.0), CPU_RADIUS);
        cpu_track.fill();
        pill(CPU_W + GAP, MEM_W, 1.0).fill();
        pill(PRESSURE_X, PRESSURE_W, 1.0).fill();
        NSColor::blackColor().set();
        pill(CPU_W + GAP, MEM_W, share).fill();
        pill(PRESSURE_X, PRESSURE_W, pressure).fill();
        // The CPU bars go last, since the clip that rounds their outer corners stays set until unlockFocus.
        cpu_track.addClip();
        // The newest sample sits at the right edge.
        let first = CPU_W - self.cpu.len() as f64;
        for (i, busy) in self.cpu.iter().enumerate() {
            NSBezierPath::fillRect(rect(first + i as f64, 1.0, *busy));
        }
        image.unlockFocus();
        image.setTemplate(true);
        if let Some(button) = self.item.button(self.mtm) {
            button.setImage(Some(&image));
        }
    }
}

/// The busy share of CPU time between two tick snapshots. Ticks are 32-bit counters, so they can wrap.
fn busy(before: [u32; 4], after: [u32; 4]) -> f64 {
    let delta: Vec<u64> = before.iter().zip(after).map(|(b, a)| u64::from(a.wrapping_sub(*b))).collect();
    let total: u64 = delta.iter().sum();
    if total == 0 {
        return 0.0;
    }
    1.0 - delta[CPU_STATE_IDLE] as f64 / total as f64
}

/// A menu line that shows a reading and does nothing when chosen.
fn line(mtm: MainThreadMarker) -> Retained<NSMenuItem> {
    let item = unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &NSString::from_str(""), None, &NSString::from_str("")) };
    item.setEnabled(true);
    item
}

fn rounded(rect: NSRect, radius: f64) -> Retained<NSBezierPath> {
    NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(rect, radius, radius)
}

/// A bar `w` wide from the bottom, filled to `share` of the height, with fully rounded ends.
fn pill(x: f64, w: f64, share: f64) -> Retained<NSBezierPath> {
    let bar = rect(x, w, share);
    // Keep a short fill round too: a radius above half the height would bulge out of the bar.
    rounded(bar, (w / 2.0).min(bar.size.height / 2.0))
}

/// A bar `w` wide from the bottom, filled to `share` of the height.
fn rect(x: f64, w: f64, share: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, 0.0), NSSize::new(w, share.clamp(0.0, 1.0) * H))
}

/// How short the system is of memory, from 0 (no pressure) to 1. The kernel reports the free share that its memory
/// pressure is measured against.
fn memory_pressure() -> f64 {
    let mut free = 100i32;
    let mut len = size_of::<i32>();
    unsafe { sysctlbyname(c"kern.memorystatus_level".as_ptr(), (&mut free as *mut i32).cast(), &mut len, std::ptr::null_mut(), 0) };
    1.0 - f64::from(free.clamp(0, 100)) / 100.0
}

/// Physical memory in bytes.
fn memsize() -> u64 {
    let mut bytes = 0u64;
    let mut len = size_of::<u64>();
    unsafe { sysctlbyname(c"hw.memsize".as_ptr(), (&mut bytes as *mut u64).cast(), &mut len, std::ptr::null_mut(), 0) };
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busy_is_the_non_idle_share_of_the_tick_delta() {
        assert_eq!(busy([10, 10, 100, 0], [40, 20, 160, 0]), 0.4);
        assert_eq!(busy([5, 5, 5, 5], [5, 5, 5, 5]), 0.0);
    }

    #[test]
    fn busy_survives_a_wrapped_counter() {
        assert_eq!(busy([u32::MAX, 0, u32::MAX - 9, 0], [9, 0, 0, 0]), 0.5);
    }

    #[test]
    fn the_struct_matches_the_kernel_count() {
        // HOST_VM_INFO64_COUNT is 38 integers.
        assert_eq!(size_of::<VmStatistics64>() / size_of::<i32>(), 38);
    }
}
